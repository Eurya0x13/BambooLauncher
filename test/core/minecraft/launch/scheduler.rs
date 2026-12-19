use super::*;
use crate::minecraft::settings::{GameOptions, InstanceOptions};

const HOTSPOT: &str = "OpenJDK 64-Bit Server VM";

#[test]
fn scheduling_is_opt_in_and_overrides_round_trip() {
    let mut global: GameOptions = serde_json::from_str("{}").unwrap();
    assert_eq!(global.java_scheduling, JavaScheduling::System);
    let affinity: GameOptions =
        serde_json::from_str(r#"{"java_scheduling":"core_affinity"}"#).unwrap();
    assert_eq!(affinity.java_scheduling, JavaScheduling::CoreAffinity);
    global.java_scheduling = JavaScheduling::GameFirst;
    let local: InstanceOptions = serde_json::from_str("{}").unwrap();
    assert_eq!(
        local.resolve(&global).java_scheduling,
        JavaScheduling::GameFirst
    );
    let local = InstanceOptions {
        java_scheduling: Some(JavaScheduling::System),
        ..local
    };
    let restored: InstanceOptions =
        serde_json::from_str(&serde_json::to_string(&local).unwrap()).unwrap();
    assert_eq!(
        restored.resolve(&global).java_scheduling,
        JavaScheduling::System
    );
}

#[test]
fn workers_are_limited_by_cores_capacity_and_process_cpu_budget() {
    let cpus: Vec<_> = (0..12)
        .map(|n| Cpu {
            id: n,
            l3_bytes: None,
            core: if n < 8 { n / 2 } else { n - 4 },
            capacity: Some(if n < 8 { 2 } else { 1 }),
            node: Some(0),
            cache: Some(n / 8),
        })
        .collect();
    let topology = Topology::from_cpus(&cpus).unwrap();
    assert_eq!(
        topology,
        Topology {
            logical: 12,
            cores: 8,
            fast: 4,
            caches: 2,
            nodes: 1,
            cpus,
        }
    );
    assert_eq!(topology.workers(12), 4);
    assert_eq!(topology.workers(4), 2);
    assert!(Topology::from_cpus(&[]).is_none());

    for major in [17, 21, 25] {
        assert_eq!(worker_limit(major, &[], &topology, 12), Some(4));

        for arg in [
            "-Dmax.bg.threads=7",
            "-Dmax.bg.threads",
            "-XX:ActiveProcessorCount=5",
        ] {
            assert_eq!(worker_limit(major, &[arg.into()], &topology, 12), None);
        }
    }

    assert_eq!(worker_limit(8, &[], &topology, 12), None);
}

#[test]
fn thread_names_preserve_pause_workers_and_user_settings() {
    let policy = Policy::plan(21, HOTSPOT, &[]).unwrap();
    for (name, role) in [
        ("Render thread", Role::Render),
        ("Client thread", Role::Render),
        ("Server thread", Role::Server),
        ("Worker-Main-2", Role::Worker),
        ("IO-Worker-1", Role::Io),
        ("C2 CompilerThre", Role::Compiler),
        ("C1 CompilerThread0", Role::Compiler),
        ("G1 Conc#2", Role::ConcurrentGc),
        ("G1 Refine#0", Role::ConcurrentGc),
    ] {
        assert_eq!(policy.role(name), Some(role), "{name}");
    }

    for name in [
        "GC Thread#1",
        "VM Thread",
        "G1 Main Marker",
        "ZWorker#2",
        "ForkJoinPool-1",
        "Worker-Main-mod",
        "Render thread 2",
        "Sodium",
        "Server IO #3",
    ] {
        assert_eq!(policy.role(name), None, "{name}");
    }

    for arg in [
        "@args",
        "-XX:Flags=flags",
        "-XX:ThreadPriorityPolicy=1",
        "-XX:-UseThreadPriorities",
    ] {
        assert!(Policy::plan(17, HOTSPOT, &[arg.into()]).is_none());
    }

    let policy = Policy::plan(
        21,
        HOTSPOT,
        &["-XX:CICompilerCount=3".into(), "-XX:+UseG1GC".into()],
    )
    .unwrap();
    assert_eq!(policy.role("G1 Conc#0"), None);
    assert_eq!(policy.role("C1 CompilerThre"), None);
    assert_eq!(policy.role("Worker-Main-1"), Some(Role::Worker));
    assert_eq!(
        Policy::plan(17, "Eclipse OpenJ9 VM", &[])
            .unwrap()
            .role("C2 CompilerThread1"),
        None
    );
}

#[test]
fn scheduling_does_not_accumulate_and_tid_reuse_is_safe() {
    let mut state = Scan::default();
    state.visit(1, 99, Role::Compiler, || Ok(true));
    state.visit(1, 99, Role::Compiler, || panic!("repeated scheduling"));
    state.visit(1, 100, Role::Compiler, || Ok(true));
    state.visit(2, 100, Role::Compiler, || {
        Err(io::ErrorKind::PermissionDenied.into())
    });
    state.visit(2, 100, Role::Compiler, || panic!("repeated failure"));
    assert_eq!((state.changed, state.failed), (2, 1));
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a local JDK and procfs"]
fn real_hotspot_threads_preserve_game_and_gc_priorities() -> io::Result<()> {
    use std::{
        fs,
        io::{BufRead, BufReader, Read},
        process::{Command, Stdio},
    };
    let root = tempfile::tempdir()?;
    let source = root.path().join("SchedulingTest.java");
    fs::write(
        &source,
        r#"
public class SchedulingTest {
    static volatile boolean running;
    static volatile long sink;
    static void work() {
        long x = 1;
        while (running) {
            for (int i = 0; i < 4096; ++i) x = x * 1664525 + 1013904223;
            sink = x;
        }
    }
    public static void main(String[] args) throws Exception {
        Thread.currentThread().setName("Render thread");
        java.util.concurrent.CountDownLatch start = new java.util.concurrent.CountDownLatch(1);
        java.util.concurrent.CountDownLatch ready = new java.util.concurrent.CountDownLatch(6);
        for (String name : new String[] {
            "Server thread","Worker-Main-1","IO-Worker-1",
            "IO-Worker-2","GC Thread#99","Mod thread"}) {
            Thread thread = new Thread(() -> {
                ready.countDown();
                try {
                    start.await();
                    if (name.equals("Server thread") || name.startsWith("IO-Worker-")) work();
                    Thread.sleep(30000);
                } catch (InterruptedException e) {}
            },name);
            thread.setDaemon(true);
            thread.start();
        }
        ready.await();
        System.out.println("ready");
        if (System.in.read() != -1) {
            Thread stop = new Thread(() -> {
                try { System.in.read(); } catch (Exception e) {}
                running = false;
            });
            stop.setDaemon(true);
            running = true;
            stop.start();
            start.countDown();
            work();
            Thread.currentThread().setName("Renamed");
            System.out.println("renamed");
            System.in.read();
        }
    }
}
"#,
    )?;
    assert!(
        Command::new("javac")
            .args(["--release", "8"])
            .arg(source)
            .status()?
            .success()
    );
    let java = std::env::var_os("BAMBOO_TEST_JAVA").unwrap_or("java".into());
    let mut child = Command::new(java)
        .current_dir(root.path())
        .args(["-Xms32m", "-Xmx64m", "-XX:+UseG1GC", "SchedulingTest"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut ready = String::new();
    let mut output = BufReader::new(child.stdout.take().unwrap());

    output.read_line(&mut ready)?;
    assert_eq!(ready.trim(), "ready");
    let tid = child.id();
    let priorities = || -> io::Result<HashMap<String, i32>> {
        let mut values = HashMap::new();
        for entry in fs::read_dir(format!("/proc/{tid}/task"))? {
            let Ok(line) = fs::read_to_string(entry?.path().join("stat")) else {
                continue;
            };

            let (name, rest) = line.split_once('(').unwrap().1.rsplit_once(')').unwrap();
            values.insert(
                name.into(),
                rest.split_ascii_whitespace()
                    .nth(16)
                    .unwrap()
                    .parse()
                    .unwrap(),
            );
        }

        Ok(values)
    };

    let before = priorities()?;
    let mut log = tempfile::tempfile()?;

    // Simulate only the two Intel PMU cpu lists. Keep real allowed CPUs,
    // SMT, NUMA, cache discovery and kernel placement for the entire test.
    let host = platform::topology().unwrap();
    let mut ids: Vec<_> = host.cpus.iter().map(|c| c.id).collect();

    ids.sort_unstable();
    let mut cores: Vec<_> = host.cpus.iter().map(|c| c.core).collect();
    cores.sort_unstable();
    cores.dedup();
    assert!(
        cores.len() >= 4 && host.nodes == 1,
        "requires four cores on one node"
    );
    let (game, background): (Vec<_>, Vec<_>) = ids.iter().copied().partition(|id| {
        let cpu = host.cpus.iter().find(|c| c.id == *id).unwrap();
        cores.binary_search(&cpu.core).unwrap() % 2 == 0
    });

    for (pmu, list) in [("cpu_core", &game), ("cpu_atom", &background)] {
        let dir = root.path().join(pmu);
        fs::create_dir(&dir)?;
        fs::write(
            dir.join("cpus"),
            list.iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(","),
        )?;
    }

    let topology = platform::topology_with_pmu(root.path()).unwrap();
    let plan = Placement::detect(&topology).unwrap();
    assert_eq!(plan.strategy, placement::Strategy::Hybrid);
    assert_eq!(plan.game, game);
    assert_eq!(plan.background, background);
    eprintln!(
        "host cores={}, L3 domains={}, native plan={:?}, simulated={plan:?}",
        host.cores,
        host.caches,
        Placement::detect(&host)
    );
    let mut policy = Policy::plan(17, HOTSPOT, &[]).unwrap();
    policy.placement = Some(plan);
    let threads: HashMap<String, i32> = fs::read_dir(format!("/proc/{tid}/task"))?
        .flatten()
        .filter_map(|e| {
            Some((
                fs::read_to_string(e.path().join("comm"))
                    .ok()?
                    .trim()
                    .to_string(),
                e.file_name().to_str()?.parse().ok()?,
            ))
        })
        .collect();
    let affinity = |name: &str| -> Vec<u32> {
        let mut mask = unsafe { std::mem::zeroed::<libc::cpu_set_t>() };
        assert_eq!(
            unsafe {
                libc::sched_getaffinity(threads[name], size_of::<libc::cpu_set_t>(), &mut mask)
            },
            0
        );

        (0..libc::CPU_SETSIZE as u32)
            .filter(|&id| unsafe { libc::CPU_ISSET(id as usize, &mask) })
            .collect()
    };
    let mut pinned = unsafe { std::mem::zeroed::<libc::cpu_set_t>() };

    unsafe { libc::CPU_SET(ids[0] as usize, &mut pinned) };
    assert_eq!(
        unsafe {
            libc::sched_setaffinity(
                threads["IO-Worker-2"],
                size_of::<libc::cpu_set_t>(),
                &pinned,
            )
        },
        0
    );
    let monitor = Monitor::start(&child, policy, &log)?;
    thread::sleep(Duration::from_millis(500));
    assert_eq!(affinity("Render thread"), ids);
    monitor.game_ready();
    let wait_for = |expected: &[u32]| {
        for _ in 0..250 {
            if affinity("Render thread") == expected {
                return;
            }

            thread::sleep(Duration::from_millis(20));
        }

        assert_eq!(affinity("Render thread"), expected);
    };
    wait_for(&game);
    thread::sleep(Duration::from_millis(150));
    let after = priorities()?;
    assert_eq!(affinity("Server thread"), game);
    assert_eq!(affinity("IO-Worker-1"), background);
    assert_eq!(affinity("IO-Worker-2"), [ids[0]]);

    for name in ["Mod thread", "GC Thread#99", "Worker-Main-1", "VM Thread"] {
        assert_eq!(affinity(name), ids, "{name}");
    }

    for name in ["C1 CompilerThre", "C2 CompilerThre"] {
        if threads.contains_key(name) {
            let mask = affinity(name);
            eprintln!("{name} CPUs={mask:?}");
            assert_eq!(mask, background);
        }
    }

    // Confirm execution, not just successful affinity writes. stat fields
    // 14/15 are CPU ticks and field 39 is the last CPU actually used.
    let observe = |name: &str| -> io::Result<(u64, u32)> {
        let line = fs::read_to_string(format!("/proc/{tid}/task/{}/stat", threads[name]))?;
        let fields: Vec<_> = line
            .rsplit_once(')')
            .unwrap()
            .1
            .split_ascii_whitespace()
            .collect();
        let ticks = fields[11].parse::<u64>().unwrap() + fields[12].parse::<u64>().unwrap();

        Ok((ticks, fields[36].parse().unwrap()))
    };
    let roles = [
        ("Render thread", game.as_slice()),
        ("Server thread", &game),
        ("IO-Worker-1", &background),
        ("IO-Worker-2", &ids[..1]),
    ];
    child.stdin.as_mut().unwrap().write_all(b"x")?;
    thread::sleep(Duration::from_millis(100));
    let mut observations = HashMap::new();
    for (name, _) in roles {
        observations.insert(name, (observe(name)?.0, HashSet::new()));
    }

    let start = std::time::Instant::now();
    for _ in 0..100 {
        thread::sleep(Duration::from_millis(10));

        for (name, expected) in roles {
            let (_, cpu) = observe(name)?;
            assert!(
                expected.contains(&cpu),
                "{name} ran on CPU {cpu} outside {expected:?}"
            );
            observations.get_mut(name).unwrap().1.insert(cpu);
        }
    }

    for (name, (ticks, cpus)) in observations {
        let delta = observe(name)?.0 - ticks;
        assert!(delta > 0, "{name} did not run");
        eprintln!(
            "{name}: 100 samples, CPUs={cpus:?}, ticks={delta}, elapsed={:?}",
            start.elapsed()
        );
    }

    child.stdin.as_mut().unwrap().write_all(b"x")?;
    ready.clear();
    output.read_line(&mut ready)?;
    assert_eq!(ready.trim(), "renamed");
    wait_for(&ids);
    drop(child.stdin.take());
    assert!(child.wait()?.success());
    drop(monitor);
    use std::io::Seek;
    log.rewind()?;
    let mut output = String::new();
    log.read_to_string(&mut output)?;
    eprintln!("{output}");
    assert!(output.contains("failed=0, affinity applied="));
    assert!(output.contains("restored=1, skipped=1, failed=0"));

    for (name, nice) in &before {
        if name.starts_with("GC Thread#") || name == "VM Thread" || name == "G1 Main Marker" {
            assert_eq!(after[name], *nice, "{name}");
        }
    }

    for (name, delta) in [
        ("Render thread", 0),
        ("Server thread", 0),
        ("Mod thread", 0),
        ("GC Thread#99", 0),
        ("Worker-Main-1", 1),
        ("IO-Worker-1", 3),
    ] {
        assert_eq!(after[name], before[name] + delta, "{name}");
    }

    Ok(())
}

#[test]
fn dual_l3_keeps_smt_siblings_together_and_prefers_larger_cache() {
    let mut cpus: Vec<_> = (0..32)
        .rev()
        .map(|id| Cpu {
            id,
            core: id % 16,
            cache: Some(id % 2),
            node: Some(0),
            capacity: Some(1024),
            l3_bytes: Some(32 << 20),
        })
        .collect();
    let plan = Placement::detect(&Topology::from_cpus(&cpus).unwrap()).unwrap();
    assert_eq!(plan.game, (0..32).step_by(2).collect::<Vec<_>>());

    for cpu in &mut cpus {
        if cpu.cache == Some(1) {
            cpu.l3_bytes = Some(96 << 20);
        }
    }

    let x3d = Placement::detect(&Topology::from_cpus(&cpus).unwrap()).unwrap();
    assert_eq!(x3d.game, plan.background);
    assert_eq!(x3d.background, plan.game);
    cpus[0].l3_bytes = None;
    assert!(Placement::detect(&Topology::from_cpus(&cpus).unwrap()).is_none());
}

#[test]
fn hybrid_uses_cpu_set_ids_and_declines_ambiguous_or_tiny_pools() {
    let mut cpus: Vec<_> = (0..32)
        .map(|n| Cpu {
            id: 100 + 2 * n,
            core: if n < 16 { n % 8 } else { n - 8 },
            cache: Some(0),
            node: Some(0),
            capacity: Some(if n < 16 { 8 } else { 0 }),
            l3_bytes: Some(36 << 20),
        })
        .collect();
    let detect = |cpus: &[Cpu]| Placement::detect(&Topology::from_cpus(cpus).unwrap());
    let groups = detect(&cpus).unwrap();

    assert_eq!(groups.game, (100..132).step_by(2).collect::<Vec<_>>());
    assert_eq!(groups.background, (132..164).step_by(2).collect::<Vec<_>>());
    assert!(detect(&cpus[..16]).is_none());
    assert!(detect(&cpus[..17]).is_none());
    cpus[0].node = Some(1);
    assert!(detect(&cpus).is_none());
    cpus[0].node = Some(0);
    cpus[0].capacity = None;
    assert!(detect(&cpus).is_none());
    cpus[0].capacity = Some(0);
    assert!(detect(&cpus).is_none(), "conflicting sibling classes");
}

#[test]
fn hybrid_prefers_core_class_over_cache_and_rejects_partial_masks() {
    let mut cpus: Vec<_> = (0..16)
        .map(|id| Cpu {
            id,
            core: id,
            node: Some(0),
            capacity: Some(if id % 2 == 0 { 2 } else { 1 }),
            cache: Some(id / 8),
            l3_bytes: Some(16 << 20),
        })
        .collect();
    let detect = |cpus: &[Cpu]| Placement::detect(&Topology::from_cpus(cpus).unwrap());
    let plan = detect(&cpus).unwrap();

    assert_eq!(plan.game, (0..16).step_by(2).collect::<Vec<_>>());
    assert_eq!(plan.background, (1..16).step_by(2).collect::<Vec<_>>());
    cpus[0].capacity = None;
    assert!(detect(&cpus).is_none());
    cpus[0].capacity = Some(3);
    assert!(detect(&cpus).is_none());
}

#[test]
fn delayed_placement_follows_role_changes_without_claiming_user_pins() {
    let plan = Placement {
        strategy: placement::Strategy::Hybrid,
        allowed: vec![0, 1, 2, 3],
        game: vec![0, 2],
        background: vec![1, 3],
    };
    let mut state = Bindings::default();
    state.visit(&plan, 5, 1, Some(Role::Render), |_, _| {
        panic!("before game ready")
    });
    state.ready = true;

    for role in [Role::Worker, Role::ConcurrentGc] {
        state.visit(&plan, 3, 1, Some(role), |_, _| panic!("unrestricted"));
    }

    state.visit(&plan, 5, 1, Some(Role::Render), |old, new| {
        assert_eq!(old, None);
        assert_eq!(new, Some(plan.game.as_slice()));
        Ok(true)
    });
    state.visit(&plan, 5, 1, Some(Role::Server), |_, _| panic!("same pool"));
    state.visit(&plan, 5, 1, Some(Role::Compiler), |old, new| {
        assert_eq!(old, Some(plan.game.as_slice()));
        assert_eq!(new, Some(plan.background.as_slice()));
        Ok(true)
    });
    state.visit(&plan, 5, 1, None, |old, new| {
        assert_eq!(old, Some(plan.background.as_slice()));
        assert_eq!(new, None);
        Ok(true)
    });
    state.visit(&plan, 6, 1, Some(Role::Io), |_, _| Ok(false));
    state.visit(&plan, 6, 1, None, |_, _| {
        panic!("must not restore external mask")
    });
    state.visit(&plan, 7, 1, Some(Role::Render), |_, _| Ok(true));
    state.visit(&plan, 7, 2, None, |_, _| panic!("recycled tid"));
    assert_eq!((state.applied, state.restored, state.skipped), (3, 1, 1));
}
