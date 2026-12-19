//! File edges of an installation. The asset index discovers assets, and the
//! loader discovers libraries. A processor can only read the client, mappings
//! and library paths published by these producers. Pack files live under a
//! different root. The final join, not a processor, owns profile publication.
use super::{Control, FileSpec, Stage, transfer};
use anyhow::Result;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct Inputs {
    pending: HashMap<PathBuf, Input>,
}

#[derive(Default)]
struct Input {
    // The same library can also be supplied by the platform compatibility set.
    producers: usize,
    // Ordinary completions should not wake unrelated subscribers.
    waiting: bool,
}

pub(super) fn supplies_processor(stage: Option<Stage>) -> bool {
    matches!(
        stage,
        Some(Stage::Client | Stage::Libraries | Stage::Loader)
    )
}

impl Inputs {
    pub(super) fn register<'a>(&mut self, files: impl Iterator<Item = &'a FileSpec>) {
        for file in files {
            self.pending.entry(file.path.clone()).or_default().producers += 1;
        }
    }

    pub(super) fn published(&mut self, path: &Path) -> bool {
        let Some(input) = self.pending.get_mut(path) else {
            return false;
        };

        input.producers -= 1;

        if input.producers != 0 {
            return false;
        }

        self.pending.remove(path).is_some_and(|input| input.waiting)
    }
}

// Called by the synchronous processor at its actual point of consumption.
// An existing file on disk might still be awaiting verification or repair.
// Embedded inputs and launch-time repairs have no outstanding download edge.
pub(in crate::minecraft) fn require(control: &Control, relative: &Path) -> Result<()> {
    // Subscribe before checking the state so a concurrent cancellation or
    // publication cannot be lost between the decision and the wait.
    let mut changes = control.changed.subscribe();
    loop {
        control.checkpoint()?;
        let mut state = control.progress.lock().unwrap();
        let input = state
            .inventory
            .as_mut()
            .and_then(|inventory| inventory.inputs.as_mut())
            .and_then(|inputs| inputs.pending.get_mut(relative));

        let Some(input) = input else {
            return control.check_cancelled();
        };

        input.waiting = true;
        drop(state);
        transfer::run(async {
            changes.changed().await?;
            Ok(())
        })?;
    }
}
