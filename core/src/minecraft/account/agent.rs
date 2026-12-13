//! Optional user-selected account integrations. The server never supplies executable URLs.
use crate::download;
use anyhow::{Context as _, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};
use url::Url;

pub(crate) struct Agent {
    pub jar: PathBuf,
    pub argument: Option<String>,
    pub properties: Vec<String>,
}

impl Agent {
    pub fn option(&self, instrument: Option<&Path>) -> Result<String> {
        let jar = self.jar.to_str().context(tr!("账户组件路径无效。"))?;
        ensure!(!jar.contains('='), tr!("账户组件路径无效。"));
        let prefix = match instrument {
            Some(lib) => {
                ensure!(lib.is_file(), tr!("该 Java 运行时缺少 java.instrument。"));
                format!(
                    "-agentpath:{}=",
                    lib.to_str().context(tr!("账户组件路径无效。"))?
                )
            }
            None => "-javaagent:".to_owned(),
        };
        let mut option = format!("{prefix}{jar}");
        if let Some(arg) = &self.argument {
            option.push('=');
            option.push_str(arg);
        }
        Ok(option)
    }
}

struct Release {
    path: &'static str,
    bytes: u64,
    sha256: &'static str,
}

const AUTHLIB: Release = Release {
    path: "/yushijinhun/authlib-injector/releases/download/v1.2.8/authlib-injector-1.2.8.jar",
    bytes: 349681,
    sha256: "9c7f4343e6c82034958ffb48c14a2cb0c85928be7283103ce17da00c6d5a7b10",
};
const SKIN: Release = Release {
    path: "/NaivG/OfflineSkinInjector/releases/download/v0.1.2/offlineskininjector-0.1.2.jar",
    bytes: 175821,
    sha256: "ca9586df45a1ca8065e575f24fbf1eb057f1ec17f1996d170346d654ea0b76c0",
};

impl download::SourcePolicy for Release {
    fn allows(&self, url: &Url, redirected: bool) -> bool {
        url.scheme() == "https"
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && match url.host_str() {
                Some("github.com") => url.path() == self.path,
                Some(
                    "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com",
                ) => redirected,
                _ => false,
            }
    }
}

impl Release {
    fn fetch(&self, root: &Path) -> Result<PathBuf> {
        let dir = root.join("account-agents");
        fs::create_dir_all(&dir)?;
        ensure!(
            fs::symlink_metadata(&dir)?.is_dir(),
            tr!("账户组件路径无效。")
        );
        let path = dir.join(self.path.rsplit('/').next().unwrap());
        let url = format!("https://github.com{}", self.path);
        let control = download::Control::default();
        download::run(async {
            let _guard = download::lock(&path, &control, None).await?;
            ensure!(!path.is_symlink(), tr!("账户组件路径无效。"));
            let object = download::Object {
                size: Some(self.bytes),
                limit: self.bytes,
                digest: download::Expected::Sha256(self.sha256),
                split: false,
            };
            let server = download::Endpoint {
                url: &url,
                policy: download::Policy::Source(self),
                sample: Default::default(),
            };
            let file = object
                .fetch_verified(&server, None, &path, &control, &|_, _| {}, &|| {})
                .await?;
            file.sync(&path, &control, None).await
        })
        .map_err(|_| anyhow::anyhow!(tr!("账户组件下载或校验失败，请检查网络后重试。")))?;
        Ok(path)
    }
}

pub(super) fn authlib() -> Result<PathBuf> {
    AUTHLIB.fetch(&crate::minecraft::private_data_dir()?)
}
pub(super) fn offline() -> Result<PathBuf> {
    SKIN.fetch(&crate::minecraft::private_data_dir()?)
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/account_agent.rs"]
mod tests;
