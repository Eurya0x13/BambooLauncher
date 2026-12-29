//! System insets that sheets and menus keep clear. Desktop windows have none.
use crate::design_system::tokens::indicator_clearance;
use gpui_kit::{Edges, Pixels, Window};

pub fn safe_insets(window: &Window) -> (Edges<Pixels>, Edges<Pixels>) {
    #[cfg(target_os = "android")]
    {
        bamboo_design::android_insets::logical(window)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = window;
        (Edges::default(), Edges::default())
    }
}

/// Only windows with a system gesture area need an extra bottom reserve.
pub fn home_indicator(safe_bottom: Pixels) -> Pixels {
    if cfg!(target_os = "android") {
        indicator_clearance(safe_bottom)
    } else {
        Pixels::ZERO
    }
}
