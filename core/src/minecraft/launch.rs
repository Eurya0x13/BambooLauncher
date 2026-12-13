#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
pub mod android_advice;
#[cfg(any(target_os = "android", all(test, target_os = "linux")))]
pub mod android_vulkan;
#[cfg(target_os = "android")]
pub(crate) use android::game_result as android_game_result;
#[cfg(not(target_os = "android"))]
mod automation;
#[cfg(not(target_os = "android"))]
use super::settings::LaunchCommands;
mod game_agent;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod graphics;
pub mod health;
#[cfg(not(target_os = "android"))]
mod host;
#[cfg(any(target_os = "android", test))]
mod jna;
#[cfg(any(target_os = "android", test))]
mod jvm;
#[cfg(any(target_os = "android", test))]
mod lwjgl;
mod options;
#[cfg(not(target_os = "android"))]
pub mod process;
pub mod safe;
#[cfg(any(target_os = "linux", windows))]
mod scheduler;
#[cfg(target_os = "linux")]
pub mod vulkan;

#[cfg(target_os = "android")]
pub use options::seed_android_options;

use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{BufReader, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};

#[cfg(not(target_os = "android"))]
use std::io::{BufRead, Seek, SeekFrom};
#[cfg(not(target_os = "android"))]
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;

use crate::i18n::Locale;

#[cfg(not(target_os = "android"))]
use super::settings::WindowMode;
use super::{
    Control, Loader, Progress, Stage, asset_files, download, files, game_directory, java,
    java_requirement, loaders,
    manifest::{Artifact, AssetIndex, Library, Platform, Profile, Rule, library_path, safe_name},
    multiplayer::ServerAddress,
    settings::{GAME_USE_LOCK, GameDownloadSource, GameOptions, MemoryInfo, jvm_arguments},
};
#[cfg(not(target_os = "android"))]
pub use host::HostOptions;

#[derive(Clone, Copy, Default)]
pub enum Login {
    // Serialized launch and repair requests have no access to saved accounts.
    #[default]
    Unmanaged,
    Offline,
    Microsoft,
    External,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub root: PathBuf,
    pub instance: PathBuf,
    pub content: PathBuf,
    pub version: String,
    pub launch_version: String,
    pub loader: Loader,
    pub loader_build: Option<String>,
    pub game: GameOptions,
    #[cfg(not(target_os = "android"))]
    pub window_mode: WindowMode,
    pub check_integrity: bool,
    pub download_source: GameDownloadSource,
    pub language: Option<Locale>,
    pub player: String,
    pub uuid: uuid::Uuid,
    #[serde(skip)]
    pub login: Login,
    #[serde(default)]
    pub server: Option<ServerAddress>,
}

pub enum Event {
    PhaseStarted(Phase),
    PhaseFinished(Phase, String),
    PhaseSkipped(Phase, String),
    GraphicsDiagnostics(Vec<String>),
    GraphicsRuntime(Vec<String>),
    FilesChecked {
        count: usize,
        total: Option<usize>,
        file: Option<String>,
    },
    RepairStarted {
        file: String,
        total: Option<u64>,
    },
    RepairBytes(u64),
    RepairVerifying,
    RepairFinished,
    LoaderRepairStarted(String),
    LoaderRepairFinished,
    BeforeCommand,
    AfterCommand,
    ProcessSpawned,
    Started,
    Warning(String),
    Cancelled,
    Finished(Result<()>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Java,
    Files,
    Assets,
    Graphics,
    Language,
    Start,
}

#[derive(Clone, Default)]
pub struct LaunchControl(Arc<StartupControl>);

#[derive(Default)]
struct StartupControl {
    control: Control,
    starting: Mutex<bool>,
    #[cfg(not(target_os = "android"))]
    process: process::Controller,
    #[cfg(not(target_os = "android"))]
    commands: LaunchCommands,
}

impl LaunchControl {
    #[cfg(not(target_os = "android"))]
    pub fn has_exit_command(&self) -> bool {
        !self.0.commands.after.trim().is_empty()
    }

    pub fn loader_processor(&self) -> Option<String> {
        let progress = self.0.control.snapshot();
        (progress.stage == Stage::Processors)
            .then_some(progress.file)
            .flatten()
    }

    pub fn java_progress(&self) -> Option<Progress> {
        let progress = self.0.control.snapshot();
        matches!(
            progress.stage,
            Stage::JavaCheck | Stage::JavaFiles | Stage::JavaSetup
        )
        .then_some(progress)
    }

    pub fn cancel(&self) -> bool {
        let starting = self.0.starting.lock().unwrap();
        if *starting {
            return false;
        }
        self.0.control.cancel();
        true
    }

    fn begin_launch(&self) -> Result<()> {
        let mut starting = self.0.starting.lock().unwrap();
        self.0.control.check_cancelled()?;
        *starting = true;
        Ok(())
    }
}

pub fn start(request: Request) -> Result<(LaunchControl, Receiver<Event>)> {
    start_session(request, None)
}

pub fn start_session(
    request: Request,
    isolated: Option<Arc<safe::Session>>,
) -> Result<(LaunchControl, Receiver<Event>)> {
    start_with_commands(
        request,
        isolated,
        #[cfg(not(target_os = "android"))]
        LaunchCommands::default(),
    )
}

pub fn start_with_commands(
    request: Request,
    isolated: Option<Arc<safe::Session>>,
    #[cfg(not(target_os = "android"))] commands: LaunchCommands,
) -> Result<(LaunchControl, Receiver<Event>)> {
    #[cfg(not(target_os = "android"))]
    let commands = if isolated.is_some() {
        LaunchCommands::default()
    } else {
        commands.validate()?;
        commands
    };
    let (send, receive) = mpsc::channel();
    let control = LaunchControl(Arc::new(StartupControl {
        #[cfg(not(target_os = "android"))]
        commands,
        control: Control::with_source(request.download_source),
        ..StartupControl::default()
    }));
    let job = control.clone();
    std::thread::Builder::new()
        .name("minecraft-game".into())
        .spawn(move || {
            let report = |event| {
                let _ = send.send(event);
            };
            let purpose = isolated
                .as_deref()
                .map_or(Purpose::Launch, Purpose::Isolated);
            let result = run(&request, &job, &report, purpose);
            drop(isolated);
            report(if job.0.control.check_cancelled().is_err() {
                Event::Cancelled
            } else {
                Event::Finished(result)
            });
        })
        .context("建立后台启动任务")?;
    Ok((control, receive))
}

fn account_arguments(
    variables: &mut HashMap<&str, String>,
    player: &str,
    uuid: uuid::Uuid,
    session: Option<super::account::microsoft::Session>,
) {
    let uuid = uuid.simple().to_string();
    let (name, token, xuid, client, kind) = match session {
        Some(session) => (
            session.name,
            session.token,
            session.xuid.unwrap_or_default(),
            session.client_id.to_string(),
            "msa",
        ),
        None => (player.into(), "0".into(), "0".into(), "0".into(), "legacy"),
    };
    variables.insert("auth_player_name", name);
    variables.insert("auth_session", format!("token:{token}:{uuid}"));
    variables.insert("auth_uuid", uuid);
    variables.insert("auth_access_token", token);
    variables.insert("auth_xuid", xuid);
    variables.insert("clientid", client);
    variables.insert("user_type", kind.into());
    variables.insert("user_properties", "{}".into());
}

fn external_arguments(
    variables: &mut HashMap<&str, String>,
    account: &super::account::external::Account,
) {
    let profile = &account.profile;
    account_arguments(variables, &profile.name, profile.id, None);
    variables.insert("user_type", "mojang".into());
    variables.insert("auth_access_token", account.token.clone());
    variables.insert(
        "auth_session",
        format!("token:{}:{}", account.token, profile.id.simple()),
    );
}

pub fn log_path(instance: &Path) -> PathBuf {
    instance.join("logs").join("latest-launch.log")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Layer {
    id: String,
    inherits_from: Option<String>,
    jar: Option<String>,
    main_class: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    minecraft_arguments: Option<String>,
    #[serde(default)]
    arguments: Arguments,
    #[serde(default)]
    libraries: Vec<Library>,
}

#[derive(Default, Deserialize)]
struct Arguments {
    #[serde(default)]
    jvm: Vec<Argument>,
    #[serde(default)]
    game: Vec<Argument>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Argument {
    Plain(String),
    Conditional {
        rules: Vec<Rule>,
        value: ArgumentValue,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ArgumentValue {
    Single(String),
    Multiple(Vec<String>),
}

#[derive(Clone, Copy)]
enum Purpose<'a> {
    Isolated(&'a safe::Session),
    Launch,
    Repair,
}

fn run(
    request: &Request,
    job: &LaunchControl,
    report: &impl Fn(Event),
    purpose: Purpose<'_>,
) -> Result<()> {
    let control = &job.0.control;
    control.check_cancelled()?;
    let instance_lock = game_directory::lock(&request.instance)?;
    let content_lock = (request.instance != request.content)
        .then(|| game_directory::lock(&request.content))
        .transpose()?;
    ensure!(request.instance.is_dir(), tr!("实例还未安装完成"));
    #[cfg(target_os = "windows")]
    game_directory::check_game_processes(&request.content)?;
    fs::create_dir_all(&request.content).context("打开实例的游戏目录")?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(request.content.join(GAME_USE_LOCK))?;
    lock.try_lock()
        .context("游戏目录正在使用，请关闭对应游戏或等待整合包安装完成")?;

    let game = if let Purpose::Isolated(session) = purpose {
        ensure!(
            session.root().parent() == Some(&request.instance),
            tr!("安全启动目录与实例不匹配")
        );
        session.prepare(&request.content, control)?;
        session.root().join("game")
    } else {
        let game = request.content.join("game");
        fs::create_dir_all(&game).context("打开实例的游戏目录")?;
        game
    };
    let log_path = log_path(&request.instance);
    let mut log = if !matches!(purpose, Purpose::Repair) {
        fs::create_dir_all(log_path.parent().unwrap())?;
        File::create(&log_path).context("创建启动日志")?
    } else {
        tempfile::tempfile_in(&request.instance)?
    };
    writeln!(
        log,
        "BambooLauncher {} - Minecraft {}",
        env!("CARGO_PKG_VERSION"),
        request.launch_version
    )?;

    let cache = request.root.join("minecraft");
    let mut checker = ArtifactChecker {
        cache: &cache,
        control,
        report,
        integrity: request.check_integrity,
        inspect_only: false,
        checked: 0,
        total: None,
        last_update: None,
        verified_outputs: HashMap::new(),
    };
    let result = (|| {
        let game_id = safe_name(&request.version)?;
        let launch_id = safe_name(&request.launch_version)?;
        let base_json = version_file(&cache, game_id, "json");
        let read_base = || read_base(&cache, game_id, &base_json, &checker);
        let (official, base) = match read_base() {
            Ok(base) => base,
            Err(error) => {
                report(Event::PhaseStarted(Phase::Files));
                control.check_cancelled()?;
                let entry = super::version_catalog(control)
                    .with_context(|| format!("无法恢复 Minecraft {game_id} 的启动资料：{error:#}"))?
                    .into_iter()
                    .find(|entry| entry.id == game_id)
                    .context("官方目录未找到当前 Minecraft 版本")?;
                checker.repair(&files::FileSpec::new(
                    base_json.strip_prefix(&cache)?.to_owned(),
                    format!("{game_id}.json"),
                    entry.url,
                    entry.sha1.clone(),
                    None,
                ))?;
                loaders::ProfileIntegrity::remember_vanilla(&cache, game_id, &entry.sha1, control)?;
                read_base()?
            }
        };
        report(Event::PhaseStarted(Phase::Java));
        let required = java_requirement(&official).unwrap_or(8);
        #[cfg(target_os = "android")]
        let runtime = java::bundled_runtime(&request.game.java, required, control)?;
        #[cfg(target_os = "android")]
        report(Event::PhaseFinished(
            Phase::Java,
            runtime.display().to_string(),
        ));
        #[cfg(not(target_os = "android"))]
        let runtimes = request.root.join("runtimes");
        #[cfg(not(target_os = "android"))]
        let runtime = java::resolve_runtime(&runtimes, &request.game.java, required, control)
            .context(tr!("选择游戏 Java"))?;
        #[cfg(not(target_os = "android"))]
        if required == 8 && matches!(request.loader, Loader::LiteLoader | Loader::OptiFine) {
            ensure!(runtime.major == 8, tr!("此独立加载器需要使用 Java 8"));
        }
        #[cfg(not(target_os = "android"))]
        let runtime_lock = java::hold_runtime(&runtimes, &runtime.executable)?;
        #[cfg(not(target_os = "android"))]
        report(Event::PhaseFinished(
            Phase::Java,
            format!("Java {} - {}", runtime.version, runtime.arch),
        ));
        report(Event::PhaseStarted(Phase::Files));
        let platform = Platform::current()?;
        let os = os_version();
        let layer = if launch_id == game_id && request.loader == Loader::Vanilla {
            None
        } else {
            let checked_before = checker.checked;
            match checker.loader_layer(game_id, launch_id, &platform, &os) {
                Ok(layer) => Some(layer),
                Err(error) => {
                    control.checkpoint()?;
                    let Some(build) = request
                        .loader_build
                        .as_deref()
                        .filter(|build| !build.is_empty())
                    else {
                        return Err(error).context(tr!("实例缺少已安装的加载器版本，无法自动修复"));
                    };
                    checker.checked = checked_before;
                    checker.verified_outputs.clear();
                    report(Event::LoaderRepairStarted(format!(
                        "{} {build}",
                        request.loader.label()
                    )));
                    let mut plan = loaders::prepare(
                        &cache,
                        game_id,
                        &super::LoaderSelection {
                            loader: request.loader,
                            build: build.to_owned(),
                            java: Some(required),
                        },
                        &platform,
                        control,
                    )
                    .with_context(|| format!("无法恢复加载器：{error:#}"))?;
                    ensure!(
                        launch_id == game_id || plan.id == launch_id,
                        "修复选到的加载器版本与实例不匹配：{}，预期 {launch_id}",
                        plan.id
                    );
                    for file in &plan.files {
                        if file.cached(&cache.join(&file.path), control)?.is_none() {
                            checker.repair(file)?;
                        }
                    }
                    let mut generated = Default::default();
                    if let Some(script) = &plan.script {
                        let client = version_file(&cache, game_id, "jar");
                        checker.check(&client, Some(&official.downloads.client))?;
                        let mappings =
                            plan.mappings(game_id, official.downloads.client_mappings.as_ref())?;
                        let mapping_path = mappings.as_ref().map(|file| cache.join(&file.path));
                        if let Some(file) = mappings
                            && file.cached(&cache.join(&file.path), control)?.is_none()
                        {
                            checker.repair(&file)?;
                        }
                        generated = script
                            .run(
                                &cache,
                                game_id,
                                &client,
                                mapping_path.as_deref(),
                                #[cfg(target_os = "android")]
                                Some(required),
                                #[cfg(not(target_os = "android"))]
                                &runtime,
                                control,
                            )
                            .with_context(|| format!("重新生成 {} 的安装产物", plan.id))?;
                    }
                    plan.write_profile(&cache, generated, control)?;
                    let layer = checker.loader_layer(game_id, &plan.id, &platform, &os)?;
                    report(Event::LoaderRepairFinished);
                    Some(layer)
                }
            }
        };
        let layer = layer
            .map(|(layer, downloads)| {
                checker.loader_downloads(downloads)?;
                Ok::<_, anyhow::Error>(layer)
            })
            .transpose()?;
        let launch_id = layer.as_ref().map_or(game_id, |layer| layer.id.as_str());
        #[cfg(target_os = "android")]
        let temporary_root = super::private_data_dir()?;
        #[cfg(not(target_os = "android"))]
        let temporary_root = &request.instance;
        let natives = tempfile::Builder::new()
            .prefix("natives-")
            .tempdir_in(temporary_root)?;
        let native_root = natives.path();
        let Classpath {
            value: classpath,
            #[cfg(target_os = "android")]
            jna_dispatch,
            #[cfg(target_os = "android")]
            lwjgl,
        } = classpath(
            &cache,
            &official,
            &base,
            layer.as_ref().map(|layer| (layer, request.loader)),
            &platform,
            &os,
            native_root,
            &mut checker,
        )?;
        let logging = official
            .logging
            .as_ref()
            .and_then(|logging| logging.client.as_ref());
        let log_config = logging
            .map(|logging| -> Result<_> {
                let path = cache
                    .join("assets/log_configs")
                    .join(safe_name(&logging.file.id)?);
                checker.check(&path, Some(&logging.file.artifact))?;
                Ok((logging, path))
            })
            .transpose()?;
        checker.finish_files(Phase::Files);
        report(Event::PhaseStarted(Phase::Assets));
        let assets = game_assets(&cache, &game, &official, &mut checker)?;
        checker.finish_files(Phase::Assets);
        // Maintenance must never request a session, write options, or start a game.
        if matches!(purpose, Purpose::Repair) {
            return Ok(());
        }
        let mut variables = HashMap::new();
        control.check_cancelled()?;
        use super::account::{external, skin, store};
        let account_agent = match request.login {
            Login::External => {
                let user = external::session(request.uuid)?;
                let agent = external::agent(&user)?;
                external_arguments(&mut variables, &user);
                Some(agent)
            }
            login => {
                let session = matches!(login, Login::Microsoft)
                    .then(|| store::minecraft_session(request.uuid))
                    .transpose()?;
                account_arguments(&mut variables, &request.player, request.uuid, session);
                if matches!(login, Login::Offline) {
                    skin::offline_agent(request.uuid, native_root)?
                } else {
                    None
                }
            }
        };
        control.check_cancelled()?;
        variables.insert("version_name", launch_id.to_owned());
        variables.insert(
            "version_type",
            layer
                .as_ref()
                .and_then(|layer| layer.kind.as_deref())
                .or(base.kind.as_deref())
                .unwrap_or("release")
                .into(),
        );
        variables.insert("game_directory", path_text(&game)?);
        variables.insert("assets_root", path_text(&cache.join("assets"))?);
        variables.insert("assets_index_name", assets.id);
        variables.insert("game_assets", path_text(&assets.directory)?);
        variables.insert("classpath", classpath);
        variables.insert(
            "classpath_separator",
            if cfg!(windows) { ";" } else { ":" }.into(),
        );
        variables.insert("natives_directory", path_text(native_root)?);
        variables.insert("library_directory", path_text(&cache.join("libraries"))?);
        variables.insert("launcher_name", "BambooLauncher".into());
        variables.insert("launcher_version", env!("CARGO_PKG_VERSION").into());

        let features: &[&str] = if let Some(server) = &request.server {
            variables.insert("quickPlayMultiplayer", server.to_string());
            variables.insert("quickPlayPath", "quickPlay/log.json".into());
            &["has_quick_plays_support", "is_quick_play_multiplayer"]
        } else {
            &[]
        };

        let legacy = layer
            .as_ref()
            .and_then(|layer| layer.minecraft_arguments.as_deref())
            .or(base.minecraft_arguments.as_deref());
        let mut args = match legacy {
            Some(args) => jvm_arguments(args)
                .context("解析版本清单中的旧版游戏参数")?
                .iter()
                .map(|arg| expand(arg, &variables))
                .collect::<Result<_>>()?,
            None => Vec::new(),
        };
        let mut jvm = Vec::new();
        for current in std::iter::once(&base).chain(layer.iter()) {
            push_arguments(
                &mut jvm,
                &current.arguments.jvm,
                &variables,
                &platform,
                &os,
                &[],
            )?;
            push_arguments(
                &mut args,
                &current.arguments.game,
                &variables,
                &platform,
                &os,
                features,
            )?;
        }
        if matches!(purpose, Purpose::Isolated(_)) {
            safe::check_directory(&mut args, &game)?;
            report(Event::Warning(
                tr!("本次安全启动使用独立目录，不载入原存档。").into(),
            ));
        }
        if let Some(server) = &request.server
            && !args.iter().any(|arg| arg == "--quickPlayMultiplayer")
        {
            args.extend([
                "--server".into(),
                server.host().to_owned(),
                "--port".into(),
                server.port().to_string(),
            ]);
        }
        if !jvm.iter().any(|arg| {
            matches!(arg.as_str(), "-cp" | "-classpath" | "--class-path")
                || arg.starts_with("--class-path=")
        }) {
            jvm.extend(["-cp".into(), variables["classpath"].clone()]);
        }
        if !jvm
            .iter()
            .any(|arg| arg.starts_with("-Djava.library.path="))
        {
            jvm.push(format!(
                "-Djava.library.path={}",
                variables["natives_directory"]
            ));
        }
        if cfg!(target_os = "macos") && !jvm.iter().any(|arg| arg == "-XstartOnFirstThread") {
            jvm.push("-XstartOnFirstThread".into());
        }
        if let Some((logging, path)) = log_config
            && !logging.argument.is_empty()
        {
            jvm.push(logging.argument.replace("${path}", &path_text(&path)?));
        }
        let extra = jvm_arguments(&request.game.jvm_args)?;
        let allocated = MemoryInfo::allocation(
            MemoryInfo::read(),
            request.game.memory,
            request.loader != Loader::Vanilla,
        );
        if !extra.iter().any(|arg| arg.starts_with("-Xmx")) {
            jvm.push(format!("-Xmx{allocated}m"));
        }
        jvm.extend(extra);
        let main = layer
            .as_ref()
            .and_then(|layer| layer.main_class.as_deref())
            .or(base.main_class.as_deref())
            .context("游戏启动配置缺少 mainClass")?;
        ensure!(
            !main.starts_with('-') && !main.trim().is_empty(),
            "游戏主类无效"
        );
        #[cfg(target_os = "android")]
        let legacy_renderer = matches!(lwjgl, lwjgl::Lwjgl::Legacy);
        #[cfg(not(target_os = "android"))]
        let legacy_renderer = official
            .libraries
            .iter()
            .any(|library| library.name.starts_with("org.lwjgl.lwjgl:lwjgl:2."));
        let renderer_loader =
            game_agent::loader(request.loader, layer.is_some(), main, legacy_renderer);
        #[cfg(target_os = "android")]
        let input_only_entry =
            game_agent::android_input_only_entry(request.loader, layer.is_some(), main);
        #[cfg(target_os = "android")]
        let modern_agent = !legacy_renderer;
        #[cfg(not(target_os = "android"))]
        let modern_agent = !legacy_renderer && runtime.major >= 16 && game_agent::available(false);
        #[cfg(not(target_os = "android"))]
        let bundled_renderer =
            game_agent::has_bundled_renderer_mappings(&official.downloads.client.sha1);
        // The Java 8 agent handles the pre-ticker renderer used by 1.13–1.16.5.
        // Its matcher uses the client mappings and class layout.
        #[cfg(not(target_os = "android"))]
        let mapped_legacy = !legacy_renderer
            && runtime.major < 16
            && renderer_loader == Some("vanilla")
            && (bundled_renderer || official.downloads.client_mappings.is_some());
        #[cfg(not(target_os = "android"))]
        let legacy_agent = (legacy_renderer || mapped_legacy) && game_agent::available(true);
        #[cfg(target_os = "android")]
        let include_agent = renderer_loader.is_some() || input_only_entry;
        #[cfg(not(target_os = "android"))]
        let include_agent = renderer_loader.is_some() && (modern_agent || legacy_agent);
        #[cfg(target_os = "android")]
        let uses_mappings = modern_agent && !input_only_entry;
        #[cfg(not(target_os = "android"))]
        let uses_mappings = modern_agent || mapped_legacy;
        let client = include_agent.then(|| version_file(&cache, game_id, "jar"));
        let mut client_mappings = None;
        if client.is_some()
            && uses_mappings
            && let Some(artifact) = &official.downloads.client_mappings
        {
            let spec = loaders::client_mappings(game_id, artifact);
            let path = cache.join(&spec.path);
            let prepare = || -> Result<()> {
                if spec.cached(&path, control)?.is_none() {
                    checker.repair(&spec)?;
                }
                Ok(())
            };
            match prepare() {
                Ok(()) => client_mappings = Some(path),
                Err(error) => {
                    control.check_cancelled()?;
                    writeln!(
                        log,
                        "Bamboo Minecraft: client mapping unavailable ({error:#})"
                    )?;
                }
            }
        }
        report(Event::PhaseStarted(Phase::Graphics));
        #[cfg(target_os = "android")]
        let run = {
            writeln!(log, "Android Java - {}", runtime.display())?;
            writeln!(log, "Android LWJGL - {}", lwjgl.version())?;
            control.check_cancelled()?;
            let (vulkan, details) = android_vulkan::configure(
                game_id,
                &request.game,
                &mut args,
                lwjgl == lwjgl::Lwjgl::V343 && renderer_loader == Some("vanilla"),
            );
            if !details.is_empty() {
                for detail in &details {
                    writeln!(log, "Vulkan - {detail}")?;
                }
                report(Event::GraphicsDiagnostics(details));
            }
            report(Event::PhaseFinished(
                Phase::Graphics,
                format!("Android - LWJGL {}", lwjgl.version()),
            ));
            let game = &game;
            let log_path = &log_path;
            let cache = cache.as_path();
            move |_: &mut File| {
                drop(lock);
                android::Game {
                    options: &request.game,
                    runtime: &runtime,
                    cache,
                    directory: game,
                    lock: &request.content.join(GAME_USE_LOCK),
                    log: log_path,
                    classpath: &variables["classpath"],
                    jna_dispatch,
                    vulkan,
                    lwjgl,
                    natives: native_root,
                    main,
                    client: client
                        .as_deref()
                        .map(|client| (client, official.downloads.client.sha1.as_str())),
                    client_mappings: client_mappings.as_deref(),
                    input_only_entry,
                    loader: request.loader,
                    account_agent: account_agent.as_ref(),
                    java: &jvm,
                    args: &args,
                }
                .run(report)
            }
        };
        #[cfg(not(target_os = "android"))]
        let (run, mut warnings) = {
            if let Some(agent) = account_agent {
                jvm.push(agent.option(None)?);
                jvm.extend(agent.properties);
            }
            if let Some((client, loader)) = client.as_deref().zip(renderer_loader)
                && (!mapped_legacy || bundled_renderer || client_mappings.is_some())
            {
                match game_agent::jvm_arguments(
                    native_root,
                    client,
                    client_mappings.as_deref(),
                    loader,
                    legacy_agent,
                    &official.downloads.client.sha1,
                ) {
                    Ok(agent) => jvm.extend(agent),
                    Err(error) => writeln!(log, "Bamboo Minecraft: agent unavailable ({error:#})")?,
                }
            }
            let host = HostOptions::read();
            let mut warnings = Vec::new();
            let mut command = java::java_command(&runtime.executable);
            #[cfg(target_os = "linux")]
            let (renderer, diagnostics) = vulkan::configure(
                &host,
                &mut command,
                &mut args,
                request,
                &runtime.arch,
                control,
                &mut warnings,
            )?;
            #[cfg(target_os = "linux")]
            {
                for detail in &diagnostics {
                    writeln!(log, "Vulkan - {detail}")?;
                }
                let mut details = diagnostics;
                details.extend(warnings.iter().cloned());
                report(Event::GraphicsDiagnostics(details));
            }
            #[cfg(not(target_os = "linux"))]
            let renderer = {
                use super::settings::{GraphicsApi, OpenGlRenderer};
                let opengl = match request.game.api {
                    GraphicsApi::Auto | GraphicsApi::OpenGl => request.game.opengl,
                    GraphicsApi::LegacyZink => OpenGlRenderer::Zink,
                    GraphicsApi::Vulkan => OpenGlRenderer::System,
                };
                host.apply_opengl(&mut command, opengl, &mut warnings)
            };
            #[cfg(any(target_os = "linux", windows))]
            let policy =
                scheduler::prepare(request.game.java_scheduling, &runtime, &mut jvm, &mut log);
            command
                .current_dir(&game)
                .args(&jvm)
                .arg(main)
                .args(args)
                .stdin(Stdio::null())
                .stdout(log.try_clone()?)
                .stderr(log.try_clone()?);
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            for lock in std::iter::once(&instance_lock).chain(content_lock.as_ref()) {
                game_directory::inherit(&mut command, lock);
            }
            report(Event::PhaseFinished(Phase::Graphics, renderer.to_owned()));
            host::configure_priority(&mut command, request.game.priority);
            let mode = if request.window_mode == WindowMode::Borderless && !host.borderless {
                warnings.push(tr!("当前窗口系统无法设为全屏窗口，已跟随游戏。").into());
                WindowMode::FollowGame
            } else {
                request.window_mode
            };
            let heap = jvm
                .iter()
                .rev()
                .find(|arg| arg.starts_with("-Xmx"))
                .map(String::as_str)
                .unwrap_or("JVM 默认");
            writeln!(
                log,
                "Java {} - {}",
                runtime.version,
                runtime.executable.display()
            )?;
            writeln!(
                log,
                "游戏目录 {} - {heap} - 完整性检查 {}",
                game.display(),
                request.check_integrity
            )?;
            writeln!(
                log,
                "窗口 {:?} - 进程优先级 {:?} - 渲染器 {renderer}",
                mode, request.game.priority
            )?;
            let game = &game;
            let run = move |log: &mut File| {
                let _runtime_lock = runtime_lock;
                let _directory_locks = (instance_lock, content_lock);
                let _natives = natives;
                spawn_and_wait(
                    job,
                    command,
                    game,
                    mode,
                    request,
                    log,
                    #[cfg(any(target_os = "linux", windows))]
                    policy,
                    report,
                )
            };
            (run, warnings)
        };
        #[cfg(target_os = "android")]
        let mut warnings = Vec::new();
        #[cfg(target_os = "android")]
        if matches!(lwjgl, lwjgl::Lwjgl::Legacy)
            && game_id != "1.7.10"
            && let Err(error) = options::GameOptionsFile::open(&game)
                .and_then(|options| options.set_default("useVbo", "true"))
        {
            writeln!(log, "Android legacy VBO default - {error:#}")?;
        }
        control.checkpoint()?;
        if let Some(locale) = request.language {
            report(Event::PhaseStarted(Phase::Language));
            match installed_language(
                locale,
                &assets.index,
                &cache.join("assets"),
                &version_file(&cache, game_id, "jar"),
            ) {
                Some(code) => match options::GameOptionsFile::open(&game)
                    .and_then(|options| options.set("lang", Some(code)))
                {
                    Ok(()) => {
                        let detail = tr_format!("Minecraft 语言已同步 - {code}", code = code);
                        writeln!(log, "{detail}")?;
                        report(Event::PhaseFinished(Phase::Language, detail));
                    }
                    Err(error) => {
                        let detail =
                            tr_format!("无法同步 Minecraft 语言 - {error:#}", error = error);
                        report(Event::PhaseSkipped(Phase::Language, detail.clone()));
                        warnings.push(detail);
                    }
                },
                None => {
                    let detail = tr_format!(
                        "此版本没有内置的 {language}，保留游戏当前语言。",
                        language = locale.display_name()
                    );
                    report(Event::PhaseSkipped(Phase::Language, detail.clone()));
                    warnings.push(detail);
                }
            }
        } else {
            report(Event::PhaseSkipped(
                Phase::Language,
                tr!("游戏语言跟随已关闭").to_owned(),
            ));
        }
        for warning in warnings {
            let _ = writeln!(log, "{warning}");
            report(Event::Warning(warning));
        }
        report(Event::PhaseStarted(Phase::Start));
        #[cfg(not(target_os = "android"))]
        if !job.0.commands.before.trim().is_empty() {
            report(Event::BeforeCommand);
            let _ = writeln!(log, "{}", tr!("正在执行启动前命令"));
            automation::execute(&job.0.commands.before, request, &game, control)
                .context(tr!("启动前命令失败"))?;
        }
        job.begin_launch()?;
        #[cfg(target_os = "android")]
        let _directory_locks = (&instance_lock, &content_lock);
        run(&mut log)
    })();
    if matches!(purpose, Purpose::Repair) {
        return result;
    }
    if let Err(error) = &result {
        if let Ok(mut log) = OpenOptions::new().append(true).open(&log_path) {
            let _ = writeln!(log, "启动退出 - {error:#}");
        }
    }
    result.with_context(|| format!("启动日志 {}", log_path.display()))
}

#[cfg(not(target_os = "android"))]
fn spawn_and_wait(
    job: &LaunchControl,
    mut command: Command,
    game: &Path,
    mode: WindowMode,
    request: &Request,
    log: &mut File,
    #[cfg(any(target_os = "linux", windows))] policy: Option<scheduler::Policy>,
    report: &impl Fn(Event),
) -> Result<()> {
    let process = &job.0.process;
    let mut spawned = false;
    let fullscreen = host::FullscreenOption::apply(game, mode)?;
    let result = (|| {
        let mut startup_output = File::open(log_path(&request.instance))?;
        startup_output.seek(SeekFrom::End(0))?;
        #[cfg(target_os = "linux")]
        let observe_graphics =
            graphics::accepts_graphics_backend(&request.version) || !request.game.gpu.is_empty();
        #[cfg(target_os = "linux")]
        let graphics_output = observe_graphics
            .then(|| {
                let mut output = File::open(log_path(&request.instance)).ok()?;
                output.seek(SeekFrom::End(0)).ok()?;
                Some(BufReader::new(output))
            })
            .flatten();
        let mut child = command.spawn().context("创建 Minecraft 进程")?;
        spawned = true;
        let _attached = process.attach(child.id());
        report(Event::ProcessSpawned);
        if let Some(warning) = host::apply_child_priority(&child, request.game.priority) {
            let _ = writeln!(log, "{warning}");
            report(Event::Warning(warning));
        }
        #[cfg(any(target_os = "linux", windows))]
        let monitor =
            policy.and_then(
                |policy| match scheduler::Monitor::start(&child, policy, log) {
                    Ok(monitor) => Some(monitor),
                    Err(error) => {
                        let _ = writeln!(
                            log,
                            "Java scheduling - thread monitoring unavailable ({error})"
                        );
                        None
                    }
                },
            );
        if mode == WindowMode::Borderless
            && let Err(error) = host::apply_borderless(&mut child)
        {
            let warning = tr_format!("无法设置全屏窗口 - {error:#}", error = error);
            let _ = writeln!(log, "{warning}");
            report(Event::Warning(warning));
        }
        wait_for_game_start(&mut child, BufReader::new(startup_output), process, report)?;
        #[cfg(any(target_os = "linux", windows))]
        if let Some(monitor) = &monitor {
            monitor.game_ready();
        }
        report(Event::Started);
        #[cfg(target_os = "linux")]
        if observe_graphics {
            let details = vulkan::observe_runtime(&mut child, graphics_output, |child| {
                process.poll(child, report)
            });
            for detail in &details {
                let _ = writeln!(log, "Minecraft - {detail}");
            }
            report(Event::GraphicsRuntime(details));
        }
        let exit = process
            .wait(&mut child, report)
            .context("获取 Minecraft 退出状态")?;
        ensure!(exit.success(), "Minecraft 异常退出（{exit}）");
        Ok(())
    })();
    if let Some(fullscreen) = fullscreen
        && let Err(error) = fullscreen.restore()
    {
        let warning = tr_format!("恢复游戏全屏选项失败 - {error:#}", error = error);
        let _ = writeln!(log, "{warning}");
        report(Event::Warning(warning));
    }
    if spawned && job.has_exit_command() {
        report(Event::AfterCommand);
        let _ = writeln!(log, "{}", tr!("正在执行退出后命令"));
        if let Err(error) =
            automation::execute(&job.0.commands.after, request, game, &job.0.control)
        {
            let warning = tr_format!("退出后命令失败 - {error:#}", error = error);
            let _ = writeln!(log, "{warning}");
            report(Event::Warning(warning));
        }
    }
    result
}

#[cfg(not(target_os = "android"))]
fn wait_for_game_start(
    child: &mut std::process::Child,
    mut output: impl BufRead,
    process: &process::Controller,
    report: &impl Fn(Event),
) -> Result<()> {
    let mut line = Vec::new();
    loop {
        if let Some(status) = process
            .poll(child, report)
            .context("获取 Minecraft 退出状态")?
        {
            anyhow::bail!(tr_format!(
                "Minecraft 在完成启动前退出（{status}）。",
                status = status
            ));
        }
        if output.read_until(b'\n', &mut line)? == 0 {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        if line.ends_with(b"\n") {
            let message = String::from_utf8_lossy(&line);
            // Modern and legacy clients log texture atlas creation after renderer initialization.
            if message.contains("Created: ") && message.contains("atlas") {
                return Ok(());
            }
            line.clear();
        }
    }
}

fn os_version() -> String {
    #[cfg(windows)]
    {
        let build = sysinfo::System::kernel_version().unwrap_or_default();
        // Both Windows 10 and 11 identify their kernel as 10.0 for launcher rules.
        format!("10.0.{build}")
    }
    #[cfg(target_os = "linux")]
    {
        sysinfo::System::kernel_version().unwrap_or_default()
    }
    #[cfg(target_os = "macos")]
    {
        sysinfo::System::os_version().unwrap_or_default()
    }
    #[cfg(target_os = "android")]
    {
        String::new()
    }
}

pub fn has_local_game_version(root: &Path, id: &str) -> bool {
    let Ok(id) = safe_name(id) else {
        return false;
    };
    let cache = root.join("minecraft");
    ["json", "jar"].into_iter().all(|extension| {
        version_file(&cache, id, extension)
            .metadata()
            .is_ok_and(|file| file.is_file() && file.len() > 0)
    })
}

fn version_file(cache: &Path, id: &str, extension: &str) -> PathBuf {
    cache
        .join("versions")
        .join(id)
        .join(format!("{id}.{extension}"))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_reader(BufReader::new(
        File::open(path).with_context(|| format!("找不到 {}", path.display()))?,
    ))
    .with_context(|| format!("读取 {}", path.display()))
}

fn path_text(path: &Path) -> Result<String> {
    path.to_str()
        .map(str::to_owned)
        .with_context(|| format!("路径无法传给 Java：{}", path.display()))
}

fn read_base(
    cache: &Path,
    game_id: &str,
    base_json: &Path,
    checker: &ArtifactChecker,
) -> Result<(Profile, Layer)> {
    if let Some(record) = loaders::ProfileIntegrity::read(cache, game_id)? {
        checker.verify_recorded_file(base_json, &record.profile)?;
    }
    let official: Profile = read_json(base_json)?;
    let base: Layer = read_json(base_json)?;
    ensure!(
        official.id == game_id
            && base.id == game_id
            && base.inherits_from.is_none()
            && base
                .main_class
                .as_ref()
                .is_some_and(|value| !value.trim().is_empty() && !value.starts_with('-')),
        "原版启动资料与 Minecraft {game_id} 不符，或缺少入口类"
    );
    Ok((official, base))
}

struct ArtifactChecker<'a> {
    cache: &'a Path,
    control: &'a Control,
    report: &'a dyn Fn(Event),
    integrity: bool,
    inspect_only: bool,
    checked: usize,
    total: Option<usize>,
    last_update: Option<Instant>,
    verified_outputs: HashMap<PathBuf, files::FileDigest>,
}

impl ArtifactChecker<'_> {
    fn loader_layer(
        &mut self,
        game: &str,
        id: &str,
        platform: &Platform,
        os: &str,
    ) -> Result<(Layer, BTreeMap<PathBuf, loaders::RecordedDownload>)> {
        ensure!(id != game, "实例缺少加载器启动配置");
        let path = version_file(self.cache, id, "json");
        self.report_file(&self.label(&path));
        let record = loaders::ProfileIntegrity::read(self.cache, id)?;
        if let Some(record) = &record {
            self.verify_recorded_file(&path, &record.profile)?;
        }
        let layer: Layer = read_json(&path)?;
        ensure!(
            layer.id == id
                && layer.inherits_from.as_deref() == Some(game)
                && layer
                    .main_class
                    .as_ref()
                    .is_some_and(|value| !value.trim().is_empty() && !value.starts_with('-')),
            "加载器启动资料与 Minecraft {game} 不匹配，或缺少入口类"
        );
        self.checked += 1;
        let downloads = if let Some(record) = record {
            for (relative, digest) in record.outputs {
                let path = self.cache.join(relative);
                self.report_file(&self.label(&path));
                self.verify_recorded_file(&path, &digest)?;
                self.checked += 1;
                self.verified_outputs.insert(path, digest);
            }
            record.downloads
        } else {
            // Installations made before the integrity record existed still list known generated artifacts in the profile.
            for library in &layer.libraries {
                let Some((regular, native)) = library.launch_files(platform, os)? else {
                    continue;
                };
                for artifact in regular
                    .into_iter()
                    .chain(native)
                    .filter(|artifact| artifact.url.is_empty())
                {
                    let path = self.cache.join("libraries").join(library_path(
                        artifact.path.as_deref().context("加载器产物缺少文件路径")?,
                    )?);
                    let digest = files::FileDigest {
                        sha1: artifact.sha1.clone(),
                        size: artifact.size,
                    };
                    self.report_file(&self.label(&path));
                    self.verify_recorded_file(&path, &digest)?;
                    self.checked += 1;
                    self.verified_outputs.insert(path, digest);
                }
                if !library.has_downloads()
                    && library.url.as_deref().is_none_or(str::is_empty)
                    && library.checksums.is_empty()
                {
                    let path = self
                        .cache
                        .join("libraries")
                        .join(loaders::coordinate_path(&library.name)?);
                    ensure!(
                        self.legacy_file_valid(&path, None),
                        "加载器嵌入依赖缺失或损坏：{}",
                        path.display()
                    );
                }
            }
            BTreeMap::new()
        };
        Ok((layer, downloads))
    }

    fn loader_downloads(
        &mut self,
        downloads: BTreeMap<PathBuf, loaders::RecordedDownload>,
    ) -> Result<()> {
        let specs: Vec<_> = downloads
            .iter()
            .map(|(path, download)| {
                files::FileSpec::new(
                    path.clone(),
                    path.display().to_string(),
                    download.url.clone(),
                    download.digest.sha1.clone(),
                    Some(download.digest.size),
                )
            })
            .collect();
        self.check_batch(Stage::Loader, &specs)?;
        for (path, download) in downloads {
            self.verified_outputs
                .insert(self.cache.join(path), download.digest);
        }
        Ok(())
    }

    fn check_batch(&mut self, stage: Stage, specs: &[files::FileSpec]) -> Result<()> {
        if specs.is_empty() {
            return Ok(());
        }
        if self.inspect_only {
            let mut buffer = [0; files::BUFFER_SIZE];
            for spec in specs {
                self.control.checkpoint()?;
                ensure!(
                    spec.cached_with_buffer(
                        &self.cache.join(&spec.path),
                        self.control,
                        Some(&mut buffer)
                    )?
                    .is_some(),
                    tr_format!("文件缺失或损坏 - {}", spec.label)
                );
                self.checked += 1;
            }
            return Ok(());
        }
        download::repair_batch(
            self.cache,
            self.control,
            stage,
            specs,
            self.integrity,
            |progress| {
                (self.report)(Event::FilesChecked {
                    count: self.checked + progress.files,
                    total: self.total,
                    file: progress.file,
                });
            },
        )?;
        self.checked += specs.len();
        Ok(())
    }

    fn verify_recorded_file(&self, path: &Path, digest: &files::FileDigest) -> Result<()> {
        self.control.checkpoint()?;
        ensure!(
            fs::metadata(path)
                .is_ok_and(|metadata| metadata.is_file() && metadata.len() == digest.size),
            "游戏文件缺失或大小异常：{}",
            path.display()
        );
        if self.integrity {
            files::verify(path, &digest.sha1, Some(digest.size), self.control)
                .with_context(|| format!("游戏文件校验失败：{}", path.display()))?;
        }
        Ok(())
    }
    fn repair(&self, spec: &files::FileSpec) -> Result<()> {
        ensure!(
            !self.inspect_only,
            tr_format!("文件缺失或损坏 - {}", spec.label)
        );
        self.control.checkpoint()?;
        (self.report)(Event::RepairStarted {
            file: spec.label.clone(),
            total: spec.size,
        });
        let last_update = Cell::new(Instant::now());
        spec.repair(self.cache, self.control, &|event| match event {
            files::TransferEvent::Bytes(bytes) => {
                if bytes == 0 || last_update.get().elapsed() >= Duration::from_millis(100) {
                    last_update.set(Instant::now());
                    (self.report)(Event::RepairBytes(bytes));
                }
            }
            files::TransferEvent::Verifying => (self.report)(Event::RepairVerifying),
        })
        .with_context(|| format!("修复游戏文件 {}", spec.path.display()))?;
        (self.report)(Event::RepairFinished);
        Ok(())
    }

    fn check(&mut self, path: &Path, artifact: Option<&Artifact>) -> Result<()> {
        self.control.checkpoint()?;
        if self.has_verified(path, artifact) {
            return Ok(());
        }
        let label = self.label(path);
        self.report_file(&label);
        let metadata = fs::metadata(path)
            .ok()
            .filter(|metadata| metadata.is_file());
        if let Some(artifact) = artifact.filter(|artifact| {
            metadata
                .as_ref()
                .is_none_or(|metadata| metadata.len() != artifact.size)
                || (self.integrity
                    && files::verify(path, &artifact.sha1, Some(artifact.size), self.control)
                        .is_err())
        }) {
            ensure!(
                !artifact.url.is_empty(),
                "游戏文件缺失或损坏且没有下载地址：{}。请重新安装对应版本。",
                path.display()
            );
            self.repair(&files::FileSpec::artifact(
                path.strip_prefix(self.cache)?.to_owned(),
                label,
                artifact.clone(),
            ))?;
        } else {
            ensure!(
                metadata.is_some_and(|metadata| artifact.is_some() || metadata.len() != 0),
                "游戏文件缺失或为空：{}。请重新安装对应版本后重试",
                path.display()
            );
        }
        self.checked += 1;
        Ok(())
    }

    fn has_verified(&self, path: &Path, artifact: Option<&Artifact>) -> bool {
        self.verified_outputs.get(path).is_some_and(|digest| {
            artifact.is_none_or(|file| {
                file.size == digest.size && file.sha1.eq_ignore_ascii_case(&digest.sha1)
            })
        })
    }

    fn label(&self, path: &Path) -> String {
        path.strip_prefix(self.cache)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    fn queue_artifact(
        &mut self,
        path: &Path,
        artifact: Option<&Artifact>,
        batch: &mut BTreeMap<PathBuf, files::FileSpec>,
    ) -> Result<()> {
        self.control.checkpoint()?;
        if self.has_verified(path, artifact) {
            return Ok(());
        }
        let Some(artifact) =
            artifact.filter(|file| !file.url.is_empty() && files::valid_hash(&file.sha1))
        else {
            return self.check(path, artifact);
        };
        let relative = path.strip_prefix(self.cache)?;
        if let Some(queued) = batch.get(relative) {
            ensure!(
                queued.size == Some(artifact.size)
                    && queued.sha1.eq_ignore_ascii_case(&artifact.sha1),
                "游戏文件的下载校验信息不一致：{}",
                path.display()
            );
        } else {
            batch.insert(
                relative.to_owned(),
                files::FileSpec::artifact(relative.to_owned(), self.label(path), artifact.clone()),
            );
        }
        Ok(())
    }

    fn check_legacy(&mut self, path: &Path, library: &Library) -> Result<()> {
        self.control.checkpoint()?;
        self.report_file(&library.name);
        let hash = library
            .checksums
            .first()
            .filter(|hash| files::valid_hash(hash));
        if self
            .verified_outputs
            .get(path)
            .is_some_and(|digest| hash.is_none_or(|hash| hash.eq_ignore_ascii_case(&digest.sha1)))
        {
            return Ok(());
        }
        if !self.legacy_file_valid(path, hash.map(String::as_str)) {
            self.control.checkpoint()?;
            ensure!(
                library.url.as_ref().is_some_and(|url| !url.is_empty()) || hash.is_some(),
                "游戏依赖缺失或损坏且没有可验证的下载地址：{}。请重新安装对应加载器。",
                path.display()
            );
            ensure!(
                !self.inspect_only,
                tr_format!("文件缺失或损坏 - {}", library.name)
            );
            self.repair(&loaders::legacy_library(
                library,
                loaders::MOJANG_MAVEN,
                self.control,
            )?)?;
        }
        self.checked += 1;
        Ok(())
    }

    fn legacy_file_valid(&self, path: &Path, hash: Option<&str>) -> bool {
        fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
            && (!self.integrity
                || hash.map_or_else(
                    || {
                        path.extension().is_none_or(|extension| extension != "jar")
                            || File::open(path).is_ok_and(|file| zip::ZipArchive::new(file).is_ok())
                    },
                    |hash| files::verify(path, hash, None, self.control).is_ok(),
                ))
    }

    fn report_file(&mut self, name: &str) {
        if self
            .last_update
            .is_none_or(|last| last.elapsed() >= Duration::from_millis(100))
        {
            self.last_update = Some(Instant::now());
            (self.report)(Event::FilesChecked {
                count: self.checked,
                total: self.total,
                file: Some(name.to_owned()),
            });
        }
    }

    fn finish_files(&mut self, phase: Phase) {
        (self.report)(Event::FilesChecked {
            count: self.checked,
            total: self.total,
            file: None,
        });
        (self.report)(Event::PhaseFinished(phase, String::new()));
        self.checked = 0;
        self.total = None;
        self.last_update = None;
    }
}

struct Classpath {
    value: String,
    #[cfg(target_os = "android")]
    jna_dispatch: Option<&'static str>,
    #[cfg(target_os = "android")]
    lwjgl: lwjgl::Lwjgl,
}

struct LaunchLibrary<'a> {
    library: &'a Library,
    regular: Option<&'a Artifact>,
    native: Option<&'a Artifact>,
}

fn launch_libraries<'a>(
    base: &'a [Library],
    loader: Option<&'a Layer>,
    platform: &Platform,
    os_version: &str,
) -> Result<Vec<LaunchLibrary<'a>>> {
    let mut keys = HashSet::new();
    let mut libraries = Vec::new();
    for library in loader
        .into_iter()
        .flat_map(|layer| &layer.libraries)
        .chain(base)
    {
        let Some((regular, native)) = library.launch_files(platform, os_version)? else {
            continue;
        };
        let mut coordinate = library.name.split(':');
        let group = coordinate.next();
        let artifact = coordinate.next();
        coordinate.next();
        let key = (group, artifact, coordinate.next());
        if keys.insert(key) {
            libraries.push(LaunchLibrary {
                library,
                regular,
                native,
            });
        }
    }
    Ok(libraries)
}

#[cfg(any(target_os = "android", test))]
fn android_dependencies<'a>(
    base_id: &str,
    base: &'a [Library],
    loader: Option<(&'a Layer, Loader)>,
    platform: &Platform,
    os_version: &str,
) -> Result<(Vec<LaunchLibrary<'a>>, lwjgl::Lwjgl)> {
    let mut libraries =
        launch_libraries(base, loader.map(|(layer, _)| layer), platform, os_version)?;
    let legacy_client = match loader {
        None => Some(base_id),
        Some((layer, Loader::Forge))
            if layer.inherits_from.as_deref() == Some(base_id)
                && layer.main_class.as_deref() == Some("net.minecraft.launchwrapper.Launch") =>
        {
            Some(base_id)
        }
        _ => None,
    };
    let lwjgl = lwjgl::Lwjgl::select(&mut libraries, legacy_client)?;
    Ok((libraries, lwjgl))
}

#[cfg(target_os = "android")]
pub(super) fn check_android_profile(
    base: &Profile,
    loader: Option<(&[u8], Loader)>,
) -> Result<Vec<files::FileSpec>> {
    let loader = loader
        .map(|(bytes, loader)| serde_json::from_slice::<Layer>(bytes).map(|layer| (layer, loader)))
        .transpose()?;
    let (libraries, _) = android_dependencies(
        &base.id,
        &base.libraries,
        loader.as_ref().map(|(layer, loader)| (layer, *loader)),
        &Platform::current()?,
        &os_version(),
    )?;
    libraries
        .iter()
        .filter_map(|entry| lwjgl::compatibility_jar(&entry.library.name))
        .map(|artifact| {
            let path = library_path(artifact.path.as_deref().context("依赖库缺少文件路径")?)?;
            let name = path.file_name().context("依赖库缺少文件名")?;
            Ok(files::FileSpec::artifact(
                Path::new("libraries").join(&path),
                name.to_string_lossy().into_owned(),
                artifact.clone(),
            ))
        })
        .collect()
}

fn classpath(
    cache: &Path,
    profile: &Profile,
    base: &Layer,
    loader: Option<(&Layer, Loader)>,
    platform: &Platform,
    os_version: &str,
    natives: &Path,
    checker: &mut ArtifactChecker<'_>,
) -> Result<Classpath> {
    #[cfg(target_os = "android")]
    let (libraries, lwjgl) =
        android_dependencies(&base.id, &base.libraries, loader, platform, os_version)?;
    let loader = loader.map(|(layer, _)| layer);
    #[cfg(not(target_os = "android"))]
    let libraries = launch_libraries(&base.libraries, loader, platform, os_version)?;
    #[cfg(target_os = "android")]
    let jna_dispatch = jna::dispatch_library(libraries.iter().filter_map(|entry| {
        (entry.regular.is_some() || !entry.library.has_downloads())
            .then_some(entry.library.name.as_str())
    }));

    let mut classpath = Vec::new();
    let mut pending = BTreeMap::new();
    #[cfg(not(target_os = "android"))]
    let mut native_jars = Vec::new();
    for LaunchLibrary {
        library,
        regular,
        native,
    } in libraries
    {
        if let Some(artifact) = regular {
            let path = cache.join("libraries").join(library_path(
                artifact.path.as_deref().context("依赖库缺少文件路径")?,
            )?);
            checker.queue_artifact(&path, Some(artifact), &mut pending)?;
            classpath.push(path);
        } else if !library.has_downloads() {
            let path = cache
                .join("libraries")
                .join(loaders::coordinate_path(&library.name)?);
            checker.check_legacy(&path, library)?;
            classpath.push(path);
        }
        #[cfg(not(target_os = "android"))]
        if let Some(native) = native {
            let path = cache.join("libraries").join(library_path(
                native.path.as_deref().context("本机依赖缺少文件路径")?,
            )?);
            checker.queue_artifact(&path, Some(native), &mut pending)?;
            native_jars.push((path, library.extraction_excludes()));
        }
        #[cfg(target_os = "android")]
        let _ = (native, natives);
    }
    let jar = loader
        .and_then(|layer| layer.jar.as_deref())
        .or(base.jar.as_deref())
        .unwrap_or(&base.id);
    let jar = safe_name(jar)?;
    let client = version_file(cache, jar, "jar");
    checker.queue_artifact(
        &client,
        (jar == base.id).then_some(&profile.downloads.client),
        &mut pending,
    )?;
    checker.check_batch(Stage::Libraries, &pending.into_values().collect::<Vec<_>>())?;
    #[cfg(not(target_os = "android"))]
    for (path, excludes) in native_jars {
        if checker.inspect_only {
            continue;
        }
        extract_natives(&path, natives, excludes, checker.control)
            .with_context(|| format!("解压本机依赖 {}", path.display()))?;
    }
    classpath.push(client);
    let value = std::env::join_paths(classpath)
        .context("组合游戏依赖的 classpath")?
        .into_string()
        .map_err(|_| anyhow::anyhow!("classpath 路径包含无效字符"))?;
    Ok(Classpath {
        value,
        #[cfg(target_os = "android")]
        jna_dispatch,
        #[cfg(target_os = "android")]
        lwjgl,
    })
}

#[cfg(not(target_os = "android"))]
fn extract_natives(
    jar: &Path,
    natives: &Path,
    excludes: &[String],
    control: &Control,
) -> Result<()> {
    let mut archive = zip::ZipArchive::new(File::open(jar)?)?;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index)?;
        let name = file.name()?;
        if file.is_dir()
            || name.starts_with("META-INF/")
            || excludes.iter().any(|prefix| name.starts_with(prefix))
        {
            continue;
        }
        ensure!(!file.is_symlink(), "本机依赖包含链接 {name}");
        let path = natives.join(files::archive_path(&name)?);
        let size = file.size();
        ensure!(size <= files::ARTIFACT_LIMIT, "本机依赖文件过大");
        files::publish(&path, &mut file, None, Some(size), control)?;
    }
    Ok(())
}

struct GameAssets {
    id: String,
    directory: PathBuf,
    index: AssetIndex,
}

fn game_assets(
    cache: &Path,
    game: &Path,
    profile: &Profile,
    checker: &mut ArtifactChecker<'_>,
) -> Result<GameAssets> {
    let index_id = safe_name(&profile.asset_index.id)?;
    let assets = cache.join("assets");
    let index_file = assets.join("indexes").join(format!("{index_id}.json"));
    checker.check(&index_file, Some(&profile.asset_index.artifact))?;
    let index: AssetIndex = match read_json(&index_file) {
        Err(error) if !checker.integrity => {
            let spec = files::FileSpec::artifact(
                index_file.strip_prefix(cache)?.to_owned(),
                format!("{index_id}.json"),
                profile.asset_index.artifact.clone(),
            );
            checker
                .repair(&spec)
                .with_context(|| format!("无法恢复资源索引：{error:#}"))?;
            read_json(&index_file)?
        }
        result => result?,
    };
    // Legacy clients read these files by names instead of object hashes.
    let virtual_root = index
        .virtual_assets
        .then(|| assets.join("virtual").join(index_id));
    let resources = index.map_to_resources.then(|| game.join("resources"));
    let objects = asset_files(&index)?;
    checker.total = Some(
        checker.checked
            + objects.len()
            + (usize::from(virtual_root.is_some()) + usize::from(resources.is_some()))
                * index.objects.len(),
    );
    checker
        .check_batch(Stage::Assets, &objects)
        .context("检查游戏资源")?;
    checker.last_update = None;
    for (root, managed) in virtual_root
        .iter()
        .map(|root| (root, true))
        .chain(resources.iter().map(|root| (root, false)))
    {
        for (name, object) in &index.objects {
            checker.control.checkpoint()?;
            let hash = object.hash.to_ascii_lowercase();
            let path = root.join(files::archive_path(name)?);
            checker.report_file(name);
            if !path.is_file()
                || (managed
                    && checker.integrity
                    && files::verify(&path, &hash, Some(object.size), checker.control).is_err())
            {
                ensure!(
                    !checker.inspect_only,
                    tr_format!("文件缺失或损坏 - {}", name)
                );
                let source = assets.join("objects").join(&hash[..2]).join(&hash);
                let mut source =
                    File::open(&source).with_context(|| format!("缺少旧版游戏资源 {name}"))?;
                files::publish(
                    &path,
                    &mut source,
                    Some(&hash),
                    Some(object.size),
                    checker.control,
                )?;
            }
            checker.checked += 1;
        }
    }
    Ok(GameAssets {
        id: index_id.to_owned(),
        directory: virtual_root.or(resources).unwrap_or(assets),
        index,
    })
}

fn installed_language(
    locale: Locale,
    index: &AssetIndex,
    assets: &Path,
    client: &Path,
) -> Option<&'static str> {
    let codes = locale.game_codes();
    for code in codes {
        if ["json", "lang"].iter().any(|extension| {
            index
                .objects
                .get(&format!("minecraft/lang/{code}.{extension}"))
                .and_then(|object| {
                    let hash = object.hash.to_ascii_lowercase();
                    (hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
                        .then(|| assets.join("objects").join(&hash[..2]).join(hash))
                })
                .is_some_and(|path| path.is_file())
        }) {
            return Some(code);
        }
    }
    let archive = zip::ZipArchive::new(File::open(client).ok()?).ok()?;
    codes.into_iter().find(|code| {
        ["assets/minecraft/lang", "lang"].iter().any(|directory| {
            ["json", "lang"].iter().any(|extension| {
                archive
                    .index_for_name(&format!("{directory}/{code}.{extension}"))
                    .is_some()
            })
        })
    })
}

fn push_arguments(
    target: &mut Vec<String>,
    arguments: &[Argument],
    variables: &HashMap<&str, String>,
    platform: &Platform,
    os: &str,
    features: &[&str],
) -> Result<()> {
    for arg in arguments {
        let values = match arg {
            Argument::Plain(text) => std::slice::from_ref(text),
            Argument::Conditional { rules, value }
                if Rule::allows_features(rules, platform, os, features)? =>
            {
                match value {
                    ArgumentValue::Single(text) => std::slice::from_ref(text),
                    ArgumentValue::Multiple(args) => args,
                }
            }
            Argument::Conditional { .. } => continue,
        };
        for value in values {
            target.push(expand(value, variables)?);
        }
    }
    Ok(())
}

fn expand(mut template: &str, variables: &HashMap<&str, String>) -> Result<String> {
    let mut output = String::new();
    while let Some((text, variable)) = template.split_once("${") {
        output.push_str(text);
        let (name, rest) = variable.split_once('}').context("启动参数中的变量未闭合")?;
        output.push_str(
            variables
                .get(name)
                .with_context(|| format!("未知启动参数变量 {name}"))?,
        );
        template = rest;
    }
    output.push_str(template);
    Ok(output)
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/launch.rs"]
mod tests;
