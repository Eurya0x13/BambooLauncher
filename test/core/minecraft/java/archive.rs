use super::*;

#[test]
fn zip_rejects_links_escaping_runtime() -> Result<()> {
    use zip::{ZipWriter, write::SimpleFileOptions};

    let work = tempfile::tempdir()?;
    let path = work.path().join("runtime.zip");
    let mut zip = ZipWriter::new(File::create(&path)?);

    zip.add_symlink(
        "runtime/bin/java",
        "../../../outside",
        SimpleFileOptions::default(),
    )?;
    zip.finish()?;
    let destination = work.path().join("unpacked");
    fs::create_dir(&destination)?;
    assert!(extract_zip(File::open(path)?, &destination, &Control::default()).is_err());
    assert!(!destination.join("runtime/bin/java").is_symlink());

    Ok(())
}
