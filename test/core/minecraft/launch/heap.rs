use super::*;

#[test]
fn estimate_counts_only_enabled_mod_files() {
    let game = tempfile::tempdir().unwrap();
    let dir = game.path().join("mods");
    assert_eq!(active_mods(game.path()).map(|m| m.len()), Some(0));
    fs::create_dir_all(dir.join("directory.jar")).unwrap();

    for name in ["a.jar", "b.litemod", "c.jar.disabled", "notes"] {
        fs::write(dir.join(name), []).unwrap();
    }

    assert_eq!(active_mods(game.path()).map(|m| m.len()), Some(2));
    assert_eq!(estimate(17, Some(0), false), 2048);
    assert!(estimate(17, Some(200), true) > estimate(17, Some(0), true));
}

#[test]
fn history_requires_sustained_live_heap_and_ignores_one_spike() {
    let line = "[62001ms] GC(7) Pause Young (Normal) 1800M->1024M(2048M) 4.1ms\n";
    assert_eq!(history(&line.repeat(7)), None);
    let data = line.replace("62001", "1000") + &line.repeat(9) + &line.replace("1024M", "1792M");
    assert_eq!(history(&data).unwrap().live, 1024);
    assert!(
        history(&data.replace("4.1ms", "400ms"))
            .unwrap()
            .pause_fraction
            > 0.05
    );
    assert_eq!(history(&data.replace("62001", "30000")), None);
    assert_eq!(history(&data.replace("1024M", "broken")), None);
}

#[test]
fn feedback_is_bounded_and_optional() {
    let host = MemoryInfo {
        total_mib: 8192,
        available_mib: 3072,
    };
    assert!(host.heap_budget(8192) <= 2560);
    let game = tempfile::tempdir().unwrap();
    let mut args = vec![];
    assert_eq!(
        gc_option(game.path(), game.path(), &mut args),
        Some(String::new())
    );
    assert_eq!(args.len(), 1);
    let name = args[0]
        .split("file=")
        .nth(1)
        .unwrap()
        .split(':')
        .next()
        .unwrap();
    fs::create_dir(game.path().join(format!("{name}.0"))).unwrap();
    assert_eq!(gc_option(game.path(), game.path(), &mut args), None);
    assert_eq!(args.len(), 1);
    gc_option(game.path(), Path::new("another-instance"), &mut args);
    assert_ne!(args[0], args[1]);
}

#[test]
fn explicit_initial_heap_is_in_mib() {
    assert_eq!(initial_heap("-Xms4G"), Some(4096));
    assert_eq!(initial_heap("-XX:InitialHeapSize=1048577"), Some(2));
    assert_eq!(initial_heap("-Xms256m"), Some(256));
    assert_eq!(initial_heap("-Xmx2G"), None);
}

fn session(id: u32, live: u32, pause: u32) -> String {
    (1..=40)
        .map(|n| {
            format!(
                "[{}ms] GC({n}) Pause Young 4000M->{live}M(4096M) {pause}ms\n",
                n * 10000 + id
            )
        })
        .collect()
}

#[test]
fn feedback_survives_restarts_without_replaying_or_mixing_instances() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("logs")).unwrap();
    let run = |profile: &str, data: &str, budget| {
        learn(dir.path(), profile.into(), data, 4096, 2048, 8192, budget)
    };
    assert_eq!(run("pack", "", 8192), 4096);
    let pressure = session(1, 3072, 600);
    assert_eq!(run("pack", &pressure, 8192), 6144);
    let low = session(2, 1024, 10);
    for _ in 0..5 {
        assert_eq!(run("pack", &low, 8192), 6144);
    }

    assert_eq!(run("pack", &session(3, 1024, 10), 8192), 6144);
    assert_eq!(run("pack", &session(4, 1024, 10), 8192), 5888);
    assert_eq!(run("pack", "short", 8192), 5888);
    assert_eq!(run("new", &pressure, 8192), 4096);
    assert_eq!(run("new", &pressure, 8192), 4096);
    fs::write(dir.path().join("logs/bamboo-heap.json"), "bad").unwrap();
    assert_eq!(run("new", &session(5, 3072, 600), 8192), 4096);
}

#[test]
fn device_pressure_does_not_train_a_smaller_heap() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("logs")).unwrap();

    for i in 0..6 {
        let target = learn(
            dir.path(),
            "pack".into(),
            &session(i, 800, 1),
            4096,
            2048,
            8192,
            if i < 5 { 2048 } else { 8192 },
        );
        assert_eq!(target, 4096);
    }
}

#[test]
fn hysteresis_bounds_and_noise() {
    let mut state = Controller {
        profile: String::new(),
        target: 4096,
        low_sessions: 0,
        last_log: String::new(),
        budget_limited: false,
    };
    let mut observe = |live, pause_fraction, sustained| {
        state.observe(
            Sample {
                live,
                pause_fraction,
                sustained,
            },
            2048,
            8192,
        );
        state.target
    };

    for _ in 0..10 {
        assert_eq!(observe(1300, 0.01, false), 4096);
        assert_eq!(observe(1300, 0.09, true), 4096);
        assert_eq!(observe(1300, 0.01, true), 4096);
        assert_eq!(observe(2300, 0.01, true), 4096);
    }

    assert_eq!(observe(3200, 0.01, true), 4864);
    assert_eq!(observe(6000, 0.1, true), 8192);

    for _ in 0..90 {
        observe(500, 0.0, true);
    }

    assert_eq!(state.target, 2048);
}

#[test]
fn explicit_collection_does_not_raise_pressure() {
    let data = session(1, 1800, 5);
    let exit = "[401000ms] GC(42) Pause Full (System.gc()) 932M->634M(2148M) 541.083ms\n";
    assert_eq!(history(&data), history(&(data + exit)));
}

#[test]
fn modded_cold_start_has_headroom_and_can_shrink() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("logs")).unwrap();
    let cold = estimate(17, Some(2), true);
    let floor = estimate(17, Some(0), true);
    let run = |log: &str| learn(dir.path(), "fabric".into(), log, cold, floor, 8192, 8192);
    let target = run("");

    assert_eq!(target, 4096);
    assert_eq!(run(&session(1, 800, 1)), 4096);
    assert_eq!(run(&session(2, 800, 1)), 4096);
    assert_eq!(run(&session(3, 800, 1)), 3840);
    assert_eq!(estimate(21, Some(100), true), 5120);
    assert_eq!(estimate(25, Some(0), false), 2560);
    assert_eq!(estimate(8, Some(0), false), 1536);
    let host = MemoryInfo {
        total_mib: 8192,
        available_mib: 6144,
    };
    assert_eq!(
        MemoryInfo::allocation(Some(host), Default::default(), true),
        target
    );
    assert_eq!(host.heap_budget(target), target);
    assert!(
        MemoryInfo {
            available_mib: 3072,
            ..host
        }
        .heap_budget(target)
            < target
    );
}
