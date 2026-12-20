use std::{cell::RefCell, rc::Rc};

use mlua::{
    Error, FromLua, IntoLua, Lua, ObjectLike as _, Result, UserData, UserDataMethods, Value,
};

#[derive(Clone)]
pub(super) enum Scalar {
    Nil,
    Boolean(bool),
    Integer(i64),
    Number(f64),
    Text(String),
}

impl FromLua for Scalar {
    fn from_lua(value: Value, _: &Lua) -> Result<Self> {
        match value {
            Value::Nil => Ok(Self::Nil),
            Value::Boolean(value) => Ok(Self::Boolean(value)),
            Value::Integer(value) => Ok(Self::Integer(value)),
            Value::Number(value) if value.is_finite() => Ok(Self::Number(value)),
            Value::String(value) => Ok(Self::Text(value.to_str()?.to_owned())),
            _ => Err(Error::runtime(
                "expected nil, boolean, finite number, or UTF-8 string",
            )),
        }
    }
}

impl IntoLua for Scalar {
    fn into_lua(self, lua: &Lua) -> Result<Value> {
        match self {
            Self::Nil => Ok(Value::Nil),
            Self::Boolean(value) => Ok(Value::Boolean(value)),
            Self::Integer(value) => Ok(Value::Integer(value)),
            Self::Number(value) => Ok(Value::Number(value)),
            Self::Text(value) => value.into_lua(lua),
        }
    }
}

impl Scalar {
    pub(super) fn text(self) -> Result<String> {
        match self {
            Self::Text(value) => Ok(value),
            _ => Err(Error::runtime("expected text")),
        }
    }

    pub(super) fn boolean(self) -> Result<bool> {
        match self {
            Self::Boolean(value) => Ok(value),
            _ => Err(Error::runtime("expected a boolean")),
        }
    }

    pub(super) fn optional_text(self) -> Result<Option<String>> {
        match self {
            Self::Nil => Ok(None),
            other => other.text().map(Some),
        }
    }

    pub(super) fn number(self) -> Result<f64> {
        match self {
            Self::Integer(value) => Ok(value as f64),
            Self::Number(value) => Ok(value),
            _ => Err(Error::runtime("expected a number")),
        }
    }

    pub(super) fn fraction(self) -> Result<Option<f32>> {
        match self {
            Self::Nil => Ok(None),
            Self::Integer(value) => Ok(Some(value.clamp(0, 1) as f32)),
            Self::Number(value) => Ok(Some(value.clamp(0., 1.) as f32)),
            _ => Err(Error::runtime("expected a progress fraction or nil")),
        }
    }
}

#[derive(Clone)]
pub(super) struct State(Rc<RefCell<Scalar>>);

impl State {
    pub(super) fn new(value: Scalar) -> Self {
        Self(Rc::new(RefCell::new(value)))
    }

    pub(super) fn from_value(lua: &Lua, value: Value, default: Scalar) -> Result<Self> {
        match value {
            Value::Nil => Ok(Self::new(default)),
            Value::UserData(ref data) if data.is::<Self>() => Ok(data.borrow::<Self>()?.clone()),
            _ => Ok(Self::new(Scalar::from_lua(value, lua)?)),
        }
    }

    pub(super) fn get(&self) -> Scalar {
        self.0.borrow().clone()
    }

    pub(super) fn set(&self, value: Scalar) {
        *self.0.borrow_mut() = value;
    }
}

impl UserData for State {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("get", |_, state, ()| Ok(state.get()));
        methods.add_method("set", |_, state, value| {
            state.set(value);
            Ok(())
        });
    }
}

#[derive(Clone)]
pub(super) struct Binding<T> {
    source: Option<Value>,
    pub(super) value: T,
    decode: fn(Scalar) -> Result<T>,
}

impl<T: PartialEq> Binding<T> {
    pub(super) fn new(lua: &Lua, value: Value, decode: fn(Scalar) -> Result<T>) -> Result<Self> {
        let (source, current) = match value {
            Value::Function(_) | Value::UserData(_) => {
                let current = read(&value)?;
                (Some(value), current)
            }
            _ => (None, Scalar::from_lua(value, lua)?),
        };

        Ok(Self {
            source,
            value: decode(current)?,
            decode,
        })
    }

    pub(super) fn refresh(&mut self) -> Result<bool> {
        let Some(source) = &self.source else {
            return Ok(false);
        };

        let next = (self.decode)(read(source)?)?;
        let changed = self.value != next;

        self.value = next;

        Ok(changed)
    }

    pub(super) fn needs_polling(&self) -> bool {
        match &self.source {
            Some(Value::UserData(data)) => !data.is::<State>(),
            Some(Value::Function(_)) => true,
            _ => false,
        }
    }
}

fn read(source: &Value) -> Result<Scalar> {
    match source {
        Value::Function(function) => function.call(()),
        Value::UserData(data) if data.is::<State>() => Ok(data.borrow::<State>()?.get()),
        Value::UserData(data) => data.call_method("get", ()),
        _ => unreachable!("only dynamic values are kept as binding sources"),
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/lua_ui/binding.rs"]
mod tests;
