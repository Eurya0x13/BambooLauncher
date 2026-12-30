use std::{
    ffi::CStr,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicI64, Ordering},
        mpsc,
    },
};

use anyhow::{Context as _, Result, bail, ensure};
use sha2::{Digest as _, Sha256};

use super::{
    ArtifactChecker, Control, Event, ExecutionInputs, LaunchControl, LaunchLocks, Phase, Request,
    android_vulkan,
    game_agent::{self, AndroidAgent},
    java,
    jvm::{invocation_arguments, launch_request},
    loaders,
    lwjgl::Lwjgl,
    options, path_text,
    settings::GAME_USE_LOCK,
    version_file,
};
use crate::minecraft::{Loader, private_data_dir};

pub(super) struct Runtime {
    pub(super) root: PathBuf,
}

impl Runtime {
    pub(super) fn resolve(
        request: &Request,
        required: u8,
        control: &Control,
        report: &impl Fn(Event),
    ) -> Result<Self> {
        let root = java::bundled_runtime(&request.game.java, required, control)?;
        report(Event::PhaseFinished(
            Phase::Java,
            root.display().to_string(),
        ));

        Ok(Self { root })
    }

    pub(super) fn unified_gc(&self) -> bool {
        !self.root.join("lib/rt.jar").is_file()
    }
}

pub(super) fn natives_parent(_request: &Request) -> Result<PathBuf> {
    private_data_dir()
}

pub(super) struct PreparedExecution {
    runtime: Runtime,
    cache: PathBuf,
    log_path: PathBuf,
    classpath: String,
    jna_dispatch: Option<&'static str>,
    vulkan: android_vulkan::Plan,
    lwjgl: Lwjgl,
    main: String,
    client: Option<(PathBuf, String)>,
    client_mappings: Option<PathBuf>,
    input_only_entry: bool,
    account_agent: Option<crate::minecraft::account::agent::Agent>,
    jvm: Vec<String>,
    args: Vec<String>,
    locks: LaunchLocks,
    natives: tempfile::TempDir,
}

impl PreparedExecution {
    pub(super) fn prepare(
        inputs: ExecutionInputs<'_>,
        checker: &mut ArtifactChecker<'_>,
        log: &mut File,
        report: &impl Fn(Event),
    ) -> Result<(Self, Vec<String>)> {
        let ExecutionInputs {
            request,
            game_id,
            cache,
            game,
            log_path,
            official,
            layer_present,
            main,
            classpath,
            account_agent,
            jvm,
            mut args,
            runtime,
            locks,
            natives,
            control,
        } = inputs;

        let lwjgl = classpath.lwjgl;
        let legacy = matches!(lwjgl, Lwjgl::Legacy);
        let input_only_entry =
            game_agent::android_input_only_entry(request.loader, layer_present, main);
        let loader = game_agent::loader(request.loader, layer_present, main, legacy);
        let client = (loader.is_some() || input_only_entry).then(|| {
            (
                version_file(cache, game_id, "jar"),
                official.downloads.client.sha1.clone(),
            )
        });
        let vanilla_client = loader == Some("vanilla");
        let mut client_mappings = None;

        if client.is_some()
            && !legacy
            && runtime.unified_gc()
            && !input_only_entry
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

        writeln!(log, "Android Java - {}", runtime.root.display())?;
        writeln!(log, "Android LWJGL - {}", lwjgl.version())?;
        control.check_cancelled()?;

        let (vulkan, details) = android_vulkan::configure(
            game_id,
            &request.game,
            &mut args,
            lwjgl == Lwjgl::V343 && vanilla_client,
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

        if legacy
            && game_id != "1.7.10"
            && let Err(error) = options::GameOptionsFile::open(game)
                .and_then(|options| options.set_default("useVbo", "true"))
        {
            writeln!(log, "Android legacy VBO default - {error:#}")?;
        }

        Ok((
            Self {
                runtime,
                cache: cache.to_owned(),
                log_path: log_path.to_owned(),
                classpath: classpath.value,
                jna_dispatch: classpath.jna_dispatch,
                vulkan,
                lwjgl,
                main: main.to_owned(),
                client,
                client_mappings,
                input_only_entry,
                account_agent,
                jvm,
                args,
                locks,
                natives,
            },
            Vec::new(),
        ))
    }

    pub(super) fn before_launch(
        &self,
        _job: &LaunchControl,
        _request: &Request,
        _game: &Path,
        _log: &mut File,
        _report: &impl Fn(Event),
    ) -> Result<()> {
        Ok(())
    }

    pub(super) fn execute(
        self,
        _job: &LaunchControl,
        request: &Request,
        game: &Path,
        _log: &mut File,
        report: &impl Fn(Event),
    ) -> Result<()> {
        let Self {
            runtime,
            cache,
            log_path,
            classpath,
            jna_dispatch,
            vulkan,
            lwjgl,
            main,
            client,
            client_mappings,
            input_only_entry,
            account_agent,
            jvm,
            args,
            locks,
            natives,
        } = self;

        let LaunchLocks {
            instance: _instance_lock,
            content: _content_lock,
            game_use,
        } = locks;
        drop(game_use);

        Game {
            options: &request.game,
            runtime: &runtime.root,
            cache: &cache,
            directory: game,
            lock: &request.content.join(GAME_USE_LOCK),
            log: &log_path,
            classpath: &classpath,
            jna_dispatch,
            vulkan,
            lwjgl,
            natives: natives.path(),
            main: &main,
            client: client
                .as_ref()
                .map(|(path, sha1)| (path.as_path(), sha1.as_str())),
            client_mappings: client_mappings.as_deref(),
            input_only_entry,
            loader: request.loader,
            account_agent: account_agent.as_ref(),
            java: &jvm,
            args: &args,
        }
        .run(report)
    }
}

static NEXT_GAME: AtomicI64 = AtomicI64::new(1);
static GAME: Mutex<Option<(i64, mpsc::Sender<i32>)>> = Mutex::new(None);

fn unpack_jar(asset: &CStr, directory: &Path) -> Result<Option<tempfile::NamedTempFile>> {
    let assets = crate::android::app()?.asset_manager();
    let Some(mut jar) = assets.open(asset) else {
        return Ok(None);
    };

    let mut output = tempfile::Builder::new()
        .suffix(".jar")
        .tempfile_in(directory)?;

    io::copy(&mut jar, &mut output)?;
    output.flush()?;

    Ok(Some(output))
}

fn hardware_compatibility(
    classpath: &str,
    directory: &Path,
) -> Result<Option<tempfile::NamedTempFile>> {
    let Some(oshi) = classpath.split(':').map(Path::new).find(|entry| {
        entry
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("oshi-core-") && name.ends_with(".jar"))
    }) else {
        return Ok(None);
    };

    let (size, fingerprint, asset) = match oshi.file_name().and_then(|name| name.to_str()) {
        Some("oshi-core-6.4.5.jar") => (
            970_546,
            "7e634fb57b8763b7803d5f9caaed46d19c3bdbe81ddd8a93e61528c700cdc09e",
            c"game/oshi-android-6.4.5.jar",
        ),
        Some("oshi-core-6.6.5.jar") => (
            991_378,
            "ec2afad57aca1d362c3b313c258aa9f66b517a28c60162a70d5fab3ae1659288",
            c"game/oshi-android-6.6.5.jar",
        ),
        _ => return Ok(None),
    };

    // These class overrides are generated from the exact Mojang dependency at build time.
    let mut source = File::open(oshi)?;

    if source.metadata()?.len() != size {
        return Ok(None);
    }

    let mut digest = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];

    loop {
        let read = source.read(&mut buffer)?;
        if read == 0 {
            break;
        }

        digest.update(&buffer[..read]);
    }

    if hex::encode(digest.finalize()) != fingerprint {
        return Ok(None);
    }

    let jar = unpack_jar(asset, directory)?.context(tr!("APK 缺少 Android 硬件兼容组件。"))?;

    Ok(Some(jar))
}

pub(super) struct Game<'a> {
    pub options: &'a crate::minecraft::settings::GameOptions,
    pub runtime: &'a Path,
    pub cache: &'a Path,
    pub directory: &'a Path,
    pub lock: &'a Path,
    pub log: &'a Path,
    pub classpath: &'a str,
    pub jna_dispatch: Option<&'static str>,
    pub vulkan: super::android_vulkan::Plan,
    pub lwjgl: Lwjgl,
    pub natives: &'a Path,
    pub main: &'a str,
    pub client: Option<(&'a Path, &'a str)>,
    pub client_mappings: Option<&'a Path>,
    pub input_only_entry: bool,
    pub loader: Loader,
    pub account_agent: Option<&'a crate::minecraft::account::agent::Agent>,
    pub java: &'a [String],
    pub args: &'a [String],
}

impl Game<'_> {
    fn loader_mappings(&self) -> Option<PathBuf> {
        let argument = |flag| {
            self.args
                .windows(2)
                .find(|pair| pair[0] == flag)
                .and_then(|pair| super::safe_name(&pair[1]).ok())
        };
        let artifact = format!(
            "{}-{}",
            argument("--fml.mcVersion")?,
            argument("--fml.mcpVersion")?
        );
        let path = self
            .cache
            .join("libraries/de/oceanlabs/mcp/mcp_config")
            .join(&artifact)
            .join(format!("mcp_config-{artifact}-mappings-merged.txt"));

        path.is_file().then_some(path)
    }

    fn launcher_agent(
        &self,
        private: &Path,
        instrument: &Path,
        jli: &Path,
        legacy_agent: bool,
    ) -> Result<Option<tempfile::NamedTempFile>> {
        if self.client.is_none()
            || self.java.iter().any(|argument| {
                ["-javaagent:", "-agentlib:", "-agentpath:", "-Xrun"]
                    .iter()
                    .any(|prefix| argument.starts_with(prefix))
            })
            || !instrument.is_file()
            || !jli.is_file()
        {
            return Ok(None);
        }

        let asset = if legacy_agent {
            c"game/lwjgl2/bamboo-lwjgl2-hardware.jar"
        } else {
            c"game/bamboo-terrain.jar"
        };

        unpack_jar(asset, private)
    }

    pub(super) fn run(&self, report: &impl Fn(Event)) -> Result<()> {
        let private = private_data_dir()?;
        let modular = self.loader == Loader::NeoForge
            && self.main == "cpw.mods.bootstraplauncher.BootstrapLauncher";

        let compatibility = if modular {
            // BootstrapLauncher turns class-path JARs into modules. A class-path
            // overlay would export the same packages as the real library.
            None
        } else {
            hardware_compatibility(self.classpath, &private)?
        };

        let legacy = if matches!(self.lwjgl, Lwjgl::Legacy) {
            Some(
                unpack_jar(c"game/lwjgl2/bamboo-lwjgl2.jar", &private)?
                    .context(tr!("APK 缺少 Bamboo 的 LWJGL 2 兼容组件。"))?,
            )
        } else {
            None
        };

        let mut classpath = Vec::new();

        for jar in [&compatibility, &legacy].into_iter().flatten() {
            classpath.push(path_text(jar.path())?);
        }

        // NeoForge supplies its patched Minecraft module from the installer outputs.
        // Including the original client creates a second module with the same packages.
        classpath.extend(
            self.classpath
                .split(':')
                .filter(|path| {
                    !modular
                        || self
                            .client
                            .is_none_or(|(client, _)| Path::new(path) != client)
                })
                .map(str::to_owned),
        );
        let mut file = tempfile::NamedTempFile::new_in(&private)?;
        let mut exit_status = tempfile::NamedTempFile::new_in(&private)?;
        let ready = tempfile::NamedTempFile::new_in(&private)?;
        let mut jvm = invocation_arguments(self.java)?;

        // Mods commonly unpack Linux JNI libraries under java.io.tmpdir. Shared Android
        // storage can be mounted noexec. Keep the private directory for this whole session.
        let native_tmp = tempfile::Builder::new()
            .prefix("jni-")
            .tempdir_in(&private)?;
        let managed_tmp = !jvm.iter().any(|arg| arg.starts_with("-Djava.io.tmpdir="));

        if managed_tmp {
            jvm.push(format!("-Djava.io.tmpdir={}", path_text(native_tmp.path())?).into());
        }

        jvm.push(format!("-Dbamboo.android.privateDir={}", path_text(&private)?).into());
        let java8 = self.runtime.join("lib/rt.jar").is_file();
        let (library_dir, jli) = if java8 {
            (
                crate::minecraft::java::java8_library_dir(self.runtime),
                "jli/libjli.so",
            )
        } else {
            (self.runtime.join("lib"), "libjli.so")
        };

        let instrument = library_dir.join("libinstrument.so");
        let lwjgl2 = matches!(self.lwjgl, Lwjgl::Legacy);
        let agent_kind = AndroidAgent::select(java8, lwjgl2, self.input_only_entry);
        let launcher = self
            .launcher_agent(
                &private,
                &instrument,
                &library_dir.join(jli),
                agent_kind != AndroidAgent::Modern,
            )
            .unwrap_or_else(|error| {
                if let Ok(mut log) = OpenOptions::new().append(true).open(self.log) {
                    let _ = writeln!(log, "Bamboo launcher agent: {error}");
                }

                None
            });
        let launcher_arg = launcher
            .as_ref()
            .zip(self.client)
            .map(|(agent, (client, _))| {
                Ok::<_, anyhow::Error>(format!(
                    "-agentpath:{}={}={}",
                    path_text(&instrument)?,
                    path_text(agent.path())?,
                    path_text(client)?,
                ))
            })
            .transpose()?;

        // Some Android HotSpot builds cannot append a JAR from an agent after VM creation.
        let bootstrap = if launcher_arg.is_some()
            && agent_kind == AndroidAgent::Modern
            && matches!(self.loader, Loader::Forge | Loader::NeoForge)
        {
            unpack_jar(c"game/bamboo-neoforge-bootstrap.jar", &private)?
        } else {
            None
        };

        let startup = if launcher_arg.is_some() {
            unpack_jar(c"game/bamboo-startup.jar", &private)?
        } else {
            None
        };

        // Bootstrap visibility also works with loaders that rebuild the system class path.
        let glibc = unpack_jar(c"game/glibc-worker-native.jar", &private)?
            .context(tr!("APK 缺少 glibc JNI 运行时。"))?;

        if managed_tmp
            && let Err(error) = super::guest::prepare(
                super::guest::Sources {
                    game: self.directory,
                    loader: self.loader,
                    classpath: &classpath,
                    libraries: &self.cache.join("libraries"),
                },
                glibc.path(),
                native_tmp.path(),
                &private,
                self.log,
                &mut jvm,
            )
            && let Ok(mut log) = OpenOptions::new().append(true).open(self.log)
        {
            let _ = writeln!(log, "Bamboo GNU JNI: {error:#}");
        }

        let boot_path = [Some(&glibc), bootstrap.as_ref(), startup.as_ref()]
            .into_iter()
            .flatten()
            .map(|jar| path_text(jar.path()))
            .collect::<Result<Vec<_>>>()?;

        if !boot_path.is_empty() {
            jvm.push(format!("-Xbootclasspath/a:{}", boot_path.join(":")).into());
        }

        // JNI starts HotSpot without the java launcher. Load both trusted agents
        // through the bundled libinstrument, independently of user JVM options.
        if !java8 && (launcher_arg.is_some() || self.account_agent.is_some()) {
            jvm.push("--add-modules=java.instrument".into());
        }

        if let Some(agent) = self.account_agent {
            jvm.push(agent.option(Some(&instrument))?.into());
            jvm.extend(agent.properties.iter().map(|p| p.as_str().into()));
        }

        if let Some(agent) = &launcher_arg {
            jvm.push(agent.as_str().into());
        }

        let client_digest = if launcher_arg.is_some() {
            self.client
                .map(|(_, sha1)| format!("-Dbamboo.android.clientSha1={sha1}"))
        } else {
            None
        };

        if let Some(digest) = &client_digest {
            jvm.push(digest.as_str().into());

            if agent_kind == AndroidAgent::TextInputOnly {
                jvm.push("-Dbamboo.android.textInputOnly=true".into());
            }

            jvm.push(
                match self.loader {
                    Loader::Fabric => "-Dbamboo.android.gameLoader=fabric",
                    Loader::Quilt => "-Dbamboo.android.gameLoader=quilt",
                    Loader::Forge => "-Dbamboo.android.gameLoader=forge",
                    Loader::NeoForge => "-Dbamboo.android.gameLoader=neoforge",
                    _ => "-Dbamboo.android.gameLoader=vanilla",
                }
                .into(),
            );

            if let Some(path) = self.client_mappings {
                jvm.push(format!("-Dbamboo.android.clientMappings={}", path_text(path)?).into());
            }

            if modular && let Some(path) = self.loader_mappings() {
                jvm.push(format!("-Dbamboo.android.loaderMappings={}", path_text(&path)?).into());
            }
        }

        let fields = [
            path_text(self.runtime)?,
            path_text(self.directory)?,
            path_text(self.lock)?,
            path_text(self.log)?,
            path_text(exit_status.path())?,
            classpath.join(":"),
            self.main.replace('.', "/"),
            self.lwjgl.version().into(),
            path_text(self.natives)?,
            self.jna_dispatch.unwrap_or_default().into(),
            self.vulkan.native.wire().into(),
            self.vulkan.opengl.wire().into(),
        ];
        file.write_all(&launch_request(
            &fields,
            &jvm,
            self.args,
            lwjgl2,
            self.vulkan.native != android_vulkan::Route::OpenGl,
        )?)?;
        file.flush()?;

        let id = NEXT_GAME.fetch_add(1, Ordering::Relaxed);
        let (send, receive) = mpsc::channel();
        {
            let mut active = GAME.lock().unwrap_or_else(|error| error.into_inner());
            ensure!(active.is_none(), tr!("请先关闭正在运行的 Android 游戏。"));
            *active = Some((id, send));
        }
        let _session = Session;
        let path = path_text(file.path())?;
        crate::android::start_game(
            id,
            &path,
            &path_text(ready.path())?,
            &path_text(self.directory)?,
            self.options,
        )
        .context(tr!("无法打开 Android 游戏窗口。"))?;
        let report_graphics = || {
            // The launch log is recreated for this attempt. Bound both I/O and
            // allocations even when a mod has produced a very large log.
            if let Ok(mut log) = File::open(self.log) {
                use std::io::{Seek, SeekFrom};
                let mut bytes = Vec::new();
                let _ = (&mut log).take(1024 * 1024).read_to_end(&mut bytes);

                if let Ok(size) = log.metadata().map(|m| m.len())
                    && size > bytes.len() as u64
                {
                    let offset = size.saturating_sub(128 * 1024).max(bytes.len() as u64);
                    if offset > bytes.len() as u64 {
                        bytes.push(b'\n');
                    }

                    if log.seek(SeekFrom::Start(offset)).is_ok() {
                        let _ = log.take(128 * 1024).read_to_end(&mut bytes);
                    }
                }

                report(Event::GraphicsRuntime(
                    super::android_vulkan::runtime_details(self.vulkan.primary(), &bytes),
                ));
            }
        };
        report(Event::ProcessSpawned);
        let (result, started) = loop {
            let exit = match receive.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok(code) => Some(code),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(error) => return Err(error.into()),
            };

            // A short-lived game can signal its first frame and exit within one poll.
            if ready.as_file().metadata()?.len() != 0 {
                if exit.is_none() {
                    report_graphics();
                }
                report(Event::Started);
                let result = match exit {
                    Some(code) => code,
                    None => receive.recv()?,
                };

                break (result, true);
            }

            if let Some(code) = exit {
                break (code, false);
            }
        };
        report_graphics();

        if result == -1 {
            ensure!(started, tr!("Minecraft 在提交首帧前退出。"));
            return Ok(()); // Activity.RESULT_OK
        }

        if result == 2 {
            bail!(tr!("无法打开 Android 游戏窗口。"));
        }

        if result == 0 {
            // Activity.RESULT_CANCELED also arrives when the game process dies.
            let mut bytes = [0; size_of::<i32>()];
            if exit_status.as_file_mut().read_exact(&mut bytes).is_ok() {
                let code = i32::from_ne_bytes(bytes);
                if code == 0 {
                    ensure!(started, tr!("Minecraft 在提交首帧前退出。"));
                    return Ok(());
                }

                bail!(tr_format!(
                    "Android 游戏异常退出（状态码 {code}）。请查看启动日志。",
                    code = code
                ));
            }
        }

        bail!(tr!("Android 游戏异常退出。请查看启动日志。"));
    }
}

struct Session;

impl Drop for Session {
    fn drop(&mut self) {
        *GAME.lock().unwrap_or_else(|error| error.into_inner()) = None;
    }
}

pub fn game_result(id: i64, code: i32) {
    if let Some((_, sender)) = GAME
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .filter(|(active, _)| *active == id)
    {
        let _ = sender.send(code);
    }
}
