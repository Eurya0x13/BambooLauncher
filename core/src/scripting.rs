mod basic;
mod downloader;
mod installation;
mod launch;
mod module;
mod services;
mod task;
pub use bamboo_controls::touch_layout;

use module::{Module, decode, encode, native_error};

use std::path::PathBuf;

use mlua::{FromLuaMulti, Function, Lua, LuaOptions, StdLib, Table, Value, chunk::ChunkMode};

use crate::minecraft::artifact_download::Downloader;

/// Makes `require("bamboo.downloader")` available to a Lua host with the package library.
pub fn register_downloader(lua: &Lua, directory: PathBuf) -> mlua::Result<()> {
    downloader::register(lua, Downloader::new(directory))
}

/// Adds the Core modules to a caller-owned Lua state.
pub fn register_core_modules(lua: &Lua, root: PathBuf) -> mlua::Result<()> {
    register_downloader(lua, root.join("lua-downloads"))?;
    basic::register(lua, root.clone())?;
    basic::minecraft(lua, root.clone())?;
    services::java(lua, root.clone())?;
    services::resources(lua)?;
    installation::register(lua, root.clone())?;
    installation::packs(lua, root)?;
    installation::migration(lua)?;

    launch::register(lua)
}

/// A Lua 5.5.1 state for explicitly invoked launcher scripts.
pub struct LuaRuntime {
    lua: Lua,
}

impl LuaRuntime {
    pub fn new() -> mlua::Result<Self> {
        Self::with_libraries(StdLib::NONE)
    }

    /// Provides the native downloader module using the destination directory chosen by the host.
    pub fn with_downloader(directory: PathBuf) -> mlua::Result<Self> {
        Self::with_native_downloader(Downloader::new(directory))
    }

    pub fn with_core_modules(root: PathBuf) -> mlua::Result<Self> {
        Self::with_host_modules(root, |_| Ok(()))
    }

    /// Registers additional native modules in the same environment as Core.
    pub fn with_host_modules(
        root: PathBuf,
        register: impl FnOnce(&Lua) -> mlua::Result<()>,
    ) -> mlua::Result<Self> {
        Self::with_package(|lua| {
            register_core_modules(lua, root)?;
            register(lua)
        })
    }

    fn with_native_downloader(downloader: Downloader) -> mlua::Result<Self> {
        Self::with_package(|lua| downloader::register(lua, downloader))
    }

    fn with_package(register: impl FnOnce(&Lua) -> mlua::Result<()>) -> mlua::Result<Self> {
        let runtime = Self::with_libraries(StdLib::PACKAGE)?;
        let globals = runtime.lua.globals();
        let package: Table = globals.raw_get("package")?;
        let searchers: Table = package.raw_get("searchers")?;
        let preload: Function = searchers.raw_get(1)?;

        package.raw_set("searchers", runtime.lua.create_sequence_from([preload])?)?;
        globals.raw_set("package", Value::Nil)?;
        register(&runtime.lua)?;

        Ok(runtime)
    }

    fn with_libraries(extra: StdLib) -> mlua::Result<Self> {
        let libraries = StdLib::COROUTINE
            | StdLib::TABLE
            | StdLib::STRING
            | StdLib::MATH
            | StdLib::UTF8
            | extra;
        let lua = Lua::new_with(libraries, LuaOptions::default())?;
        let globals = lua.globals();

        for loader in ["load", "loadfile", "dofile"] {
            globals.raw_set(loader, Value::Nil)?;
        }

        Ok(Self { lua })
    }

    /// Executes a named source chunk synchronously, with no arguments, and converts its returns.
    pub fn run<T: FromLuaMulti>(&self, name: &str, source: &[u8]) -> mlua::Result<T> {
        self.lua
            .load(source)
            .set_name(name)
            .set_mode(ChunkMode::Text)
            .call(())
    }
}

#[cfg(test)]
#[path = "../../test/core/scripting.rs"]
mod tests;
