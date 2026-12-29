use gpui_kit::{Pixels, Size, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::properties::WmSizeHints;

pub(super) fn xid(window: &Window) -> Option<u32> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        RawWindowHandle::Xlib(h) => h.window.try_into().ok(),
        _ => None,
    }
}

// GPUI 0.3.14 writes logical dimensions into WM_NORMAL_HINTS, which uses device pixels.
// Use the original logical minimum so a future backend fix cannot apply the scale twice.
pub(crate) fn set_scaled_minimum(window: &Window, minimum: Size<Pixels>) -> anyhow::Result<()> {
    let scale = window.scale_factor();
    if scale == 1.0 {
        return Ok(());
    }

    let Some(id) = xid(window) else {
        return Ok(());
    };

    let (connection, _) = x11rb::connect(None)?;
    let mut hints = WmSizeHints::get_normal_hints(&connection, id)?
        .reply()?
        .unwrap_or_default();
    let size = minimum.to_device_pixels(scale);
    hints.min_size = Some((size.width.0, size.height.0));
    hints.set_normal_hints(&connection, id)?.check()?;
    Ok(())
}
