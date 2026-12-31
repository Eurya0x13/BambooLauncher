use std::sync::Mutex;

use gpui_kit::{App, Context, Edges, Pixels, Window, px};

use crate::design_system::tokens::{COMPACT_TOPBAR_HEIGHT, REGULAR_TOPBAR_HEIGHT, compact_area};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cutout {
    insets: [i32; 4],
    side_bounds: [[i32; 2]; 2],
    waterfall: [i32; 2],
    ime_bottom: i32,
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
        ime_bottom: 0,
    },
    updates: None,
});

pub fn observe<T: 'static>(cx: &mut Context<T>) {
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

pub fn logical(window: &Window) -> (Edges<Pixels>, Edges<Pixels>) {
    let scale = window.scale_factor();
    let cutout = CUTOUT.lock().unwrap_or_else(|e| e.into_inner()).physical;
    let to_dp = |physical| px(physical as f32 / scale);
    let [left, top, right, bottom] = cutout.insets.map(to_dp);
    let [left_bounds, right_bounds] = cutout.side_bounds;
    let [left_waterfall, right_waterfall] = cutout.waterfall.map(to_dp);
    // Use the physical insets first. The resulting bar insets depend on this height.
    let viewport = window.viewport_size();
    let safe = gpui_kit::size(
        viewport.width - left - right,
        viewport.height - top - bottom,
    );
    let topbar_height = if compact_area(safe, window.rem_size()) {
        COMPACT_TOPBAR_HEIGHT
    } else {
        REGULAR_TOPBAR_HEIGHT
    };
    let topbar_bottom = top + topbar_height;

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

/// Transient occlusion must not change page breakpoints or the size of a live scene.
pub fn ime_inset(window: &Window) -> Pixels {
    let cutout = CUTOUT.lock().unwrap_or_else(|e| e.into_inner()).physical;
    px(cutout.ime_bottom.max(0) as f32 / window.scale_factor())
}

pub fn update_cutout(
    insets: [i32; 4],
    side_bounds: [[i32; 2]; 2],
    waterfall: [i32; 2],
    ime_bottom: i32,
) {
    let mut state = CUTOUT.lock().unwrap_or_else(|e| e.into_inner());
    let physical = Cutout {
        insets,
        side_bounds,
        waterfall,
        ime_bottom,
    };

    if state.physical != physical {
        state.physical = physical;
        if let Some(updates) = &state.updates {
            let _ = updates.try_send(());
        }
    }
}

/// The system sees the input proxy, so GPUI must reveal the actual field in its own surface.
#[derive(Default, Clone, Copy)]
pub struct KeyboardReveal {
    inset: Pixels,
    lift: Pixels,
}

impl KeyboardReveal {
    pub fn offset(&mut self, window: &mut Window, cx: &mut App) -> Pixels {
        use crate::design_system::tokens::SPACE_S3;
        use gpui_kit::component::{WindowExt as _, input::AnyInputState};

        let inset = crate::android_insets::ime_inset(window);
        if inset == px(0.) || self.inset == px(0.) {
            self.inset = inset;
            self.lift = px(0.);
            // Give anchored menus a frame to fit their content above the IME first.
            if inset > px(0.) {
                window.request_animation_frame();
            }
            return self.lift;
        }
        self.inset = inset;
        let bounds = match window.focused_input(cx) {
            Some(AnyInputState::Input(s)) => Some(s.read(cx).input_bounds()),
            Some(AnyInputState::Textarea(s)) => s.read(cx).cursor_layout().map(|(b, _)| b),
            Some(AnyInputState::Editor(s)) => s.read(cx).cursor_layout().map(|(b, _)| b),
            _ => None,
        };
        // The previous frame already includes the pan. Work in unshifted coordinates
        // so opening the keyboard does not make the field oscillate across frames.
        let visible = window.viewport_size().height - inset;
        self.lift = bounds.map_or(px(0.), |bounds| {
            let bottom = bounds.bottom() + self.lift;
            (bottom + SPACE_S3 - visible).clamp(px(0.), inset)
        });
        self.lift
    }
}
