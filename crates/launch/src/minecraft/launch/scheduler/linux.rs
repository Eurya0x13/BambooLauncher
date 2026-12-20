use super::{Cpu, Policy, Role, Scan, Topology};
use std::{
    fs::{self, File},
    io,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    process::Child,
};

fn cpu_list(list: &str) -> Option<Vec<u32>> {
    let mut ids = Vec::new();
    for range in list.trim().split(',') {
        let (first, last) = range.split_once('-').unwrap_or((range, range));
        let (first, last) = (first.parse::<u32>().ok()?, last.parse::<u32>().ok()?);

        if first > last || last >= 65536 {
            return None;
        }

        ids.extend(first..=last);
    }

    Some(ids)
}

pub(super) fn topology() -> Option<Topology> {
    topology_with_pmu(Path::new("/sys/devices"))
}

// Keep the kernel affinity and physical sibling information authoritative
// even when testing with synthetic hybrid PMU masks.
pub(super) fn topology_with_pmu(pmu: &Path) -> Option<Topology> {
    let status = fs::read_to_string("/proc/thread-self/status").ok()?;
    let allowed = cpu_list(
        status
            .lines()
            .find_map(|line| line.strip_prefix("Cpus_allowed_list:"))?,
    )?;
    let read_mask = |path: &str| cpu_list(&fs::read_to_string(pmu.join(path)).ok()?);
    let hybrid = read_mask("cpu_core/cpus").zip(read_mask("cpu_atom/cpus"));
    let mut cpus = Vec::new();

    for id in allowed {
        let root = PathBuf::from(format!("/sys/devices/system/cpu/cpu{id}"));
        let siblings = fs::read_to_string(root.join("topology/thread_siblings_list")).ok()?;
        let siblings = cpu_list(&siblings)?;

        if !siblings.contains(&id) {
            return None;
        }

        let core = *siblings.first()?;
        let number = |file: &str| {
            fs::read_to_string(root.join(file))
                .ok()?
                .trim()
                .parse::<u32>()
                .ok()
        };
        let capacity = match &hybrid {
            Some((big, small)) => match (big.contains(&id), small.contains(&id)) {
                (true, false) => Some(2),
                (false, true) => Some(1),
                _ => None,
            },
            None => number("cpu_capacity"),
        };
        let node = fs::read_dir(&root)
            .ok()?
            .flatten()
            .find_map(|e| e.file_name().to_str()?.strip_prefix("node")?.parse().ok());
        let cache = fs::read_dir(root.join("cache")).ok().and_then(|entries| {
            entries.flatten().find_map(|entry| {
                let dir = entry.path();
                if fs::read_to_string(dir.join("level")).ok()?.trim() != "3"
                    || fs::read_to_string(dir.join("type")).ok()?.trim() != "Unified"
                {
                    return None;
                }

                let shared = cpu_list(&fs::read_to_string(dir.join("shared_cpu_list")).ok()?)?;
                if !shared.contains(&id) {
                    return None;
                }

                let size = fs::read_to_string(dir.join("size")).ok()?;
                let bytes = size
                    .trim()
                    .strip_suffix('K')?
                    .parse::<u64>()
                    .ok()?
                    .checked_mul(1024)?;

                Some((*shared.first()?, bytes))
            })
        });

        cpus.push(Cpu {
            id,
            cache: cache.map(|v| v.0),
            l3_bytes: cache.map(|v| v.1),
            core,
            capacity,
            node,
        });
    }

    Topology::from_cpus(&cpus)
}

pub(super) struct Process {
    // An open procfs directory stays tied to this process even if its PID is reused.
    _proc: File,
    tasks: PathBuf,
    base: i32,
}

#[derive(PartialEq, Debug)]
struct Task<'a> {
    name: &'a str,
    nice: i32,
    start: u64,
}

fn parse_stat(line: &str) -> Option<Task<'_>> {
    let (_, rest) = line.split_once('(')?;
    let (name, fields) = rest.rsplit_once(')')?;

    // After comm, columns start at state (3). nice is 19, starttime is 22.
    let mut fields = fields.split_ascii_whitespace();
    let nice = fields.nth(16)?.parse().ok()?;
    let start = fields.nth(2)?.parse().ok()?;

    Some(Task { name, nice, start })
}

fn mask(ids: &[u32]) -> io::Result<libc::cpu_set_t> {
    if ids.is_empty() || ids.iter().any(|&id| id >= libc::CPU_SETSIZE as u32) {
        return Err(io::ErrorKind::Unsupported.into());
    }

    // SAFETY: A zeroed cpu_set_t is the empty mask. Each ID is in bounds.
    unsafe {
        let mut cpus = std::mem::zeroed();
        for &id in ids {
            libc::CPU_SET(id as usize, &mut cpus);
        }

        Ok(cpus)
    }
}

fn set_pool(
    tid: u32,
    expected: &[u32],
    target: &[u32],
    still_member: impl FnOnce() -> bool,
) -> io::Result<bool> {
    let expected = mask(expected)?;
    let target = mask(target)?;
    let bytes = size_of::<libc::cpu_set_t>();

    // SAFETY: The kernel receives initialized, correctly sized CPU masks.
    let mut current: libc::cpu_set_t = unsafe { std::mem::zeroed() };

    if unsafe { libc::sched_getaffinity(tid as _, bytes, &mut current) } != 0 {
        return Err(io::Error::last_os_error());
    }

    // Do not broaden an existing affinity or overwrite a later user change.
    if !unsafe { libc::CPU_EQUAL(&current, &expected) } || !still_member() {
        return Ok(false);
    }

    if unsafe { libc::sched_setaffinity(tid as _, bytes, &target) } != 0 {
        return Err(io::Error::last_os_error());
    }

    Ok(true)
}

impl Process {
    pub(super) fn open(child: &Child) -> io::Result<Self> {
        let proc = File::open(format!("/proc/{}", child.id()))?;
        let root = PathBuf::from(format!("/proc/self/fd/{}", proc.as_raw_fd()));
        let base = parse_stat(&fs::read_to_string(root.join("stat"))?)
            .ok_or(io::ErrorKind::InvalidData)?
            .nice;

        Ok(Self {
            _proc: proc,
            tasks: root.join("task"),
            base,
        })
    }

    pub(super) fn scan(&self, policy: &Policy, scan: &mut Scan) -> io::Result<()> {
        for entry in fs::read_dir(&self.tasks)?.flatten() {
            let Some(tid) = entry
                .file_name()
                .to_str()
                .and_then(|id| id.parse::<u32>().ok())
            else {
                continue;
            };

            let path = entry.path().join("stat");

            let Ok(line) = fs::read_to_string(&path) else {
                continue;
            };

            let Some(task) = parse_stat(&line) else {
                continue;
            };

            let role = policy.role(task.name);

            if let Some(plan) = &policy.placement {
                scan.bindings
                    .visit(plan, tid, task.start, role, |old, new| {
                        set_pool(
                            tid,
                            old.unwrap_or(&plan.allowed),
                            new.unwrap_or(&plan.allowed),
                            || {
                                fs::read_to_string(&path)
                                    .is_ok_and(|line| parse_stat(&line).as_ref() == Some(&task))
                            },
                        )
                    });
            }

            let Some(role) = role else {
                continue;
            };

            scan.visit(tid, task.start, role, || {
                // Unprivileged nice increases cannot be undone. Leave any thread
                // with its own priority alone, including inherited background nice.
                let delta = match role {
                    Role::Render | Role::Server => return Ok(false),
                    Role::ConcurrentGc | Role::Worker => 1,
                    Role::Compiler => 2,
                    Role::Io => 3,
                };
                let target = (self.base + delta).min(19);

                if task.nice != self.base || target <= task.nice {
                    return Ok(false);
                }

                // Revalidate membership, role and creation time right before setpriority.
                if parse_stat(&fs::read_to_string(&path)?) != Some(task) {
                    return Ok(false);
                }

                // SAFETY: PRIO_PROCESS changes only the checked Linux TID.
                if unsafe { libc::setpriority(libc::PRIO_PROCESS, tid, target) } == 0 {
                    Ok(true)
                } else {
                    Err(io::Error::last_os_error())
                }
            });
        }

        Ok(())
    }
}
