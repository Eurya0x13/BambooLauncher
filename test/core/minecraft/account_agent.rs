use super::*;

#[test]
fn host_agent_syntax_and_pinned_source() {
    use crate::download::SourcePolicy;
    let agent = Agent {
        jar: "/data/a b.jar".into(),
        argument: Some("https://skins.example/".into()),
        properties: vec![],
    };
    assert_eq!(
        agent.option(None).unwrap(),
        "-javaagent:/data/a b.jar=https://skins.example/"
    );
    let temp = tempfile::NamedTempFile::new().unwrap();
    assert_eq!(
        agent.option(Some(temp.path())).unwrap(),
        format!(
            "-agentpath:{}=/data/a b.jar=https://skins.example/",
            temp.path().display()
        )
    );
    assert!(!AUTHLIB.allows(
        &Url::parse("https://github.com/user/plugin.jar").unwrap(),
        false
    ));
    assert!(AUTHLIB.allows(
        &Url::parse(&format!("https://github.com{}", AUTHLIB.path)).unwrap(),
        false
    ));
}

#[test]
#[ignore = "opt-in upstream JAR verification"]
fn pinned_jars_download_and_reverify() -> Result<()> {
    let temp = tempfile::tempdir()?;
    for release in [AUTHLIB, SKIN] {
        let jar = release.fetch(temp.path())?;
        assert_eq!(fs::metadata(&jar)?.len(), release.bytes);
        assert_eq!(release.fetch(temp.path())?, jar);
    }
    Ok(())
}
