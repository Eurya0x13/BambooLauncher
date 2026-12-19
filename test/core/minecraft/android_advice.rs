use super::*;

#[test]
fn advice_requires_evidence_and_preserves_unrelated_options() -> Result<()> {
    let info = MemoryInfo {
        total_mib: 8192,
        available_mib: 3072,
    };

    for rates in [vec![10; 4], vec![30; 5], vec![60, 60, 60, 10, 12]] {
        assert_eq!(
            Advice::derive(info, false, 100, "GPU".into(), rates).scale,
            100
        );
    }

    let even = Advice::derive(info, false, 100, "GPU".into(), vec![20, 21, 22, 32, 50, 60]);
    assert_eq!(even.measured, Some(27));
    let sample = Advice::derive(info, true, 100, "GPU".into(), vec![24, 23, 20, 23, 120]);
    assert_eq!(
        (sample.measured, sample.scale, sample.distance),
        (Some(23), 80, 4)
    );
    assert!(sample.heap <= 2560);
    assert_eq!(
        Advice::derive(info, false, 75, "GPU".into(), vec![20; 5]).scale,
        75
    );
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("options.txt");
    std::fs::write(&file, "renderDistance:10\r\nlang:zh_cn\r\n")?;
    apply_distance(dir.path(), sample.distance)?;
    assert_eq!(
        std::fs::read_to_string(file)?,
        "renderDistance:4\r\nlang:zh_cn\r\n"
    );

    Ok(())
}

#[test]
fn reads_only_complete_world_samples_and_requires_renderer_identity() -> Result<()> {
    let instance = tempfile::tempdir()?;
    let log = super::super::log_path(instance.path());
    std::fs::create_dir_all(log.parent().unwrap())?;
    let read = || Advice::read(instance.path(), false, 100).unwrap();
    let rates = "Bamboo world fps: 22\n".repeat(5);
    std::fs::write(&log, format!("Bamboo graphics: GLES -  / 3.2\n{rates}"))?;
    let missing = read();
    assert!(missing.gpu.is_empty());
    assert_eq!((missing.measured, missing.scale), (Some(22), 100));

    let mut data = String::from("Bamboo graphics: Zink - Adreno / GL 4.6\n");
    let prefix = "\nBamboo world fps: 12";
    data.push_str(&"x".repeat(128 * 1024 - data.len() - prefix.len()));
    data.push_str(prefix);
    data.push_str("0\n");
    data.push_str(&"x".repeat(150 * 1024));
    data.push('\n');
    data.push_str(&"Bamboo world fps: 24\n".repeat(4));
    std::fs::write(&log, &data)?;
    let short = read();
    assert_eq!(short.gpu, "Zink - Adreno");
    assert_eq!((short.measured, short.scale), (None, 100));
    data.push_str("Bamboo world fps: 28\nBamboo world fps: 120\n");
    std::fs::write(&log, &data)?;
    let enough = read();
    assert_eq!((enough.measured, enough.scale), (Some(24), 80));
    assert_eq!(std::fs::read_to_string(log)?, data);
    assert!(!instance.path().join("game/options.txt").exists());

    Ok(())
}
