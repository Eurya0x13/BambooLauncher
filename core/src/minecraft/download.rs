use std::{
    cell::RefCell,
    fs::{self, File},
    io::BufReader,
    path::Path,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context as _, Result};
use futures_util::{Stream, StreamExt as _, stream};

use super::{Control, FileSpec, Progress, Stage, TRACKED_DOWNLOADS, asset_files, files, transfer};

pub(super) struct Group<'a> {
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
    mut specs: &[FileSpec],
) -> impl Iterator<Item = Batch<'a>> {
    const MAX_FILES: usize = 64;
    const MAX_BYTES: u64 = 2 * 1024 * 1024;
    std::iter::from_fn(move || {
        let mut bytes = 0;
        let mut count = 0;
        for spec in specs.iter().take(MAX_FILES) {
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
        let (batch, remaining) = specs.split_at(count);
        specs = remaining;
        Some(Batch {
            root,
            stage,
            specs: batch.to_vec(),
        })
    })
}

pub(super) fn batch(root: &Path, control: &Control, specs: &[FileSpec]) -> Result<()> {
    transfer::run(fetch(
        control,
        stream::iter(batches(root, None, specs).map(Ok)),
        true,
    ))
}

pub(super) fn repair_batch(
    root: &Path,
    parent: &Control,
    stage: Stage,
    specs: &[FileSpec],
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
        let work = fetch(
            &control,
            stream::iter(batches(root, None, specs).map(Ok)),
            integrity,
        );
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
pub(super) fn runtime_size(control: &Control, size: Option<u64>) -> bool {
    let mut state = control.progress.lock().unwrap();
    let Some(inventory) = &mut state.inventory else {
        return false;
    };
    inventory.runtime = Some(size);
    update_totals(&mut state);
    true
}

#[cfg(not(target_os = "android"))]
pub(super) fn runtime_ready(control: &Control) {
    let mut state = control.progress.lock().unwrap();
    if let Some(inventory) = &mut state.inventory {
        inventory.pending -= 1;
        update_totals(&mut state);
    }
    drop(state);
    control.phase_finished(Stage::JavaCheck);
}

pub(super) struct Dependencies<'a> {
    root: &'a Path,
    control: &'a Control,
    sender: tokio::sync::mpsc::UnboundedSender<Batch<'a>>,
}

impl Dependencies<'_> {
    pub(super) fn discovered(self, libraries: &[FileSpec], loader: &[FileSpec]) -> Result<()> {
        {
            let mut state = self.control.progress.lock().unwrap();
            let inventory = state.inventory.as_mut().expect("active install inventory");
            inventory.add(libraries.iter().chain(loader))?;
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
        for (stage, files) in [(Stage::Libraries, libraries), (Stage::Loader, loader)] {
            for batch in batches(self.root, Some(stage), files) {
                self.sender.send(batch).ok().context("实例下载已结束")?;
            }
        }
        Ok(())
    }
}

pub(super) fn install<T: Send>(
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
        };
        inventory.add(groups.iter().flat_map(|group| group.files))?;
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
            let result = prepare(Dependencies {
                root,
                control,
                sender,
            });
            let failed_first = result.is_err() && control.check_cancelled().is_ok();
            if failed_first {
                control.cancel();
            }
            (result, failed_first)
        });
        let downloads = transfer::run(async {
            let ready = stream::iter(
                groups
                    .iter()
                    .flat_map(|group| batches(group.root, Some(group.stage), group.files).map(Ok)),
            );
            let later = stream::poll_fn(|cx| receiver.poll_recv(cx)).map(Ok);
            let assets = stream::once(async {
                let result = async {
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
                    Ok::<_, anyhow::Error>(assets)
                }
                .await;
                match result {
                    Ok(assets) => batches(root, Some(Stage::Assets), &assets)
                        .map(Ok)
                        .collect(),
                    Err(error) => vec![Err(error)],
                }
            })
            .flat_map(stream::iter);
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
        let (prepared, failed_first) = prepared.join().expect("instance preparation worker");
        if failed_first {
            prepared
        } else {
            downloads.and(prepared)
        }
    });
    control.progress.lock().unwrap().inventory = None;
    result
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
    let persistent = control.download_cache.is_some();
    let checks = if persistent {
        transfer::BASE_CACHE_LIMIT
    } else {
        *transfer::CACHE_CHECK_LIMIT
    };
    let error = RefCell::new(None);
    let fail = |cause| {
        let mut error = error.borrow_mut();
        if error.is_none() {
            *error = Some(cause);
            control.cancel();
        }
    };
    let scanned = batches
        .take_while(|_| std::future::ready(error.borrow().is_none()))
        .map(|batch| async {
            control.ready().await?;
            let Batch { root, stage, specs } = batch?;
            let path = root.to_owned();
            let local = Control {
                cancelled: control.cancelled.clone(),
                ..Control::default()
            };
            let checking = transfer::trace::now();
            let (hits, bytes, misses) = transfer::check_cache(move || {
                let mut misses = Vec::new();
                let mut hits = 0;
                let mut bytes = 0;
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
                            hits += 1;
                            bytes += size;
                        }
                        None => misses.push(spec),
                    }
                }
                Ok((hits, bytes, misses))
            })
            .await?;
            transfer::trace::scan(checking, hits, bytes, misses.len());
            if hits != 0 {
                let mut state = control.progress.lock().unwrap();
                state.completed.files += hits;
                state.completed.bytes += bytes;
                if state.complete_phase(stage, hits) {
                    drop(state);
                    control.wake();
                }
            }
            Ok::<_, anyhow::Error>((root, stage, misses))
        })
        .buffer_unordered(checks);
    let window = Arc::new(tokio::sync::Semaphore::new(TRACKED_DOWNLOADS));
    let ready = scanned
        .flat_map(|result| {
            stream::iter(
                match result {
                    Ok(batch) => Some(batch),
                    Err(e) => {
                        fail(e);
                        None
                    }
                }
                .into_iter()
                .flat_map(|(root, stage, specs)| {
                    specs.into_iter().map(move |spec| (root, stage, spec))
                }),
            )
        })
        .map(|(root, stage, spec)| {
            let window = window.clone();
            async move {
                let candidate = transfer::Candidate::take(window, control).await?;
                Ok::<_, anyhow::Error>((root, stage, spec, candidate))
            }
        })
        .buffered(1);
    futures_util::pin_mut!(ready);
    let mut running = stream::FuturesUnordered::new();
    let mut next_worker = 0;
    let mut exhausted = false;
    while !exhausted || !running.is_empty() {
        tokio::select! {
            item = ready.next(), if !exhausted => match item {
                Some(Ok((root, stage, spec, candidate))) => {
                    let worker = next_worker;
                    next_worker += 1;
                    running.push(async move {
                        spec.fetch_ready(root, control, worker, stage, Some(&candidate)).await
                    });
                }
                Some(Err(e)) => {
                    fail(e);
                    exhausted = true;
                }
                None => exhausted = true,
            },
            Some(result) = running.next(), if !running.is_empty() => {
                if let Err(e) = result {
                    fail(e);
                }
            }
        }
    }
    if let Some(error) = error.borrow_mut().take() {
        Err(error)
    } else {
        control.check_cancelled()
    }
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/download_plan.rs"]
mod tests;
