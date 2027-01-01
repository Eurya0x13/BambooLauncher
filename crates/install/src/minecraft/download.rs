mod graph;
pub use graph::require;

use std::{
    borrow::Cow,
    fs::{self, File},
    io::BufReader,
    path::Path,
    time::Duration,
};

use anyhow::{Context as _, Result};
use futures_util::{Stream, StreamExt as _, TryStreamExt as _, stream};

use super::{Control, FileSpec, Progress, Stage, asset_files, files, transfer};

pub struct Group<'a> {
    pub root: &'a Path,
    pub stage: Stage,
    pub files: &'a [FileSpec],
}

struct Batch<'a> {
    root: &'a Path,
    stage: Option<Stage>,
    specs: Vec<FileSpec>,
}

fn batches<'a>(
    root: &'a Path,
    stage: Option<Stage>,
    specs: &[FileSpec],
) -> impl Iterator<Item = Batch<'a>> {
    split_batches(root, stage, specs.iter(), FileSpec::clone)
}

fn owned_batches(
    root: &Path,
    stage: Option<Stage>,
    specs: Vec<FileSpec>,
) -> impl Iterator<Item = Batch<'_>> {
    split_batches(root, stage, specs.into_iter(), std::convert::identity)
}

fn split_batches<'a, I: Iterator + AsRef<[FileSpec]>>(
    root: &'a Path,
    stage: Option<Stage>,
    mut specs: I,
    mut into_spec: impl FnMut(I::Item) -> FileSpec,
) -> impl Iterator<Item = Batch<'a>> {
    const MAX_FILES: usize = 64;
    const MAX_BYTES: u64 = 8 * 1024 * 1024;

    std::iter::from_fn(move || {
        let mut bytes = 0;
        let mut count = 0;

        for spec in specs.as_ref().iter().take(MAX_FILES) {
            let cost = spec.size.unwrap_or(MAX_BYTES).min(MAX_BYTES);
            if count > 0 && bytes + cost > MAX_BYTES {
                break;
            }

            bytes += cost;
            count += 1;
        }

        if count == 0 {
            return None;
        }

        Some(Batch {
            root,
            stage,
            specs: specs.by_ref().take(count).map(&mut into_spec).collect(),
        })
    })
}

pub fn batch(root: &Path, control: &Control, specs: &[FileSpec]) -> Result<()> {
    transfer::run(fetch(
        control,
        stream::iter(batches(root, None, specs).map(Ok)),
        true,
    ))
}

pub fn repair_batch<'a>(
    root: &Path,
    parent: &Control,
    stage: Stage,
    specs: impl Into<Cow<'a, [FileSpec]>>,
    integrity: bool,
    mut report: impl FnMut(Progress),
) -> Result<()> {
    // A transfer failure cancels the other downloads in its batch. Keep that
    // cancellation distinct from the user's launch cancellation.
    let control = Control {
        mirror: parent.mirror.clone(),
        ..Control::default()
    };
    control.stage(stage, None);

    transfer::run(async {
        let mut changes = parent.changed.subscribe();
        parent.ready().await?;
        let input = match specs.into() {
            Cow::Borrowed(files) => stream::iter(batches(root, None, files)).left_stream(),
            Cow::Owned(files) => stream::iter(owned_batches(root, None, files)).right_stream(),
        };
        let work = fetch(&control, input.map(Ok), integrity);
        tokio::pin!(work);
        let mut updates = tokio::time::interval(Duration::from_millis(100));
        updates.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            if parent.check_cancelled().is_err() {
                control.cancel();
            }

            tokio::select! {
                result = &mut work => {
                    parent.check_cancelled()?;
                    report(control.snapshot());
                    return result;
                }
                _ = updates.tick() => report(control.snapshot()),
                change = changes.changed() => change?,
            }
        }
    })
}

pub(super) struct Inventory {
    files: usize,
    bytes: u64,
    known: bool,
    pending: usize,
    runtime: Option<Option<u64>>,
    inputs: Option<graph::Inputs>,
    failure: Option<anyhow::Error>,
}

impl Inventory {
    fn add<'a>(&mut self, files: impl Iterator<Item = &'a FileSpec>) -> Result<()> {
        (self.files, self.bytes, self.known) = totals(files, (self.files, self.bytes, self.known))?;
        Ok(())
    }

    fn totals(&self) -> (usize, u64) {
        if self.pending != 0 {
            return (0, 0);
        }

        let files = self.files + usize::from(self.runtime.is_some());
        let bytes = if !self.known || self.runtime.is_some_and(|size| size.is_none()) {
            0
        } else {
            self.bytes
                .saturating_add(self.runtime.flatten().unwrap_or(0))
        };

        (files, bytes)
    }
}

fn update_totals(state: &mut super::ProgressState) {
    if let Some(inventory) = &state.inventory {
        (state.completed.total_files, state.completed.total_bytes) = inventory.totals();
    }
}

#[cfg(not(target_os = "android"))]
pub fn runtime_size(control: &Control, size: Option<u64>) -> bool {
    let mut state = control.progress.lock().unwrap();
    let Some(inventory) = &mut state.inventory else {
        return false;
    };

    inventory.runtime = Some(size);
    update_totals(&mut state);
    true
}

#[cfg(not(target_os = "android"))]
pub fn runtime_ready(control: &Control) {
    let mut state = control.progress.lock().unwrap();
    if let Some(inventory) = &mut state.inventory {
        inventory.pending -= 1;
        update_totals(&mut state);
    }

    drop(state);
    control.phase_finished(Stage::JavaCheck);
}

pub struct Dependencies<'a> {
    root: &'a Path,
    control: &'a Control,
    sender: tokio::sync::mpsc::UnboundedSender<Batch<'a>>,
}

impl Dependencies<'_> {
    pub fn discovered(self, libraries: &[FileSpec], loader: &[FileSpec]) -> Result<()> {
        {
            let mut state = self.control.progress.lock().unwrap();
            let inventory = state.inventory.as_mut().expect("active install inventory");
            inventory.add(libraries.iter().chain(loader))?;

            if let Some(inputs) = &mut inventory.inputs {
                inputs.register(libraries.iter().chain(loader));
            }

            inventory.pending -= 1;

            for (stage, count) in [
                (Stage::Libraries, libraries.len()),
                (Stage::Loader, loader.len()),
            ] {
                if count == 0 {
                    state.pending.remove(&stage);
                } else {
                    state.pending.insert(stage, count);
                }
            }

            state.complete_phase(Some(Stage::Metadata), 1);
            update_totals(&mut state);
        }
        self.control.wake();

        // Put loader tools ahead of ordinary runtime libraries in the ready queue.
        for (stage, files) in [(Stage::Loader, loader), (Stage::Libraries, libraries)] {
            for batch in batches(self.root, Some(stage), files) {
                self.sender.send(batch).ok().context("实例下载已结束")?;
            }
        }

        Ok(())
    }
}

// Report the first preparation failure before joining a sibling which may
// itself be blocked on network I/O. Cancellation errors must not hide the cause.
pub fn prepare_step<T>(control: &Control, work: impl FnOnce() -> Result<T>) -> Result<T> {
    let result = work();
    if let Err(error) = result {
        let mut state = control.progress.lock().unwrap();
        if let Some(inventory) = &mut state.inventory
            && inventory.failure.is_none()
            && control.check_cancelled().is_ok()
        {
            inventory.failure = Some(error);
            drop(state);
            control.cancel();
            anyhow::bail!(tr!("已取消下载"));
        }

        return Err(error);
    }

    result
}

pub fn install<T: Send>(
    root: &Path,
    index: &FileSpec,
    groups: &[Group<'_>],
    has_loader: bool,
    has_processors: bool,
    control: &Control,
    prepare: impl FnOnce(Dependencies<'_>) -> Result<T> + Send,
) -> Result<T> {
    {
        let mut state = control.progress.lock().unwrap();
        let mut inventory = Inventory {
            files: state.completed.files,
            bytes: state.completed.bytes,
            known: true,
            pending: 1 + usize::from(has_loader) + usize::from(cfg!(not(target_os = "android"))),
            runtime: None,
            inputs: has_processors.then(graph::Inputs::default),
            failure: None,
        };
        inventory.add(groups.iter().flat_map(|group| group.files))?;

        if let Some(inputs) = &mut inventory.inputs {
            inputs.register(
                groups
                    .iter()
                    .filter(|group| graph::supplies_processor(Some(group.stage)))
                    .flat_map(|group| group.files),
            );
        }

        state.inventory = Some(inventory);
        update_totals(&mut state);

        for group in groups {
            if !group.files.is_empty() {
                *state.pending.entry(group.stage).or_default() += group.files.len();
            }
        }

        state
            .pending
            .insert(Stage::Metadata, 1 + usize::from(has_loader));

        if has_loader {
            state.pending.insert(Stage::Libraries, 1);
            state.pending.insert(Stage::Loader, 1);
        }

        if has_processors {
            state.pending.insert(Stage::Processors, 1);
        }

        #[cfg(not(target_os = "android"))]
        state.pending.insert(Stage::JavaCheck, 1);
        state.completed.file = Some(index.label.clone());
    }

    let result = std::thread::scope(|scope| {
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let prepared = scope.spawn(move || {
            prepare_step(control, || {
                prepare(Dependencies {
                    root,
                    control,
                    sender,
                })
            })
        });
        let downloads = transfer::run(async {
            let ready = stream::iter(
                groups
                    .iter()
                    .flat_map(|group| batches(group.root, Some(group.stage), group.files).map(Ok)),
            );
            let later = stream::poll_fn(|cx| receiver.poll_recv(cx)).map(Ok);
            let assets = stream::once(async {
                index.fetch_metadata(root, control).await?;
                let index = root.join(&index.path);
                let assets = transfer::disk(move || {
                    let parsed = serde_json::from_reader(BufReader::new(File::open(index)?))
                        .context("解析 Minecraft 资源索引")?;
                    asset_files(&parsed)
                })
                .await?;
                {
                    let mut state = control.progress.lock().unwrap();
                    let inventory = state.inventory.as_mut().expect("active install inventory");
                    inventory.add(assets.iter())?;
                    inventory.pending -= 1;

                    if !assets.is_empty() {
                        state.pending.insert(Stage::Assets, assets.len());
                    }

                    state.completed.file = None;
                    state.complete_phase(Some(Stage::Metadata), 1);
                    update_totals(&mut state);
                }
                control.wake();

                let batches = owned_batches(root, Some(Stage::Assets), assets);
                Ok::<_, anyhow::Error>(stream::iter(batches.map(Ok)))
            })
            .try_flatten();

            fetch(
                control,
                stream::select(stream::select(assets, later), ready),
                true,
            )
            .await
        });

        if downloads.is_err() {
            control.cancel();
        }

        let prepared = prepared.join().expect("instance preparation worker");

        downloads.and(prepared)
    });
    let inventory = control
        .progress
        .lock()
        .unwrap()
        .inventory
        .take()
        .expect("active install inventory");

    match inventory.failure {
        Some(cause) => Err(cause),
        None => result,
    }
}

fn totals<'a>(
    mut specs: impl Iterator<Item = &'a FileSpec>,
    base: (usize, u64, bool),
) -> Result<(usize, u64, bool)> {
    specs.try_fold(base, |(count, bytes, known), spec| {
        Ok((
            count + 1,
            bytes
                .checked_add(spec.size.unwrap_or_default())
                .context("下载文件总量过大")?,
            known && spec.size.is_some(),
        ))
    })
}

async fn fetch<'a>(
    control: &Control,
    batches: impl Stream<Item = Result<Batch<'a>>>,
    integrity: bool,
) -> Result<()> {
    let track_inputs = control
        .progress
        .lock()
        .unwrap()
        .inventory
        .as_ref()
        .is_some_and(|inventory| inventory.inputs.is_some());
    let persistent = control.download_cache.is_some();

    let checks = if persistent {
        transfer::BASE_CACHE_LIMIT
    } else {
        *transfer::CACHE_CHECK_LIMIT
    };

    let scanned = batches
        .map(|batch| async {
            control.ready().await?;
            let Batch { root, stage, specs } = batch?;
            let path = root.to_owned();
            let local = Control {
                transport: control.disk_control(),
                ..Control::default()
            };
            let checking = transfer::trace::now();
            let (hits, bytes, misses, published) = transfer::check_cache(move || {
                let mut published = Vec::new();
                let mut misses = Vec::new();
                let mut hits = 0;
                let mut bytes = 0;
                let reuse_on_hit = integrity && persistent && specs.len() > 1;
                let mut buffer =
                    (integrity && !persistent).then(|| Box::new([0; files::BUFFER_SIZE]));

                for spec in specs {
                    local.check_cancelled()?;
                    let path = path.join(&spec.path);
                    let cached = if integrity {
                        spec.cached_with_buffer(&path, &local, buffer.as_deref_mut())
                            .with_context(|| format!("检查 {}", spec.label))?
                    } else {
                        fs::metadata(path)
                            .ok()
                            .filter(|file| file.is_file() && spec.size == Some(file.len()))
                            .map(|file| file.len())
                    };

                    match cached {
                        Some(size) => {
                            // Cold installs often miss the entire batch. After a small hit,
                            // avoid clearing another full buffer for each remaining asset.
                            if reuse_on_hit && buffer.is_none() && size <= files::BUFFER_SIZE as u64
                            {
                                buffer = Some(Box::new([0; files::BUFFER_SIZE]));
                            }

                            if track_inputs && graph::supplies_processor(stage) {
                                published.push(spec.path);
                            }

                            hits += 1;
                            bytes += size;
                        }
                        None => misses.push(spec),
                    }
                }

                Ok((hits, bytes, misses, published))
            })
            .await?;

            transfer::trace::scan(checking, hits, bytes, misses.len());

            if hits != 0 {
                let mut state = control.progress.lock().unwrap();
                state.completed.files += hits;
                state.completed.bytes += bytes;
                let mut wake = state.complete_phase(stage, hits);
                if let Some(inputs) = state.inventory.as_mut().and_then(|inv| inv.inputs.as_mut()) {
                    for path in published {
                        wake |= inputs.published(&path);
                    }
                }

                if wake {
                    drop(state);
                    control.wake();
                }
            }

            Ok::<_, anyhow::Error>(misses.into_iter().map(move |spec| (root, stage, spec)))
        })
        .buffer_unordered(checks);

    transfer::dispatch(
        control,
        scanned,
        |(_, _, spec)| spec.origin(),
        |worker, (root, stage, spec), candidate| async move {
            spec.fetch_ready(root, control, worker, stage, Some(&candidate))
                .await?;

            if track_inputs && graph::supplies_processor(stage) {
                let wake = control
                    .progress
                    .lock()
                    .unwrap()
                    .inventory
                    .as_mut()
                    .and_then(|inv| inv.inputs.as_mut())
                    .is_some_and(|inputs| inputs.published(&spec.path));

                if wake {
                    control.wake();
                }
            }

            Ok(())
        },
    )
    .await
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/download_plan.rs"]
mod tests;
