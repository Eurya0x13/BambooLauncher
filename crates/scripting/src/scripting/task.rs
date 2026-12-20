use std::{cell::RefCell, rc::Rc};

use mlua::{AnyUserData, Lua, UserData, UserDataFields, UserDataMethods, Value};

use crate::minecraft::Job;

pub(super) fn bind<T: Send + 'static>(
    lua: &Lua,
    job: Job<T>,
    export: fn(&Lua, Rc<T>) -> mlua::Result<Value>,
) -> mlua::Result<AnyUserData> {
    let transfer = Rc::new(RefCell::new(Transfer {
        job,
        state: State::Running,
        result: None,
    }));
    let source = transfer.clone();
    let progress = lua.create_userdata(ReadBinding(move || {
        source
            .borrow()
            .job
            .progress()
            .fraction()
            .map(|fraction| fraction.clamp(0., 1.))
    }))?;

    lua.create_userdata(Task {
        transfer,
        progress,
        export,
    })
}

struct ReadBinding<F>(F);

impl<T: mlua::IntoLua + 'static, F: Fn() -> T + 'static> UserData for ReadBinding<F> {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("get", |_, binding, ()| Ok((binding.0)()));
    }
}

struct Task<T> {
    transfer: Rc<RefCell<Transfer<T>>>,
    progress: AnyUserData,
    export: fn(&Lua, Rc<T>) -> mlua::Result<Value>,
}

impl<T: Send + 'static> UserData for Task<T> {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("progress", |_, task| Ok(task.progress.clone()));
        fields.add_field_method_get("bytes", |_, task| {
            Ok(task.transfer.borrow().job.progress().bytes)
        });
        fields.add_field_method_get("total_bytes", |_, task| {
            let bytes = task.transfer.borrow().job.progress().total_bytes;
            Ok((bytes > 0).then_some(bytes))
        });
        fields.add_field_method_get("state", |_, task| {
            let mut transfer = task.transfer.borrow_mut();
            transfer.poll();
            Ok(transfer.state.label())
        });
        fields.add_field_method_get("result", |lua, task| {
            let mut transfer = task.transfer.borrow_mut();
            transfer.poll();

            match &transfer.result {
                Some(Ok(result)) => (task.export)(lua, result.clone()),
                _ => Ok(Value::Nil),
            }
        });
        fields.add_field_method_get("error", |_, task| {
            let mut transfer = task.transfer.borrow_mut();
            transfer.poll();

            Ok(transfer
                .result
                .as_ref()
                .and_then(|result| result.as_ref().err().cloned()))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("snapshot", |lua, task, ()| {
            super::encode(lua, &task.transfer.borrow().job.progress())
        });

        for (name, from, to) in [
            ("pause", State::Running, State::Paused),
            ("resume", State::Paused, State::Running),
        ] {
            methods.add_method(name, move |_, task, ()| {
                let mut transfer = task.transfer.borrow_mut();
                transfer.poll();
                let changed = transfer.state == from;
                if changed {
                    transfer.job.set_paused(to == State::Paused);
                    transfer.state = to;
                }

                Ok(changed)
            });
        }

        methods.add_method("cancel", |_, task, ()| {
            let mut transfer = task.transfer.borrow_mut();
            transfer.poll();
            let changed = matches!(transfer.state, State::Paused | State::Running);
            if changed {
                transfer.job.cancel();
                transfer.state = State::Cancelling;
            }

            Ok(changed)
        });
        methods.add_method("wait", |lua, task, ()| {
            let mut transfer = task.transfer.borrow_mut();
            transfer.poll();

            if transfer.state == State::Paused {
                return Err(mlua::Error::runtime(
                    "Resume a paused download before waiting",
                ));
            }

            if transfer.result.is_none() {
                let result = transfer.job.wait_result();
                transfer.finish(result);
            }

            match transfer.result.as_ref().expect("download finished") {
                Ok(result) => (task.export)(lua, result.clone()),
                Err(error) => Err(mlua::Error::runtime(error)),
            }
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Running,
    Paused,
    Cancelling,
    Completed,
    Cancelled,
    Failed,
}

impl State {
    fn label(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Cancelling => "cancelling",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }
}

struct Transfer<T> {
    job: Job<T>,
    state: State,
    result: Option<Result<Rc<T>, String>>,
}

impl<T: Send + 'static> Transfer<T> {
    fn poll(&mut self) {
        if self.result.is_none()
            && let Some(result) = self.job.result()
        {
            self.finish(result);
        }
    }

    fn finish(&mut self, result: anyhow::Result<T>) {
        self.state = match &result {
            Ok(_) => State::Completed,
            Err(_) if self.state == State::Cancelling => State::Cancelled,
            Err(_) => State::Failed,
        };
        self.result = Some(result.map(Rc::new).map_err(|error| format!("{error:#}")));
    }
}
