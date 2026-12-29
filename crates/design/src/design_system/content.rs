//! Shared content effects. Navigation between routes uses the page scaffold instead.
mod depth;
pub mod icons;
#[cfg(feature = "gallery")]
pub mod placement;
#[cfg(feature = "gallery")]
pub mod reading;
pub mod text;

pub use depth::{Crossfade, Depth, crossfade, depth};
