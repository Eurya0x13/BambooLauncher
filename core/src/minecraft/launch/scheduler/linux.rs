use super::{Cpu, Policy, Role, Scan, Topology};
use std::{
    fs::{self, File},
    io,
    os::fd::AsRawFd,
    path::PathBuf,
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
    let status = fs::read_to_string("/proc/thread-self/status").ok()?;
    let allowed = cpu_list(
        status
            .lines()
            .find_map(|line| line.strip_prefix("Cpus_allowed_list:"))?,
    )?;
    let read_mask = |path: &str| cpu_list(&fs::read_to_string(path).ok()?);
    let hybrid =
        read_mask("/sys/devices/cpu_core/cpus").zip(read_mask("/sys/devices/cpu_atom/cpus"));
    let mut cpus = Vec::new();
    for id in allowed {
        let root = PathBuf::from(format!("/sys/devices/system/cpu/cpu{id}"));
        let siblings = fs::read_to_string(root.join("topology/thread_siblings_list")).ok()?;
        let core = *cpu_list(&siblings)?.first()?;
        let number = |file: &str| {
            fs::read_to_string(root.join(file))
                .ok()?
                .trim()
                .parse::<u32>()
                .ok()
        };
        let capacity = match &hybrid {
            Some((big, _)) if big.contains(&id) => Some(2),
            Some((_, small)) if small.contains(&id) => Some(1),
            _ => number("cpu_capacity"),
        };
        let node = fs::read_dir(&root)
            .ok()?
            .flatten()
            .find_map(|e| e.file_name().to_str()?.strip_prefix("node")?.parse().ok());
        let cache = fs::read_dir(root.join("cache"))
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name();
                let index = name.to_str()?;
                let level = number(&format!("cache/{index}/level"))?;
                (level >= 2).then(|| number(&format!("cache/{index}/id")).map(|id| (level, id)))?
            })
            .max()
            .map(|(_, id)| id);
        cpus.push(Cpu {
            core,
            capacity,
            node,
            cache,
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
            let Some(role) = policy.role(task.name) else {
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
