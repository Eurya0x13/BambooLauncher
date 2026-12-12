use super::*;
use crate::minecraft::settings::{GameOptions, InstanceOptions};

const HOTSPOT: &str = "OpenJDK 64-Bit Server VM";

#[test]
fn scheduling_is_opt_in_and_overrides_round_trip() {
    let mut global: GameOptions = serde_json::from_str("{}").unwrap();
    assert_eq!(global.java_scheduling, JavaScheduling::System);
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
            nodes: 1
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
    public static void main(String[] args) throws Exception {
        for (String name : new String[] {"Render thread","Server thread","Worker-Main-1","IO-Worker-1","GC Thread#99","Mod thread"}) {
            Thread thread = new Thread(() -> {
                try { Thread.sleep(15000); } catch (InterruptedException e) {}
            },name);
            thread.setDaemon(true);
            thread.start();
        }
        System.out.println("ready");
        System.in.read();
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
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut ready)?;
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
    let monitor = Monitor::start(&child, Policy::plan(17, HOTSPOT, &[]).unwrap(), &log)?;
    thread::sleep(Duration::from_millis(1100));
    let after = priorities()?;
    drop(child.stdin.take());
    assert!(child.wait()?.success());
    drop(monitor);
    use std::io::Seek;
    log.rewind()?;
    let mut output = String::new();
    log.read_to_string(&mut output)?;
    eprintln!("{output}Before: {before:?}\nAfter: {after:?}");
    assert!(output.contains("failed=0"));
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
