#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
pub mod android_advice;
#[cfg(any(target_os = "android", all(test, target_os = "linux")))]
pub mod android_vulkan;
#[cfg(not(target_os = "android"))]
mod automation;
#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(any(target_os = "android", test))]
mod game_agent;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod graphics;
mod graphics_runtime;
#[cfg(any(target_os = "android", all(test, target_os = "linux")))]
mod guest;
pub mod health;
mod heap;
#[cfg(not(target_os = "android"))]
mod host;
#[cfg(any(target_os = "android", test))]
mod jna;
#[cfg(any(target_os = "android", test))]
mod jvm;
#[cfg(any(target_os = "android", test))]
mod lwjgl;
mod options;
mod prepare;
#[cfg(not(target_os = "android"))]
pub mod process;
pub mod safe;
#[cfg(any(target_os = "linux", windows))]
mod scheduler;
#[cfg(target_os = "linux")]
pub mod vulkan;

#[cfg(target_os = "android")]
use android as platform;
#[cfg(not(target_os = "android"))]
use desktop as platform;

#[cfg(target_os = "android")]
pub use android::game_result as android_game_result;
#[cfg(not(target_os = "android"))]
pub use host::HostOptions;
#[cfg(target_os = "android")]
pub use options::seed_android_options;
#[cfg(target_os = "android")]
pub use prepare::check_android_profile;

#[cfg(test)]
use std::time::Duration;
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{BufReader, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
};

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;

use crate::i18n::Locale;

#[cfg(any(target_os = "android", test))]
use super::manifest::Artifact;
#[cfg(not(target_os = "android"))]
use super::settings::{LaunchCommands, WindowMode};
use super::{
    Control, Loader, Progress, Stage, asset_files, download, files, game_directory, java,
    java_requirement, loaders,
    manifest::{AssetIndex, Library, Platform, Profile, Rule, safe_name},
    multiplayer::ServerAddress,
    settings::{self, GAME_USE_LOCK, GameDownloadSource, GameOptions, jvm_arguments},
};

use prepare::*;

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
    variables.insert("auth_access_token", account.access_token().to_owned());
    variables.insert(
        "auth_session",
        format!("token:{}:{}", account.access_token(), profile.id.simple()),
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

#[allow(dead_code)]
struct LaunchLocks {
    instance: File,
    content: Option<File>,
    game_use: File,
}

struct ExecutionInputs<'a> {
    request: &'a Request,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    game_id: &'a str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    cache: &'a Path,
    game: &'a Path,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    log_path: &'a Path,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    official: &'a Profile,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    layer_present: bool,
    main: &'a str,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    classpath: Classpath,
    account_agent: Option<super::account::agent::Agent>,
    jvm: Vec<String>,
    args: Vec<String>,
    runtime: platform::Runtime,
    locks: LaunchLocks,
    natives: tempfile::TempDir,
    control: &'a Control,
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
    let game_use = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(request.content.join(GAME_USE_LOCK))?;
    game_use
        .try_lock()
        .context("游戏目录正在使用，请关闭对应游戏或等待整合包安装完成")?;
    let locks = LaunchLocks {
        instance: instance_lock,
        content: content_lock,
        game_use,
    };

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
        let (official, base) = resolve_base(&cache, game_id, control, report, &checker)?;

        report(Event::PhaseStarted(Phase::Java));
        let required = java_requirement(&official).unwrap_or(8);
        let runtime = platform::Runtime::resolve(request, required, control, report)?;

        report(Event::PhaseStarted(Phase::Files));
        let platform = Platform::current()?;
        let os = os_version();
        let layer = resolve_loader_layer(
            request,
            &cache,
            &official,
            game_id,
            launch_id,
            required,
            &runtime,
            &platform,
            &os,
            control,
            report,
            &mut checker,
        )?;
        let launch_id = layer.as_ref().map_or(game_id, |layer| layer.id.as_str());
        let temporary_root = platform::natives_parent(request)?;
        let natives = tempfile::Builder::new()
            .prefix("natives-")
            .tempdir_in(temporary_root)?;
        let native_root = natives.path();
        let cp = classpath(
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
                    skin::offline_agent(request.uuid, native_root, &cache.join("assets"))?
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
        variables.insert("classpath", cp.value.clone());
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
        let unified_gc = runtime.unified_gc();

        heap::configure(
            request,
            &game,
            required,
            unified_gc && matches!(purpose, Purpose::Launch),
            &mut jvm,
            &extra,
            &mut log,
        )?;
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

        report(Event::PhaseStarted(Phase::Graphics));
        let (execution, mut warnings) = platform::PreparedExecution::prepare(
            ExecutionInputs {
                request,
                game_id,
                cache: &cache,
                game: &game,
                log_path: &log_path,
                official: &official,
                layer_present: layer.is_some(),
                main,
                classpath: cp,
                account_agent,
                jvm,
                args,
                runtime,
                locks,
                natives,
                control,
            },
            &mut checker,
            &mut log,
            report,
        )?;

        control.checkpoint()?;
        sync_language(
            request.language,
            &assets.index,
            &cache,
            game_id,
            &game,
            &mut log,
            &mut warnings,
            report,
        )?;

        for warning in warnings {
            let _ = writeln!(log, "{warning}");
            report(Event::Warning(warning));
        }

        report(Event::PhaseStarted(Phase::Start));
        execution.before_launch(job, request, &game, &mut log, report)?;
        job.begin_launch()?;
        execution.execute(job, request, &game, &mut log, report)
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

#[allow(clippy::too_many_arguments)]
fn sync_language(
    language: Option<Locale>,
    index: &AssetIndex,
    cache: &Path,
    game_id: &str,
    game: &Path,
    log: &mut File,
    warnings: &mut Vec<String>,
    report: &impl Fn(Event),
) -> Result<()> {
    let Some(locale) = language else {
        report(Event::PhaseSkipped(
            Phase::Language,
            tr!("游戏语言跟随已关闭").to_owned(),
        ));
        return Ok(());
    };

    report(Event::PhaseStarted(Phase::Language));

    match installed_language(
        locale,
        index,
        &cache.join("assets"),
        &version_file(cache, game_id, "jar"),
    ) {
        Some(code) => match options::GameOptionsFile::open(game)
            .and_then(|options| options.set("lang", Some(code)))
        {
            Ok(()) => {
                let detail = tr_format!("Minecraft 语言已同步 - {code}", code = code);
                writeln!(log, "{detail}")?;
                report(Event::PhaseFinished(Phase::Language, detail));
            }
            Err(error) => {
                let detail = tr_format!("无法同步 Minecraft 语言 - {error:#}", error = error);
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

    Ok(())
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
#[path = "../../../../test/core/minecraft/launch.rs"]
mod tests;
