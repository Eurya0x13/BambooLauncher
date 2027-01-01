use super::*;

/// Only the identifiers come from the peer. Resolve the actual artifacts through
/// the same local catalogs, mirror policy and installer as the instance wizard.
impl Job<(Version, InstalledVersion)> {
    pub fn start_lan_install(
        profile: lan::Profile,
        source: GameDownloadSource,
        java: settings::JavaChoice,
    ) -> Result<Self> {
        Self::spawn_with_source(
            DownloadOptions::default(),
            "lan-install",
            source,
            move |control| {
                let versions = bamboo_install::version_catalog(control)?;
                let version = versions
                    .into_iter()
                    .find(|item| item.id == profile.version)
                    .context(tr!("Mojang 官方版本目录中没有此游戏版本"))?;
                let loader = exact_loader(&profile, &java, |loader| {
                    loaders::fetch_builds(loader, &version.id, control)
                })?;
                control.checkpoint()?;
                let runtime = install(
                    &version,
                    loader.as_ref(),
                    &data_dir()?.join("minecraft"),
                    None,
                    #[cfg(not(target_os = "android"))]
                    &java,
                    control,
                )?;
                Ok((version, runtime))
            },
        )
    }
}

fn exact_loader(
    profile: &lan::Profile,
    java: &settings::JavaChoice,
    lookup: impl FnOnce(Loader) -> Result<Vec<LoaderBuild>>,
) -> Result<Option<LoaderSelection>> {
    let invalid = tr!("找不到与发送端一致的加载器版本。");
    if profile.loader == Loader::Vanilla {
        anyhow::ensure!(profile.build.is_none(), invalid);
        return Ok(None);
    }
    let build = profile.build.as_deref().context(invalid)?;
    anyhow::ensure!(
        Loader::installable().any(|loader| loader == profile.loader)
            && lookup(profile.loader)?
                .iter()
                .any(|item| item.version == build),
        invalid
    );
    Ok(Some(LoaderSelection {
        loader: profile.loader,
        build: build.to_owned(),
        java: match java {
            settings::JavaChoice::Major(major) => Some(*major),
            _ => None,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_the_exact_build_even_when_another_is_recommended() {
        let mut profile = lan::Profile {
            version: "1.20.1".into(),
            loader: Loader::Fabric,
            build: Some("0.15.2".into()),
        };
        let java = settings::JavaChoice::Major(17);
        let lookup = |loader| {
            assert_eq!(loader, Loader::Fabric);
            Ok(vec![LoaderBuild {
                version: "0.15.3".into(),
                recommended: true,
                stable: true,
            }])
        };
        assert!(exact_loader(&profile, &java, lookup).is_err());
        profile.build = Some("0.15.3".into());
        let selected = exact_loader(&profile, &java, lookup).unwrap().unwrap();
        assert_eq!(selected.build, "0.15.3");
        assert_eq!(selected.java, Some(17));
        profile.loader = Loader::Vanilla;
        assert!(exact_loader(&profile, &java, |_| unreachable!()).is_err());
        profile.build = None;
        assert!(
            exact_loader(&profile, &java, |_| unreachable!())
                .unwrap()
                .is_none()
        );
    }
}
