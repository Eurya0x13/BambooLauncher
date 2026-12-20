use std::rc::Rc;

use mlua::{FromLuaMulti, IntoLuaMulti, Lua, LuaSerdeExt, Table, Value, serde::ser::Options};
use serde::{Serialize, de::DeserializeOwned};

use crate::minecraft::Job;

use super::task;

pub(super) fn native_error(error: anyhow::Error) -> mlua::Error {
    mlua::Error::runtime(format!("{error:#}"))
}

pub(super) fn decode<T: DeserializeOwned>(lua: &Lua, value: Value) -> mlua::Result<T> {
    lua.from_value(value)
}

pub(super) fn encode(lua: &Lua, value: &impl Serialize) -> mlua::Result<Value> {
    lua.to_value_with(
        value,
        Options::new()
            .serialize_none_to_null(false)
            .serialize_unit_to_null(false),
    )
}

pub(super) fn background<T: Serialize + Send + 'static>(
    lua: &Lua,
    name: &str,
    run: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> mlua::Result<mlua::AnyUserData> {
    task::bind(
        lua,
        Job::background(name, run).map_err(native_error)?,
        |lua, result: Rc<T>| encode(lua, result.as_ref()),
    )
}

pub(super) struct Module<'a> {
    lua: &'a Lua,
    table: Table,
}

impl Module<'_> {
    pub(super) fn preload(
        lua: &Lua,
        name: &'static str,
        register: impl Fn(&Module<'_>) -> mlua::Result<()> + 'static,
    ) -> mlua::Result<()> {
        let loader = lua.create_function(move |lua, ()| {
            let module = Module {
                lua,
                table: lua.create_table()?,
            };
            register(&module)?;
            Ok(module.table)
        })?;
        lua.preload_module(name, loader)
    }

    pub(super) fn value(&self, name: &str, value: &impl Serialize) -> mlua::Result<()> {
        self.table.raw_set(name, encode(self.lua, value)?)
    }

    pub(super) fn function<A: FromLuaMulti, R: IntoLuaMulti>(
        &self,
        name: &str,
        call: impl Fn(&Lua, A) -> mlua::Result<R> + 'static,
    ) -> mlua::Result<()> {
        self.table.raw_set(name, self.lua.create_function(call)?)
    }

    pub(super) fn data<A: FromLuaMulti, T: Serialize>(
        &self,
        name: &str,
        call: impl Fn(A) -> anyhow::Result<T> + 'static,
    ) -> mlua::Result<()> {
        self.function(name, move |lua, args| {
            encode(lua, &call(args).map_err(native_error)?)
        })
    }

    pub(super) fn query<A, T>(
        &self,
        name: &'static str,
        call: impl Fn(A) -> anyhow::Result<T> + Copy + Send + 'static,
    ) -> mlua::Result<()>
    where
        A: FromLuaMulti + Send + 'static,
        T: Serialize + Send + 'static,
    {
        self.function(name, move |lua, args| {
            background(lua, name, move || call(args))
        })
    }

    pub(super) fn request<A, T>(
        &self,
        name: &'static str,
        call: impl Fn(A) -> anyhow::Result<T> + Copy + Send + 'static,
    ) -> mlua::Result<()>
    where
        A: DeserializeOwned + Send + 'static,
        T: Serialize + Send + 'static,
    {
        self.function(name, move |lua, request: Value| {
            let request = decode(lua, request)?;
            background(lua, name, move || call(request))
        })
    }
}
