use mlua::{Lua, Table, Value};

use crate::minecraft::artifact_download::Downloader;

use super::{Module, decode, native_error, task};

pub(super) fn register(lua: &Lua, downloader: Downloader) -> mlua::Result<()> {
    Module::preload(lua, "bamboo.downloader", move |module| {
        let downloader = downloader.clone();

        module.function("download", move |lua, request: Table| {
            let job = downloader
                .download(decode(lua, Value::Table(request))?)
                .map_err(native_error)?;

            task::bind(lua, job, |lua, path| {
                Ok(Value::String(
                    lua.create_string(path.to_string_lossy().as_bytes())?,
                ))
            })
        })
    })
}
