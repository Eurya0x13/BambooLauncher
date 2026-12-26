//! Android layouts use the same scene and instance actions as the desktop.
mod detail;
mod layout;
mod library;

use super::*;
use crate::desktop::app_shell::mobile_viewport as viewport;
use crate::desktop::home::Wings;
use bamboo_ui_home::{layout::Layout, motion::Slot};
use gpui_kit::FontWeight;
use layout::Detail;
pub(super) use layout::{Card, Library, fit_title};

impl AppShell {
    pub(in crate::desktop) fn mobile_library_fits(&self, window: &Window) -> bool {
        self.mobile_library_metrics(window).side > 0.
    }

    pub(in crate::desktop) fn mobile_library_slot(&self, window: &Window, home: Layout) -> Slot {
        let (left, top, _, _) = viewport(window);
        let scale = home.scale;
        let [x, y, width, height] = self.mobile_library_metrics(window).island();
        Slot {
            x: left + x * scale,
            y: top + home.header + y * scale,
            width: width * scale,
            height: height * scale,
        }
    }

    pub(in crate::desktop) fn mobile_detail_fits(&self, window: &Window) -> bool {
        let (_, _, width, height) = viewport(window);
        let scale = self.appearance.ui_scale();
        Detail::fits(width / scale, height / scale)
    }

    /// Keep the preview attached to the same instance while its two panels fit.
    pub(in crate::desktop) fn sync_detail_preview(&mut self, window: &Window) {
        if self.detail.preview {
            let same = matches!(self.route, Route::Detail(id) if self.detail.instance == Some(id));
            self.detail.preview = same && self.mobile_detail_fits(window);
        }
    }

    fn open_detail_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.detail.preview = true;
        self.page_motion = None;
        self.page_focus.focus(window, cx);
        cx.notify();
    }

    pub(in crate::desktop) fn mobile_detail_wings(&self, window: &Window) -> Wings {
        let (_, _, width, _) = viewport(window);
        let scale = self.appearance.ui_scale();
        let frame = Detail::new(width / scale);
        Wings {
            inset: frame.padding * scale,
            left: frame.side * scale,
            right: frame.panel * scale,
            scale,
        }
    }
}
