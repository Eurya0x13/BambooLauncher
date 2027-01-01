use super::*;
use super::{pairing::Invite, wire::Connection};
use bamboo_instance::manifest::safe_name;
use tempfile::TempDir;

/// The remote profile is authoritative only for a new, isolated instance.
pub struct NewReview {
    review: Review,
    directory: TempDir,
    // game_directory::lock creates sibling files under .game-use-locks.
    _scratch: TempDir,
}

fn new_instance_error(error: anyhow::Error) -> anyhow::Error {
    if error.is::<wire::Interrupted>() {
        anyhow::anyhow!(tr!("局域网传输已中断。请重新配对并接收。"))
    } else {
        error
    }
}

fn validate_profile(profile: &Profile) -> Result<()> {
    let valid = |value: &str| {
        value.len() <= 96
            && value.trim() == value
            && safe_name(value).is_ok()
            && files::valid_path_component(value)
    };
    ensure!(valid(&profile.version), tr!("传输清单无效"));
    ensure!(
        Loader::installable().any(|loader| loader == profile.loader),
        tr!("此独立加载器尚未支持 Android")
    );

    if profile.loader == Loader::Vanilla {
        ensure!(profile.build.is_none(), tr!("传输清单无效"));
    } else {
        let build = profile
            .build
            .as_deref()
            .context(tr!("实例缺少加载器版本"))?;
        ensure!(valid(build), tr!("传输清单无效"));
    }

    Ok(())
}

pub fn inspect_new(instances: &Path, code: &str, progress: &Progress) -> Result<NewReview> {
    progress.check()?;
    let invite = Invite::parse(code)?;
    let (list, id) = Connection::open(&invite)?
        .list()
        .map_err(new_instance_error)?;
    progress.check()?;
    validate_profile(&list.profile)?;
    ensure!(!list.entries.is_empty(), tr!("没有可传输的文件"));

    fs::create_dir_all(instances)?;
    directory(instances, false)?;
    let scratch = tempfile::Builder::new()
        .prefix(".lan-")
        .tempdir_in(instances)?;
    let directory = tempfile::tempdir_in(scratch.path())?;
    let root = directory.path().to_owned();
    let review = receive::inspect_list(root, invite, list, id, progress)?;

    Ok(NewReview {
        review,
        directory,
        _scratch: scratch,
    })
}

impl NewReview {
    pub fn profile(&self) -> &Profile {
        self.review.profile()
    }

    pub fn review(&self) -> &Review {
        &self.review
    }

    /// Publish the staged directory before acknowledging the transfer. The callback
    /// must write the local instance record and move the directory before returning Ok.
    pub fn receive_with<T>(
        self,
        progress: &Progress,
        publish: impl FnOnce(TempDir) -> Result<T>,
    ) -> Result<(T, Outcome)> {
        self.review
            .receive_with(progress, || {
                progress.check()?;
                publish(self.directory)
            })
            .map_err(new_instance_error)
    }
}
