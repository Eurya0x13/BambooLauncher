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
pub(super) use layout::{Card, Library};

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
