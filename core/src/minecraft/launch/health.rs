//! Explicit, account-independent maintenance. Inspection cannot invoke the downloader.
use super::*;

pub struct Report {
    pub java: Result<String>,
    pub files: Result<usize>,
    pub assets: Result<usize>,
    pub graphics: Result<Graphics>,
}

pub struct Graphics {
    pub route: String,
    pub details: Vec<String>,
    pub warning: bool,
}

fn inspector<'a>(cache: &'a Path, control: &'a Control) -> ArtifactChecker<'a> {
    ArtifactChecker {
        cache,
        control,
        report: &|_| {},
        integrity: true,
        inspect_only: true,
        checked: 0,
        total: None,
        last_update: None,
        verified_outputs: HashMap::new(),
    }
}

fn check_files(
    req: &Request,
    profile: &Profile,
    base: &Layer,
    checker: &mut ArtifactChecker,
) -> Result<Classpath> {
    let platform = Platform::current()?;
    let os = os_version();
    let launch_id = safe_name(&req.launch_version)?;
    let layer = if launch_id == base.id && req.loader == Loader::Vanilla {
        None
    } else {
        let (layer, downloads) = checker.loader_layer(&base.id, launch_id, &platform, &os)?;
        checker.loader_downloads(downloads)?;
        Some(layer)
    };
    let cache = checker.cache;
    let cp = classpath(
        cache,
        profile,
        base,
        layer.as_ref().map(|layer| (layer, req.loader)),
        &platform,
        &os,
        cache,
        checker,
    )?;
    if let Some(log) = profile.logging.as_ref().and_then(|l| l.client.as_ref()) {
        let path = cache
            .join("assets/log_configs")
            .join(safe_name(&log.file.id)?);
        checker.check(&path, Some(&log.file.artifact))?;
    }
    Ok(cp)
}

#[cfg(not(target_os = "android"))]
fn desktop_graphics(req: &Request, runtime: &java::Runtime, control: &Control) -> Result<Graphics> {
    let host = HostOptions::read();
    let mut command = java::java_command(&runtime.executable);
    let mut warnings = Vec::new();
    #[cfg(target_os = "linux")]
    let (renderer, mut details) = vulkan::configure(
        &host,
        &mut command,
        &mut Vec::new(),
        req,
        &runtime.arch,
        control,
        &mut warnings,
    )?;
    #[cfg(not(target_os = "linux"))]
    let (renderer, mut details) = {
        use crate::minecraft::settings::{GraphicsApi, OpenGlRenderer};
        let _ = control;
        let opengl = match req.game.api {
            GraphicsApi::Auto | GraphicsApi::OpenGl => req.game.opengl,
            GraphicsApi::LegacyZink => OpenGlRenderer::Zink,
            GraphicsApi::Vulkan => OpenGlRenderer::System,
        };
        (
            host.apply_opengl(&mut command, opengl, &mut warnings),
            Vec::new(),
        )
    };
    let warning = !warnings.is_empty();
    details.append(&mut warnings);
    Ok(Graphics {
        route: renderer.to_owned(),
        details,
        warning,
    })
}

#[cfg(target_os = "android")]
fn android_java(req: &Request, required: u8) -> Result<String> {
    use crate::minecraft::settings::JavaChoice;
    let selected = match &req.game.java {
        JavaChoice::Auto => java::android_auto_java(required),
        JavaChoice::Major(major) if *major >= required => Some(*major),
        _ => None,
    }
    .context(tr_format!("未找到可用的 Java {}", required))?;
    java::android_runtime_health(selected)
}

pub enum Check<'a> {
    Java(&'a Result<String>),
    Files(&'a Result<usize>),
    Assets(&'a Result<usize>),
    Graphics(&'a Result<Graphics>),
}

pub fn inspect(req: &Request) -> Result<Report> {
    inspect_with_progress(req, |_| {})
}

/// Publish each completed check while retaining one consistent set of directory locks.
pub fn inspect_with_progress(
    req: &Request,
    mut completed: impl FnMut(Check<'_>),
) -> Result<Report> {
    let _instance = game_directory::lock(&req.instance)?;
    let _shared = (req.instance != req.content)
        .then(|| game_directory::lock(&req.content))
        .transpose()?;
    let _game = game_directory::lock_if_present(&req.content)?;
    let control = Control::default();
    let cache = req.root.join("minecraft");
    let id = safe_name(&req.version)?;
    let base = read_base(
        &cache,
        id,
        &version_file(&cache, id, "json"),
        &inspector(&cache, &control),
    )
    .with_context(|| tr_format!("无法验证 Minecraft {} 的启动资料", id));
    let (profile, layer) = match base {
        Ok(pair) => pair,
        Err(error) => {
            let skipped = tr!("请先修复游戏启动资料");
            let report = Report {
                java: Err(anyhow::anyhow!(skipped)),
                files: Err(error),
                assets: Err(anyhow::anyhow!(skipped)),
                graphics: Err(anyhow::anyhow!(skipped)),
            };
            completed(Check::Java(&report.java));
            completed(Check::Files(&report.files));
            completed(Check::Assets(&report.assets));
            completed(Check::Graphics(&report.graphics));
            return Ok(report);
        }
    };
    let required = java_requirement(&profile).unwrap_or(8);
    #[cfg(not(target_os = "android"))]
    let runtime = java::select_runtime(
        &req.root.join("runtimes"),
        &req.game.java,
        required,
        &control,
        false,
    )
    .and_then(|r| {
        if required == 8 && matches!(req.loader, Loader::LiteLoader | Loader::OptiFine) {
            ensure!(r.major == 8, tr!("此独立加载器需要使用 Java 8"));
        }
        Ok(r)
    });
    #[cfg(not(target_os = "android"))]
    let (java, runtime) = match runtime {
        Ok(r) => (Ok(format!("Java {} - {}", r.version, r.arch)), Some(r)),
        Err(error) => (Err(error), None),
    };
    #[cfg(target_os = "android")]
    let java = android_java(req, required);
    completed(Check::Java(&java));
    let mut checker = inspector(&cache, &control);
    let classpath = check_files(req, &profile, &layer, &mut checker);
    #[cfg(target_os = "android")]
    let supported = classpath.as_ref().ok().map(|cp| {
        cp.lwjgl == lwjgl::Lwjgl::V343
            && req.loader == Loader::Vanilla
            && layer.main_class.as_deref() == Some("net.minecraft.client.main.Main")
    });
    let files = classpath.map(|_| checker.checked + 1);
    completed(Check::Files(&files));
    let mut checker = inspector(&cache, &control);
    let assets = game_assets(&cache, &req.content.join("game"), &profile, &mut checker)
        .map(|_| checker.checked);
    completed(Check::Assets(&assets));
    #[cfg(not(target_os = "android"))]
    let graphics = runtime
        .as_ref()
        .context(tr!("请先配置可用的 Java"))
        .and_then(|r| desktop_graphics(req, r, &control));
    #[cfg(target_os = "android")]
    let graphics = supported
        .context(tr!("请先修复游戏启动资料"))
        .map(|supported| {
            let (route, mut details) =
                android_vulkan::configure(id, &req.game, &mut Vec::new(), supported);
            let native = crate::minecraft::diagnostics::android_pack::installed(
                &req.content.join("game/mods"),
            );
            let warning = !native.is_empty()
                || route == android_vulkan::Route::OpenGl
                    && graphics::prefers_vulkan(req.game.api, graphics::native_requirements(id));
            details.extend(native);
            Graphics {
                route: route.wire().into(),
                details,
                warning,
            }
        });
    completed(Check::Graphics(&graphics));
    Ok(Report {
        java,
        files,
        assets,
        graphics,
    })
}

/// Always verify after repair independently of the user's fast startup preference.
pub fn repair(req: &mut Request) -> Result<Report> {
    repair_with_progress(req, |_| {})
}

pub fn repair_with_progress(req: &mut Request, completed: impl FnMut(Check<'_>)) -> Result<Report> {
    req.check_integrity = true;
    let job = LaunchControl(Arc::new(StartupControl {
        control: Control::with_source(req.download_source),
        ..Default::default()
    }));
    run(req, &job, &|_| {}, Purpose::Repair)?;
    inspect_with_progress(req, completed)
}
