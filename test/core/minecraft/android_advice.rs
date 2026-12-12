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
