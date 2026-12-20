//! Plan once per launch. Learn demand independently of the current device budget.
use super::Request;
use crate::minecraft::{
    Loader,
    settings::{MemoryInfo, MemoryMode},
    snapshots,
};
use bamboo_install::valid_mod_filename;
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

fn active_mods(game: &Path) -> Option<Vec<(String, u64)>> {
    let entries = match fs::read_dir(game.join("mods")) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut mods = Vec::new();

    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;

        if valid_mod_filename(&name) {
            let meta = entry.path().metadata().ok()?;
            if meta.is_file() {
                mods.push((name, meta.len()));
            }
        }
    }

    mods.sort_unstable();

    Some(mods)
}

fn estimate(required: u8, mods: Option<u32>, modded: bool) -> u32 {
    let base = match required {
        ..=8 => 1536,
        9..=17 => 2048,
        _ => MemoryInfo::base_heap(false),
    };

    if !modded {
        return base;
    }

    let jars = mods.unwrap_or(64).min(256);
    if jars == 0 {
        return base + 512;
    }

    // A small mod count does not imply a small working set. Give unknown
    // workloads headroom on first launch and let sustained samples trim it.
    MemoryInfo::base_heap(true).max(base + 512 + jars.div_ceil(32) * 512)
}

#[derive(Debug, PartialEq)]
struct Sample {
    live: u32,
    pause_fraction: f64,
    sustained: bool,
}

fn history(data: &str) -> Option<Sample> {
    // HotSpot -Xlog:gc:uptimemillis, e.g. [62001ms] GC(7) Pause Young ... 950M->610M(1024M) 4.1ms
    let mut samples = Vec::new();
    let mut paused = 0.0;
    let mut elapsed = 0;
    let mut start = None;

    for line in data.lines() {
        let Some((time, event)) = line.split_once("ms] GC(") else {
            continue;
        };

        // Explicit collections (e.g. leaving a world) also run on healthy heaps.
        if !event.contains(") Pause ") || event.contains("(System.gc())") {
            continue;
        }

        let mut fields = event.split_whitespace().rev();
        let Some(duration) = fields.next()?.strip_suffix("ms") else {
            continue;
        };

        let Some((_, after)) = fields.next()?.split_once("->") else {
            continue;
        };

        let used = after.split_once("M(")?.0.parse::<u32>().ok()?;
        let time = time.strip_prefix('[')?.trim().parse::<u64>().ok()?;

        if time < elapsed || used > 65536 {
            return None;
        }

        let duration = duration.parse::<f64>().ok()?;
        if !duration.is_finite() || duration < 0.0 {
            return None;
        }

        start.get_or_insert(time);
        elapsed = time;
        paused += duration;
        samples.push(used);
    }

    let interval = elapsed - start?;
    if elapsed < 60_000 || interval < 30_000 || samples.len() < 8 || paused > interval as f64 {
        return None;
    }

    samples.sort_unstable();
    let live = samples[(samples.len() - 1) * 9 / 10];

    Some(Sample {
        live,
        pause_fraction: paused / interval as f64,
        sustained: interval >= 300_000 && samples.len() >= 32,
    })
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Controller {
    profile: String,
    target: u32,
    low_sessions: u8,
    last_log: String,
    budget_limited: bool,
}

impl Controller {
    fn observe(&mut self, sample: Sample, floor: u32, cap: u32) {
        // A pause spike alone is not evidence that more heap will help.
        let pressure = sample.pause_fraction >= 0.05 && sample.live * 2 >= self.target;
        if pressure || sample.live * 10 >= self.target * 7 {
            let desired = if pressure {
                sample.live * 2
            } else {
                sample.live * 3 / 2
            };

            self.target = desired
                .next_multiple_of(256)
                .max(self.target + 256)
                .min(cap);
            self.low_sessions = 0;
        } else if !self.budget_limited
            && sample.sustained
            && sample.pause_fraction < 0.02
            && sample.live * 10 < self.target * 4
        {
            self.low_sessions += 1;

            if self.low_sessions >= 3 {
                self.target = (self.target - 256).max(floor);
                self.low_sessions = 0;
            }
        } else {
            self.low_sessions = 0;
        }
    }
}

fn learn(
    instance: &Path,
    profile: String,
    data: &str,
    cold: u32,
    floor: u32,
    cap: u32,
    budget: u32,
) -> u32 {
    let path = instance.join("logs/bamboo-heap.json");
    let saved = fs::File::open(&path)
        .ok()
        .and_then(|file| serde_json::from_reader::<_, Controller>(file.take(4096)).ok())
        .filter(|state| {
            state.profile == profile
                && (floor..=cap).contains(&state.target)
                && state.low_sessions < 3
        });
    let digest = snapshots::hash(data.as_bytes());
    let mut state = match saved {
        Some(mut state) => {
            if state.last_log == digest {
                if state.budget_limited == (state.target > budget) {
                    return state.target;
                }
            } else if let Some(sample) = history(data) {
                state.observe(sample, floor, cap);
            }

            state
        }
        // The existing log belongs to the previous profile, or has no known owner.
        None => Controller {
            profile,
            target: cold,
            low_sessions: 0,
            last_log: String::new(),
            budget_limited: false,
        },
    };

    state.budget_limited = state.target > budget;
    state.last_log = digest;

    if snapshots::atomic_json(&path, &state).is_err() {
        return cold;
    }

    state.target
}

fn initial_heap(arg: &str) -> Option<u32> {
    let value = arg
        .strip_prefix("-Xms")
        .or_else(|| arg.strip_prefix("-XX:InitialHeapSize="))?;
    let (digits, unit) = match value.as_bytes().last()?.to_ascii_lowercase() {
        b'k' => (&value[..value.len() - 1], 1024),
        b'm' => (&value[..value.len() - 1], 1 << 20),
        b'g' => (&value[..value.len() - 1], 1 << 30),
        _ => (value, 1),
    };
    let bytes = digits.parse::<u64>().ok()?.checked_mul(unit)?;

    bytes.div_ceil(1 << 20).try_into().ok()
}

fn gc_option(game: &Path, instance: &Path, jvm: &mut Vec<String>) -> Option<String> {
    // Relative to the game's working directory on both platforms. Check writability
    // first: an invalid -Xlog output can prevent the VM from starting.
    // Instances can share a game directory. Keep the JVM option free of path separators.
    let key = snapshots::hash(instance.as_os_str().as_encoded_bytes());
    let name = format!(".bamboo-gc-{}.log", &key[..16]);
    let path = game.join(&name);

    for file in [&path, &game.join(format!("{name}.0"))] {
        match file.symlink_metadata() {
            Ok(meta) if meta.is_file() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return None,
        }
    }

    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .read(true)
        .open(path)
        .ok()?;
    jvm.push(format!(
        "-Xlog:gc:file={name}:uptimemillis:filecount=1,filesize=256K"
    ));
    let mut data = String::new();
    file.take(512 * 1024).read_to_string(&mut data).ok()?;

    Some(data)
}

pub(super) fn configure(
    request: &Request,
    game: &Path,
    required: u8,
    unified_gc: bool,
    jvm: &mut Vec<String>,
    extra: &[String],
    log: &mut impl Write,
) -> std::io::Result<()> {
    if jvm
        .iter()
        .chain(extra)
        .any(|arg| arg.starts_with("-Xmx") || arg.starts_with("-XX:MaxHeapSize="))
    {
        return Ok(());
    }

    let info = MemoryInfo::read();
    let setting = request.game.memory;
    let modded = request.loader != Loader::Vanilla;

    let heap = if let Some(host) = info
        && setting.mode == MemoryMode::Auto
    {
        let mods = if modded {
            active_mods(game)
        } else {
            Some(Vec::new())
        };

        let planned = estimate(required, mods.as_ref().map(|m| m.len() as u32), modded);
        let cap = if modded { 8192 } else { 4096 };

        let floor = estimate(required, Some(0), modded);
        let custom = jvm.iter().chain(extra).any(|arg| {
            arg.starts_with("-Xlog") || arg.starts_with("-XX:+PrintGC") || arg.starts_with('@')
        });

        let target = if unified_gc
            && !custom
            && let Some(mods) = mods
            && let Some(data) = gc_option(game, &request.instance, jvm)
        {
            let profile = serde_json::to_vec(&(
                planned,
                &request.version,
                &request.launch_version,
                request.loader,
                &request.loader_build,
                required,
                mods,
            ))
            .expect("serializable heap profile");

            learn(
                &request.instance,
                snapshots::hash(&profile),
                &data,
                planned,
                floor,
                cap,
                host.heap_budget(cap),
            )
        } else {
            planned
        };

        let initial = jvm
            .iter()
            .chain(extra)
            .rev()
            .find_map(|arg| initial_heap(arg))
            .unwrap_or_default();
        let heap = host.heap_budget(target).max(initial);

        writeln!(
            log,
            "Bamboo heap (MiB): available={} estimate={planned} target={target} limit={heap}",
            host.available_mib,
        )?;
        heap
    } else {
        MemoryInfo::allocation(info, setting, modded)
    };

    jvm.push(format!("-Xmx{heap}m"));

    Ok(())
}

#[cfg(test)]
#[path = "../../../../../test/core/minecraft/launch/heap.rs"]
mod tests;
