//! Interactive landscape and transitions for the launcher's home screen.
pub mod brand;
pub mod layout;
pub mod motion;
pub mod recent;
pub mod stage;
pub mod terrain;
pub mod thumbnail;

use bamboo_design::design_system::tokens::MOTION_PAGE;
use bamboo_ui_model::model::ItemId;
use std::time::{Duration, Instant};

pub fn active_tile_press(
    press: Option<(ItemId, Instant)>,
    id: ItemId,
    now: Instant,
) -> Option<Duration> {
    press
        .filter(|(pressed, _)| *pressed == id)
        .map(|(_, started)| now.saturating_duration_since(started))
        .filter(|elapsed| *elapsed < MOTION_PAGE)
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/home.rs"]
mod tests;
