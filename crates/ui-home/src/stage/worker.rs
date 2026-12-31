use std::sync::Arc;
#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicU8, Ordering};

use async_channel::{Receiver, Sender};
use gpui_kit::{App, RenderImage, Window};

use crate::{
    motion::Slot,
    terrain::{Projection, Renderer, Request, World},
};

pub(super) struct PieceImage {
    pub(super) image: Arc<RenderImage>,
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
    pub(super) gpu: Option<(
        gpui_wgpu::ExternalImageBinding,
        Arc<crate::terrain::gpu::GpuSurface>,
    )>,
}

impl PieceImage {
    fn from_pixels(rect: [u32; 4], pixels: Vec<u8>) -> Self {
        let rgba = image::RgbaImage::from_raw(rect[2], rect[3], pixels)
            .expect("terrain buffer dimensions");
        Self {
            image: Arc::new(RenderImage::new(vec![image::Frame::new(rgba)])),
            #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
            gpu: None,
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
    fn from_gpu(surface: Arc<crate::terrain::gpu::GpuSurface>, rect: [u32; 4]) -> Self {
        let pixel = image::RgbaImage::from_raw(1, 1, vec![0; 4]).expect("1x1 gpu placeholder");
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixel)]));
        let binding = surface.slot.bind(image.id, rect);
        Self {
            image,
            gpu: Some((binding, surface)),
        }
    }

    pub(super) fn is_gpu(&self) -> bool {
        #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
        {
            self.gpu.is_some()
        }
        #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "freebsd")))]
        {
            false
        }
    }

    pub(super) fn drop_from(self, window: &mut Window, cx: &mut App) {
        if !self.is_gpu() {
            cx.drop_image(self.image, Some(window));
        }
    }
}

pub(super) type Piece = (Slot, PieceImage);

pub(super) struct Frame {
    pub(super) image: PieceImage,
    pub(super) live: Vec<Piece>,
    pub(super) hidden: Vec<Slot>,
    pub(super) projection: Projection,
    #[cfg(target_os = "android")]
    pub(super) island_pan: [f32; 2],
    pub(super) slot: Slot,
    pub(super) market: bool,
    pub(super) home_visibility: f32,
}

impl Frame {
    pub(super) fn clear_live(&mut self, window: &mut Window, cx: &mut App) {
        for (_, image) in self.live.drain(..) {
            image.drop_from(window, cx);
        }
    }
}

pub(super) struct Rendered {
    pub(super) images: Vec<Piece>,
    pub(super) hidden: Vec<Slot>,
    pub(super) projection: Projection,
}

pub(super) type Output = anyhow::Result<Rendered>;

pub(super) struct FrameRequest {
    pub(super) scene: Request,
    #[cfg(not(target_os = "android"))]
    pub(super) viewport: [i32; 2],
}

pub(super) enum WorkerCommand {
    Render(FrameRequest),
    #[cfg(target_os = "android")]
    WakeTrim,
    #[cfg(not(target_os = "android"))]
    Trim {
        purge: bool,
    },
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
    Blur {
        surface: Arc<crate::terrain::gpu::GpuSurface>,
        width: u32,
        height: u32,
        reply: Sender<Option<Arc<RenderImage>>>,
    },
}

// The level belongs to this worker. A full command queue already guarantees a wakeup.
#[cfg(target_os = "android")]
#[derive(Default)]
struct PendingTrim(AtomicU8);

#[cfg(target_os = "android")]
impl PendingTrim {
    const GPU: u8 = 1;
    const PURGE: u8 = 2;

    fn request(&self, tx: &Sender<WorkerCommand>, purge: bool) -> bool {
        let level = if purge { Self::PURGE } else { Self::GPU };
        if self.0.fetch_max(level, Ordering::AcqRel) != 0 {
            return !tx.is_closed();
        }
        !matches!(
            tx.try_send(WorkerCommand::WakeTrim),
            Err(async_channel::TrySendError::Closed(_))
        )
    }

    fn pending(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }

    fn take_if_idle(&self, rx: &Receiver<WorkerCommand>) -> Option<bool> {
        // Check the flag first. GPUI stops submitting renders once it has set it.
        if !self.pending() || !rx.is_empty() {
            return None;
        }
        Some(self.0.swap(0, Ordering::AcqRel) == Self::PURGE)
    }
}

pub(super) struct Worker {
    #[cfg(target_os = "android")]
    trim: Arc<PendingTrim>,
    pub(super) requests: Sender<WorkerCommand>,
    pub(super) frames: Receiver<Output>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    pub(super) fn request_trim(&self, purge: bool) -> bool {
        #[cfg(target_os = "android")]
        return self.trim.request(&self.requests, purge);

        #[cfg(not(target_os = "android"))]
        self.requests
            .try_send(WorkerCommand::Trim { purge })
            .is_ok()
    }

    #[cfg(target_os = "android")]
    pub(super) fn trim_pending(&self) -> bool {
        self.trim.pending() && !self.requests.is_closed()
    }

    pub(super) fn start(world: World) -> std::io::Result<Self> {
        let (requests, rx) = async_channel::bounded::<WorkerCommand>(3);
        let (tx, frames) = async_channel::bounded(1);
        #[cfg(target_os = "android")]
        let trim = Arc::new(PendingTrim::default());
        #[cfg(target_os = "android")]
        let pending = Arc::clone(&trim);

        // The consumer owns the GPU context. Dropping the request channel shuts it
        // down on this thread, including when a page is closed during device setup.
        let thread = std::thread::Builder::new()
            .name("bamboo-landscape".into())
            .spawn(move || {
                #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
                let init = Renderer::new_for_world_shared(world);
                #[cfg(not(any(
                    target_os = "linux",
                    target_os = "android",
                    target_os = "freebsd"
                )))]
                let init = Renderer::new_for_world(world);

                let mut renderer = match init {
                    Ok(renderer) => renderer,
                    Err(error) => {
                        let _ = tx.send_blocking(Err(error));
                        return;
                    }
                };

                loop {
                    #[cfg(target_os = "android")]
                    if let Some(purge) = pending.take_if_idle(&rx) {
                        renderer.trim();
                        if purge {
                            purge_heap();
                        }
                    }

                    let Ok(command) = rx.recv_blocking() else {
                        break;
                    };
                    // close() may still yield queued frames. Never start a new GPU
                    // operation once the window has stopped consuming results.
                    if tx.is_closed() {
                        break;
                    }
                    match command {
                        #[cfg(target_os = "android")]
                        WorkerCommand::WakeTrim => {}
                        #[cfg(not(target_os = "android"))]
                        WorkerCommand::Trim { purge } => {
                            renderer.trim();
                            if purge {
                                purge_heap();
                            }
                        }
                        WorkerCommand::Render(frame) => {
                            #[cfg(any(
                                target_os = "linux",
                                target_os = "android",
                                target_os = "freebsd"
                            ))]
                            if renderer.needs_device_recreate() {
                                match Renderer::new_for_world_shared(frame.scene.world) {
                                    Ok(next) => renderer = next,
                                    Err(error) => {
                                        let _ = tx.send_blocking(Err(error));
                                        break;
                                    }
                                }
                            }

                            #[cfg(not(target_os = "android"))]
                            renderer.set_viewport(frame.viewport);

                            let request = frame.scene;
                            let [width, height] = request.size;
                            let slot = |[x, y, w, h]: [u32; 4]| Slot {
                                x: x as f32 / width as f32,
                                y: y as f32 / height as f32,
                                width: w as f32 / width as f32,
                                height: h as f32 / height as f32,
                            };

                            #[cfg(any(
                                target_os = "linux",
                                target_os = "android",
                                target_os = "freebsd"
                            ))]
                            let result = if renderer.is_zero_copy() {
                                renderer.render_gpu(request).map(|output| {
                                    let images = output
                                        .rects
                                        .into_iter()
                                        .map(|rect| {
                                            (
                                                slot(rect),
                                                PieceImage::from_gpu(
                                                    Arc::clone(&output.surface),
                                                    rect,
                                                ),
                                            )
                                        })
                                        .collect();
                                    Rendered {
                                        images,
                                        hidden: output.hidden.into_iter().map(slot).collect(),
                                        projection: output.projection,
                                    }
                                })
                            } else {
                                renderer.render(request).map(|output| {
                                    let images = output
                                        .images
                                        .into_iter()
                                        .map(|(rect, pixels)| {
                                            (slot(rect), PieceImage::from_pixels(rect, pixels))
                                        })
                                        .collect();
                                    Rendered {
                                        images,
                                        hidden: output.hidden.into_iter().map(slot).collect(),
                                        projection: output.projection,
                                    }
                                })
                            };

                            #[cfg(not(any(
                                target_os = "linux",
                                target_os = "android",
                                target_os = "freebsd"
                            )))]
                            let result = renderer.render(request).map(|output| {
                                let images = output
                                    .images
                                    .into_iter()
                                    .map(|(rect, pixels)| {
                                        (slot(rect), PieceImage::from_pixels(rect, pixels))
                                    })
                                    .collect();
                                Rendered {
                                    images,
                                    hidden: output.hidden.into_iter().map(slot).collect(),
                                    projection: output.projection,
                                }
                            });

                            let failed = result.is_err();
                            if tx.send_blocking(result).is_err() || failed {
                                break;
                            }
                        }
                        #[cfg(any(
                            target_os = "linux",
                            target_os = "android",
                            target_os = "freebsd"
                        ))]
                        WorkerCommand::Blur {
                            surface,
                            width,
                            height,
                            reply,
                        } => {
                            #[cfg(target_os = "android")]
                            if reply.is_closed() {
                                continue;
                            }
                            let blurred = renderer
                                .snapshot_blur(&surface, width, height)
                                .ok()
                                .flatten()
                                .and_then(|bytes| image::RgbaImage::from_raw(width, height, bytes))
                                .map(|soft| {
                                    Arc::new(RenderImage::new(vec![image::Frame::new(soft)]))
                                });
                            let _ = reply.send_blocking(blurred);
                        }
                    }
                }
            })?;
        Ok(Self {
            #[cfg(target_os = "android")]
            trim,
            requests,
            frames,
            thread: Some(thread),
        })
    }
}

// Allocator purges may scan the heap. Run them off both the Android and GPUI threads.
pub(super) fn purge_heap() {
    #[cfg(target_os = "android")]
    {
        const M_PURGE: i32 = -101;
        unsafe extern "C" {
            fn mallopt(option: i32, value: i32) -> i32;
        }
        // SAFETY: Bionic supports M_PURGE from API 28. The launcher requires API 29.
        unsafe { mallopt(M_PURGE, 0) };
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: glibc accepts a zero padding request from any thread.
        unsafe { malloc_trim(0) };
    }

    #[cfg(windows)]
    {
        use windows_sys::Win32::System::{
            Memory::{HeapOptimizeResources, HeapSetInformation},
            SystemServices::{
                HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
            },
        };

        // Decommit free heap pages without evicting the launcher's live working set.
        let options = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
            Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION,
            Flags: 0,
        };
        // SAFETY: null requests all LFH heaps. The versioned input lives through the call.
        unsafe {
            HeapSetInformation(
                std::ptr::null_mut(),
                HeapOptimizeResources,
                std::ptr::from_ref(&options).cast(),
                std::mem::size_of_val(&options),
            );
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // A frame receiver and a blur sender can outlive the stage. Close both
        // directions before joining, including a renderer blocked on a full queue.
        self.frames.close();
        self.requests.close();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::error!("Landscape worker panicked during rendering or shutdown");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "android")]
    fn full_queue_coalesces_pressure_and_delays_new_frames() {
        let (requests, rx) = async_channel::bounded(3);
        let (_tx, frames) = async_channel::bounded(1);
        let worker = Worker {
            requests,
            frames,
            trim: Arc::default(),
            thread: None,
        };
        for _ in 0..3 {
            worker.requests.try_send(WorkerCommand::WakeTrim).unwrap();
        }

        for purge in [false, true, false] {
            assert!(worker.request_trim(purge));
        }
        for _ in 0..3 {
            assert!(worker.trim_pending());
            assert_eq!(worker.trim.take_if_idle(&rx), None);
            rx.try_recv().unwrap();
        }
        assert_eq!(worker.trim.take_if_idle(&rx), Some(true));
        assert!(!worker.trim_pending());
        assert_eq!(worker.trim.take_if_idle(&rx), None);

        assert!(worker.request_trim(false));
        assert_eq!(rx.len(), 1);
        rx.close();
        assert!(!worker.request_trim(true));
        assert!(!worker.trim_pending());
    }

    #[test]
    fn shutdown_joins_with_live_channel_clones_and_a_full_output_queue() {
        let (requests, rx) = async_channel::bounded::<WorkerCommand>(1);
        let (tx, frames) = async_channel::bounded::<Output>(1);
        let producer = requests.clone();
        let consumer = frames.clone();
        assert!(tx.try_send(Err(anyhow::anyhow!("queued"))).is_ok());
        let (signal, done) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            assert!(tx.send_blocking(Err(anyhow::anyhow!("blocked"))).is_err());
            assert!(rx.recv_blocking().is_err());
            signal.send(()).unwrap();
        });
        drop(Worker {
            #[cfg(target_os = "android")]
            trim: Arc::default(),
            requests,
            frames,
            thread: Some(thread),
        });
        assert!(producer.is_closed() && consumer.is_closed());
        assert_eq!(done.try_recv(), Ok(()));
    }
}
