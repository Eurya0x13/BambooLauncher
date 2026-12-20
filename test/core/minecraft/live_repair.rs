#[path = "jar.rs"]
mod fixture;
use bamboo_diagnostics::diagnostics::audit;
use fixture::jar;

#[test]
#[ignore = "uses Modrinth and downloads one real client mod into a temporary directory"]
fn live_modrinth_repair() -> anyhow::Result<()> {
    use crate::minecraft::{
        Job,
        Loader::Fabric,
        modrinth::{InstalledMod, ModRecord, RepairRequest},
    };
    let root = tempfile::tempdir()?;
    let mods = root.path().join("game/mods");
    std::fs::create_dir_all(&mods)?;
    std::fs::write(
        mods.join("consumer.jar"),
        jar(&[(
            "fabric.mod.json",
            br#"{"id":"consumer","version":"1","depends":{"lithium":"*"}}"#,
        )]),
    )?;
    let installed = vec![InstalledMod {
        record: ModRecord::local("consumer.jar"),
        enabled: true,
    }];
    let target = audit(&mods, Fabric, "1.21.4", Some("0.17.3"))?
        .findings
        .remove(0)
        .repair
        .unwrap();
    let job = Job::start_repair(RepairRequest {
        directory: root.path().into(),
        game: "1.21.4".into(),
        loader: Fabric,
        build: Some("0.17.3".into()),
        installed: installed.clone(),
        target,
    })?;
    let plan = job.wait_result()?;

    assert_eq!(plan.files()[0].record.project_id, "gvQqBUqZ");
    assert_eq!(std::fs::read_dir(&mods)?.count(), 1);
    let (stage, files, original) = plan.verify(root.path(), installed)?;
    assert!(original.is_none());

    for f in files {
        std::fs::rename(
            stage.path().join(&f.record.filename),
            mods.join(f.record.filename),
        )?;
    }

    assert!(
        audit(&mods, Fabric, "1.21.4", Some("0.17.3"))?
            .findings
            .is_empty()
    );

    Ok(())
}
