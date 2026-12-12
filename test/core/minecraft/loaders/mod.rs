use super::*;

#[test]
fn maven_coordinates_and_neoforge_version_families() -> Result<()> {
    assert_eq!(
        coordinate_path("net.neoforged:neoform:1.21.1:mappings@txt")?,
        Path::new("net/neoforged/neoform/1.21.1/neoform-1.21.1-mappings.txt"),
    );
    assert!(coordinate_path("org.example:../outside:1").is_err());
    assert_eq!(neo_prefix("1.21.1").as_deref(), Some("21.1."));
    assert_eq!(neo_prefix("26.3").as_deref(), Some("26.3.0."));
    assert!(neo_prefix("26.4-snapshot-3").is_none());
    Ok(())
}

#[cfg(all(unix, not(target_os = "android")))]
#[test]
fn forge_processor_repair_verifies_before_replacing_only_the_damaged_output() -> Result<()> {
    use std::{
        io::{Cursor, Write as _},
        os::unix::fs::PermissionsExt as _,
        time::{Duration, UNIX_EPOCH},
    };

    use serde_json::json;
    use sha1::{Digest as _, Sha1};
    use zip::{ZipWriter, write::SimpleFileOptions};

    let root = tempfile::tempdir()?;
    let cache = root.path().join("minecraft");
    fs::create_dir(&cache)?;
    let game = "fixture-minecraft";
    let id = "fixture-forge";
    let installer = cache.join("installer.jar");
    let client = cache.join("client.jar");
    fs::write(&client, "client fixture")?;
    let java = root.path().join("java-fixture");
    let runtime = crate::minecraft::java::Runtime {
        executable: java.clone(),
        major: 21,
        version: "21".into(),
        vendor: "fixture".into(),
        vm_name: String::new(),
        arch: std::env::consts::ARCH.into(),
    };
    let mut processor = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    processor.start_file("META-INF/MANIFEST.MF", options)?;
    processor.write_all(b"Main-Class: test.Processor\n")?;
    processor.start_file("test/Processor.class", options)?;
    processor.write_all(&[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 61])?;
    let processor = processor.finish()?.into_inner();
    let sha = |data: &[u8]| hex::encode(Sha1::digest(data));
    let output = b"verified";
    let processor_path = "fixture/processor/1/processor-1.jar";
    let generated_path = Path::new("libraries/fixture/generated/1/generated-1.jar");
    let coordinates = "[fixture:generated:1]";
    let mut install_zip = ZipWriter::new(File::create(&installer)?);
    install_zip.start_file("install_profile.json", options)?;
    install_zip.write_all(&serde_json::to_vec(&json!({
        "minecraft": game, "version": id,
        "libraries": [{"name": "fixture:processor:1", "downloads": {"artifact": {
            "path": processor_path, "url": "", "sha1": sha(&processor), "size": processor.len(),
        }}}],
        "processors": [{"jar": "fixture:processor:1", "args": ["--output", coordinates], "outputs": {coordinates: sha(output)}}],
    }))?)?;
    install_zip.start_file("version.json", options)?;
    install_zip.write_all(&serde_json::to_vec(&json!({
        "id": id, "inheritsFrom": game, "mainClass": "test.Game",
        "libraries": [{"name": "fixture:generated:1", "downloads": {"artifact": {
            "path": generated_path.strip_prefix("libraries")?, "url": "", "sha1": sha(output), "size": output.len(),
        }}}],
    }))?)?;
    install_zip.start_file(format!("maven/{processor_path}"), options)?;
    install_zip.write_all(&processor)?;
    install_zip.finish()?;

    let control = Control::default();
    let mut plan = forge::prepare(
        &files::agent(),
        &cache,
        game,
        installer,
        FORGE_MAVEN,
        &Platform::current()?,
        &control,
    )?;
    let target = cache.join(generated_path);
    fs::create_dir_all(target.parent().unwrap())?;
    fs::write(&target, b"damaged!")?;
    let script = plan.script.as_ref().context("fixture processor missing")?;
    fs::write(&java, "#!/bin/sh\nprintf '%s' 'bad hash' > \"$6\"\n")?;
    fs::set_permissions(&java, fs::Permissions::from_mode(0o700))?;
    assert!(
        script
            .run(&cache, game, &client, None, &runtime, &control)
            .is_err()
    );
    assert_eq!(fs::read(&target)?, b"damaged!");
    fs::write(&java, "#!/bin/sh\nprintf '%s' verified > \"$6\"\n")?;
    script.run(&cache, game, &client, None, &runtime, &control)?;
    assert_eq!(fs::read(&target)?, output);
    let old = UNIX_EPOCH + Duration::from_secs(1_000_000);
    File::options()
        .write(true)
        .open(&target)?
        .set_modified(old)?;
    let fingerprints = script.run(&cache, game, &client, None, &runtime, &control)?;
    assert_eq!(target.metadata()?.modified()?, old);
    plan.write_profile(&cache, fingerprints, &control)?;
    let record = ProfileIntegrity::read(&cache, id)?.context("loader audit record missing")?;
    assert_eq!(record.outputs[generated_path].sha1, sha(output));
    assert_eq!(
        record.outputs[&Path::new("libraries").join(processor_path)].sha1,
        sha(&processor)
    );
    Ok(())
}
