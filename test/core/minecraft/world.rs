use super::*;
use flate2::{Compression, write::GzEncoder};
use zip::{ZipWriter, write::SimpleFileOptions};

#[test]
fn imports_a_nested_java_world_without_external_files_or_session_lock() -> Result<()> {
    let root = tempfile::tempdir()?;
    let source = root.path().join("map.zip");
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());

    encoder.write_all(b"\x0a\x00\x00\x0a\x00\x04Data\x00\x00")?;
    let level = encoder.finish()?;
    let mut zip = ZipWriter::new(File::create(&source)?);
    let options = SimpleFileOptions::default();

    for (name, bytes) in [
        ("map/readme.txt", b"readme".as_slice()),
        ("map/My World/level.dat", &level),
        ("map/My World/region/r.0.0.mca", b"region"),
        ("map/My World/session.lock", b"lock"),
    ] {
        zip.start_file(name, options)?;
        zip.write_all(bytes)?;
    }

    zip.finish()?;

    let control = Control::default();
    let result = stage_world(
        WorldRequest {
            instance: root.path().to_path_buf(),
            source: source.clone().into(),
        },
        &control,
    )?;
    assert_eq!(result.name, "My World");
    assert_eq!(
        fs::read(result.world().join("region/r.0.0.mca"))?,
        b"region"
    );
    assert_eq!(fs::read(result.world().join("level.dat"))?, level);
    assert!(!result.world().join("readme.txt").exists());
    assert!(!result.world().join("session.lock").exists());
    assert_eq!(control.snapshot().files, 2);
    assert!(source.is_file());

    Ok(())
}
