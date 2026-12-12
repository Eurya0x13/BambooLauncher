//! Desktop policy for the game JVM only. Never change launcher, installer or
//! global OS settings. Native thread names let this work without a Java agent.
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, Write},
    process::Child,
    sync::mpsc,
    thread,
    time::Duration,
};

use crate::minecraft::{java::Runtime, settings::JavaScheduling};

#[cfg(target_os = "linux")]
#[path = "scheduler/linux.rs"]
mod platform;
#[cfg(windows)]
#[path = "scheduler/windows.rs"]
mod platform;

#[derive(Debug, PartialEq)]
struct Topology {
    logical: usize,
    cores: usize,
    fast: usize,
    caches: usize,
    nodes: usize,
}

#[derive(Default)]
struct Cpu {
    core: u32,
    capacity: Option<u32>,
    cache: Option<u32>,
    node: Option<u32>,
}

impl Topology {
    fn from_cpus(cpus: &[Cpu]) -> Option<Self> {
        let count = |field: fn(&Cpu) -> Option<u32>| {
            cpus.iter().filter_map(field).collect::<HashSet<_>>().len()
        };
        let cores = count(|cpu| Some(cpu.core));
        let hybrid = cpus.iter().all(|cpu| cpu.capacity.is_some()) && count(|cpu| cpu.capacity) > 1;
        let fast = if hybrid {
            let max = cpus.iter().filter_map(|c| c.capacity).max();
            cpus.iter()
                .filter(|cpu| cpu.capacity == max)
                .map(|cpu| cpu.core)
                .collect::<HashSet<_>>()
                .len()
        } else {
            cores
        };
        (cores > 0).then_some(Self {
            logical: cpus.len(),
            cores,
            fast,
            caches: count(|cpu| cpu.cache),
            nodes: count(|cpu| cpu.node),
        })
    }

    // Leave room for rendering and the integrated server. Count SMT siblings
    // once and provision one background worker per pair of efficiency cores.
    fn workers(&self, available: usize) -> usize {
        let budget = self.fast + (self.cores - self.fast).div_ceil(2);
        budget.min(available).saturating_sub(2).clamp(1, 255)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Role {
    Render,
    Server,
    Compiler,
    ConcurrentGc,
    Worker,
    Io,
}

#[derive(Debug)]
pub(super) struct Policy {
    compiler: bool,
    concurrent_gc: bool,
}

impl Policy {
    fn plan(major: u8, vm: &str, args: &[String]) -> Option<Self> {
        // The contents and priority settings of external option files are unknown.
        if major < 8
            || args.iter().any(|a| {
                a.starts_with('@')
                    || a.starts_with("-XX:Flags=")
                    || a.starts_with("-XX:VMOptionsFile=")
                    || a.starts_with("-XX:") && (a.contains("Priority") || a.contains("Priorities"))
            })
        {
            return None;
        }
        let hotspot = vm.starts_with("OpenJDK ") || vm.starts_with("Java HotSpot(");
        let compiler = hotspot
            && !args.iter().any(|a| {
                a == "-Xint"
                    || a.starts_with("-XX:CICompilerCount=")
                    || a == "-XX:-TieredCompilation"
            });
        let concurrent_gc = hotspot
            && !args
                .iter()
                .any(|a| a.starts_with("-XX:") && (a.contains("GC") || a.contains("G1")));
        Some(Self {
            compiler,
            concurrent_gc,
        })
    }

    fn role(&self, name: &str) -> Option<Role> {
        // Linux comm has room for 15 bytes. Do not match general-purpose pools,
        // collector pause workers, the VM thread or arbitrary mod threads.
        let numbered = |prefix: &str| {
            name.strip_prefix(prefix)
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        };
        match name {
            "Render thread" | "Client thread" => Some(Role::Render),
            "Server thread" => Some(Role::Server),
            "C1 CompilerThre" | "C2 CompilerThre" if self.compiler => Some(Role::Compiler),
            _ if self.compiler
                && (numbered("C1 CompilerThread") || numbered("C2 CompilerThread")) =>
            {
                Some(Role::Compiler)
            }
            _ if self.concurrent_gc && (numbered("G1 Conc#") || numbered("G1 Refine#")) => {
                Some(Role::ConcurrentGc)
            }
            _ if numbered("Worker-Main-")
                || name == "Chunk Render Ta"
                || numbered("Chunk Render Task Executor #") =>
            {
                Some(Role::Worker)
            }
            _ if numbered("IO-Worker-") => Some(Role::Io),
            _ => None,
        }
    }
}

pub(super) fn prepare(
    mode: JavaScheduling,
    runtime: &Runtime,
    args: &mut Vec<String>,
    log: &mut File,
) -> Option<Policy> {
    if mode == JavaScheduling::System {
        return None;
    }
    let Some(policy) = Policy::plan(runtime.major, &runtime.vm_name, args) else {
        let _ = writeln!(
            log,
            "Java scheduling - system (explicit priority, external options or unsupported JVM)"
        );
        return None;
    };
    let Ok(available) = thread::available_parallelism() else {
        let _ = writeln!(log, "Java scheduling - system (CPU quota unavailable)");
        return None;
    };
    let Some(topology) = platform::topology() else {
        let _ = writeln!(log, "Java scheduling - system (CPU topology unavailable)");
        return None;
    };
    if available.get().min(topology.cores) < 4 {
        let _ = writeln!(log, "Java scheduling - system (limited CPU budget)");
        return None;
    }
    let workers = worker_limit(runtime.major, args, &topology, available.get());
    if let Some(limit) = workers {
        args.push(format!("-Dmax.bg.threads={limit}"));
    }
    let _ = writeln!(
        log,
        "Java scheduling - game first, {topology:?}, available={available}, max.bg.threads={workers:?}, {policy:?}"
    );
    Some(policy)
}

fn worker_limit(
    major: u8,
    args: &[String],
    topology: &Topology,
    available: usize,
) -> Option<usize> {
    (major >= 17
        && !args.iter().any(|a| {
            a == "-Dmax.bg.threads"
                || a.starts_with("-Dmax.bg.threads=")
                || a.starts_with("-XX:ActiveProcessorCount=")
        }))
    .then(|| topology.workers(available))
}

#[derive(Default)]
struct Scan {
    // Remember both creation time and role across scans. Never keep lowering
    // a thread's priority or fight later changes made by the JVM or the user.
    seen: HashMap<u32, (u64, Role)>,
    live: HashSet<u32>,
    changed: usize,
    failed: usize,
    roles: HashMap<Role, usize>,
}

impl Scan {
    fn visit(&mut self, tid: u32, born: u64, role: Role, apply: impl FnOnce() -> io::Result<bool>) {
        self.live.insert(tid);
        if self.seen.insert(tid, (born, role)) == Some((born, role)) {
            return;
        }
        *self.roles.entry(role).or_default() += 1;
        match apply() {
            Ok(true) => self.changed += 1,
            Err(_) => self.failed += 1,
            Ok(false) => {}
        }
    }
}

pub(super) struct Monitor {
    stop: mpsc::Sender<()>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Monitor {
    pub(super) fn start(child: &Child, policy: Policy, log: &File) -> io::Result<Self> {
        let process = platform::Process::open(child)?;
        let mut log = log.try_clone()?;
        let (stop, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("java-scheduling".into())
            .spawn(move || {
                let mut scan = Scan::default();
                let mut interval = Duration::from_millis(250);
                while matches!(
                    rx.recv_timeout(interval),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    scan.live.clear();
                    if let Err(error) = process.scan(&policy, &mut scan) {
                        if error.kind() != io::ErrorKind::NotFound {
                            let _ = writeln!(log, "Java scheduling - monitor stopped ({error})");
                        }
                        break;
                    }
                    scan.seen.retain(|tid, _| scan.live.contains(tid));
                    interval = (interval * 2).min(Duration::from_secs(3));
                }
                let _ = writeln!(
                    log,
                    "Java scheduling - {:?}, adjusted={}, failed={}",
                    scan.roles, scan.changed, scan.failed
                );
            })?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/launch/scheduler.rs"]
mod tests;
