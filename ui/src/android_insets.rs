use std::sync::Mutex;

use gpui_kit::{Context, Edges, Pixels, Window, px};

use crate::{design_system::tokens::SHELL_TOPBAR_HEIGHT, desktop::AppShell};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cutout {
    insets: [i32; 4],
    side_bounds: [[i32; 2]; 2],
    waterfall: [i32; 2],
}

struct CutoutState {
    physical: Cutout,
    updates: Option<async_channel::Sender<()>>,
}

static CUTOUT: Mutex<CutoutState> = Mutex::new(CutoutState {
    physical: Cutout {
        insets: [0; 4],
        side_bounds: [[0; 2]; 2],
        waterfall: [0; 2],
    },
    updates: None,
});

pub(crate) fn observe(cx: &mut Context<AppShell>) {
    let (sender, receiver) = async_channel::bounded(1);
    CUTOUT.lock().unwrap_or_else(|e| e.into_inner()).updates = Some(sender);
    cx.spawn(async move |shell, cx| {
        while receiver.recv().await.is_ok() {
            if shell.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        }
    })
    .detach();
}

pub(crate) fn logical(window: &Window) -> (Edges<Pixels>, Edges<Pixels>) {
    let scale = window.scale_factor();
    let cutout = CUTOUT.lock().unwrap_or_else(|e| e.into_inner()).physical;
    let to_dp = |physical| px(physical as f32 / scale);
    let [left, top, right, bottom] = cutout.insets.map(to_dp);
    let [left_bounds, right_bounds] = cutout.side_bounds;
    let [left_waterfall, right_waterfall] = cutout.waterfall.map(to_dp);
    let topbar_bottom = top + SHELL_TOPBAR_HEIGHT;

    let topbar_inset = |[start, end]: [i32; 2], safe, waterfall| {
        // Keep the platform inset if the device reports no corresponding bounds.
        if start >= end || (to_dp(start) < topbar_bottom && to_dp(end) > top) {
            safe
        } else {
            waterfall
        }
    };

    (
        Edges {
            left,
            top,
            right,
            bottom,
        },
        Edges {
            left: topbar_inset(left_bounds, left, left_waterfall),
            top,
            right: topbar_inset(right_bounds, right, right_waterfall),
            bottom,
        },
    )
}

pub fn update_cutout(insets: [i32; 4], side_bounds: [[i32; 2]; 2], waterfall: [i32; 2]) {
    let mut state = CUTOUT.lock().unwrap_or_else(|e| e.into_inner());
    let physical = Cutout {
        insets,
        side_bounds,
        waterfall,
    };

    if state.physical != physical {
        state.physical = physical;
        log::info!("Display cutout insets (px) {insets:?}, side bounds {side_bounds:?}");

        if let Some(updates) = &state.updates {
            let _ = updates.try_send(());
        }
    }
}
