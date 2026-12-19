use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError},
};

use crate::minecraft::launch::{self, Event, LaunchControl};
use mlua::{Lua, Table, UserData, UserDataMethods, Value};

use super::{Module, decode, encode, native_error};

pub(super) fn register(lua: &Lua) -> mlua::Result<()> {
    Module::preload(lua, "bamboo.launch", |module| {
        #[cfg(not(target_os = "android"))]
        module.query("host_options", |()| Ok(launch::HostOptions::read()))?;
        #[cfg(target_os = "linux")]
        module.request("vulkan_drivers", |paths: Vec<PathBuf>| {
            Ok(launch::vulkan::menu_drivers(&paths))
        })?;
        #[cfg(not(target_os = "android"))]
        module.query("check_game_idle", |path: String| {
            crate::minecraft::game_directory::check_game_processes(PathBuf::from(path).as_path())
        })?;
        module.data("log_path", |path: String| {
            Ok(launch::log_path(PathBuf::from(path).as_path()))
        })?;

        module.function("start", |lua, request: Value| {
            let (control, events) = launch::start(decode(lua, request)?).map_err(native_error)?;
            lua.create_userdata(Launch { control, events })
        })
    })
}

struct Launch {
    control: LaunchControl,
    events: Receiver<Event>,
}

impl UserData for Launch {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("cancel", |_, launch, ()| Ok(launch.control.cancel()));
        methods.add_method("loader_processor", |_, launch, ()| {
            Ok(launch.control.loader_processor())
        });
        methods.add_method("java_progress", |lua, launch, ()| {
            encode(lua, &launch.control.java_progress())
        });
        methods.add_method("next_event", |lua, launch, ()| {
            match launch.events.try_recv() {
                Ok(event) => view(lua, event).map(Some),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => Ok(None),
            }
        });
    }
}

fn view(lua: &Lua, event: Event) -> mlua::Result<Table> {
    let data = lua.create_table()?;
    let kind = match event {
        Event::PhaseStarted(phase) => {
            data.raw_set("phase", encode(lua, &phase)?)?;
            "phase_started"
        }
        Event::PhaseFinished(phase, detail) => {
            data.raw_set("phase", encode(lua, &phase)?)?;
            data.raw_set("detail", detail)?;
            "phase_finished"
        }
        Event::PhaseSkipped(phase, detail) => {
            data.raw_set("phase", encode(lua, &phase)?)?;
            data.raw_set("detail", detail)?;
            "phase_skipped"
        }
        Event::GraphicsDiagnostics(lines) => {
            data.raw_set("lines", encode(lua, &lines)?)?;
            "graphics_diagnostics"
        }
        Event::GraphicsRuntime(lines) => {
            data.raw_set("lines", encode(lua, &lines)?)?;
            "graphics_runtime"
        }
        Event::FilesChecked { count, total, file } => {
            data.raw_set("count", count)?;
            data.raw_set("total", total)?;
            data.raw_set("file", file)?;
            "files_checked"
        }
        Event::RepairStarted { file, total } => {
            data.raw_set("file", file)?;
            data.raw_set("total", total)?;
            "repair_started"
        }
        Event::RepairBytes(bytes) => {
            data.raw_set("bytes", bytes)?;
            "repair_bytes"
        }
        Event::RepairVerifying => "repair_verifying",
        Event::RepairFinished => "repair_finished",
        Event::LoaderRepairStarted(file) => {
            data.raw_set("file", file)?;
            "loader_repair_started"
        }
        Event::LoaderRepairFinished => "loader_repair_finished",
        Event::BeforeCommand => "before_command",
        Event::AfterCommand => "after_command",
        Event::ProcessSpawned => "process_spawned",
        Event::Started => "started",
        Event::Warning(message) => {
            data.raw_set("message", message)?;
            "warning"
        }
        Event::Cancelled => "cancelled",
        Event::Finished(result) => {
            data.raw_set("success", result.is_ok())?;

            if let Err(error) = result {
                data.raw_set("error", format!("{error:#}"))?;
            }

            "finished"
        }
    };
    data.raw_set("kind", kind)?;
    Ok(data)
}
