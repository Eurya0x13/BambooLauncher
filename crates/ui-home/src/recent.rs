//! Recent worlds share a single sampled timeline, independent of frame rate or input device.
mod artwork;
mod caption;
mod geometry;
pub mod landscape;
pub mod selection;
mod skyline;
mod surface;

pub use artwork::Accent;
pub use geometry::{Card, Rail};
pub use selection::Pose;
pub use skyline::Skyline;
pub use surface::Face;

use crate::terrain::World;
use bamboo_ui_model::model::ItemId;
use std::time::Instant;

mod timing {
    use bamboo_design::design_system::tokens::{MOTION_FAST, MOTION_NORMAL, MOTION_PAGE_SLIDE};

    pub const FAST: f32 = MOTION_FAST.as_millis() as f32;
    pub const NORMAL: f32 = MOTION_NORMAL.as_millis() as f32;
    pub const SETTLE: f32 = MOTION_PAGE_SLIDE.as_millis() as f32;
}

impl From<World> for landscape::Scene {
    fn from(world: World) -> Self {
        match world {
            World::Island { seed, biome } => Self { seed, biome },
            classic => Self {
                seed: classic.index() as u32,
                biome: classic.index() as u8,
            },
        }
    }
}

struct Track {
    id: ItemId,
    start: Pose,
    shown: Pose,
}

#[derive(Default)]
pub struct Selection {
    active: Option<ItemId>,
    started: Option<Instant>,
    tracks: Vec<Track>,
}

impl Selection {
    /// A retarget starts at the last frame actually displayed, even after a slow frame.
    /// Only the newly selected and previously moving cards can change.
    pub fn sync(
        &mut self,
        ids: &[ItemId],
        active: Option<ItemId>,
        now: Instant,
        reduced: bool,
    ) -> bool {
        let active = active.filter(|id| ids.contains(id));
        let changed = active != self.active;
        self.active = active;
        self.tracks.retain(|track| ids.contains(&track.id));

        if changed {
            self.started = (!self.tracks.is_empty()).then_some(now);
            for track in &mut self.tracks {
                track.start = track.shown;
            }
        }

        for &id in ids {
            if !self.tracks.iter().any(|track| track.id == id) {
                let pose = Pose::rest(Some(id) == active);
                self.tracks.push(Track {
                    id,
                    start: pose,
                    shown: pose,
                });
            }
        }

        if let Some(started) = self.started {
            let elapsed = now.saturating_duration_since(started);
            let ms = (elapsed.as_secs_f64() * 1000.) as f32;
            for track in &mut self.tracks {
                track.shown = track.start.sample(Some(track.id) == active, ms, reduced);
            }

            if reduced || ms >= timing::SETTLE {
                self.started = None;
            }
        }

        changed
    }

    pub fn pose(&self, id: ItemId) -> Pose {
        self.tracks
            .iter()
            .find(|track| track.id == id)
            .map_or_else(|| Pose::rest(false), |track| track.shown)
    }

    pub fn moving(&self) -> bool {
        self.started.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn selection_keeps_the_lift_reveal_and_settle_in_sync() {
        let pose = |ms| Pose::rest(false).sample(true, ms, false);
        assert_eq!(pose(90.).lift, 1.);

        let mid = pose(150.);
        assert!((mid.ink - 0.7714844).abs() < 1e-6);
        assert!((mid.lift - 0.5843461).abs() < 1e-6);
        assert!((mid.badge - 1.0856267).abs() < 1e-6);
        assert!((mid.stroke - 0.5616251).abs() < 1e-6);

        assert_eq!(pose(240.).ink, 1.);
        assert!(pose(240.).lift < 0.);
        assert_eq!(pose(360.), Pose::rest(true));
    }

    #[test]
    fn selection_survives_reordering_and_interruptions() {
        let mut row = Selection::default();
        let start = Instant::now();
        let update = |row: &mut Selection, id, time| {
            let now = start + Duration::from_millis(time);
            row.sync(&[4, 1, 3, 2], Some(id), now, false);
            [1, 2, 3, 4].map(|id| row.pose(id))
        };

        row.sync(&[1, 2, 3, 4], Some(4), start, false);
        assert!(!row.moving());
        assert_eq!(update(&mut row, 1, 0)[3], Pose::rest(true));
        let forward = update(&mut row, 1, 93);
        assert_eq!(forward[0], Pose::rest(false).sample(true, 93., false));
        assert_eq!(update(&mut row, 4, 93), forward);
        let reversed = update(&mut row, 4, 223);
        assert_eq!(update(&mut row, 3, 223), reversed);
        let last = update(&mut row, 3, 583);
        assert_eq!(last, [false, false, true, false].map(Pose::rest));
        assert!(!row.moving());
        assert_eq!(reversed[1], Pose::rest(false));
    }

    #[test]
    fn reduced_motion_and_new_rows_show_the_final_pose() {
        let mut row = Selection::default();
        let now = Instant::now();
        row.sync(&[1, 2], Some(1), now, false);
        row.sync(&[1, 2], Some(2), now, false);
        row.sync(&[1, 2], Some(2), now, true);
        assert_eq!(row.pose(2), Pose::rest(true));
        assert_eq!(row.pose(1), Pose::rest(false));
        assert!(!row.moving());

        row.sync(&[3], Some(3), now, false);
        assert_eq!(row.pose(3), Pose::rest(true));
        assert_eq!(row.pose(2), Pose::rest(false));
        assert!(!row.moving());
    }

    #[test]
    fn explicit_biome_wins_over_seed_and_classics_keep_their_index() {
        let scene = landscape::Scene::from(World::Island { seed: 0, biome: 5 });
        assert_eq!(scene, landscape::Scene { seed: 0, biome: 5 });

        for (index, world) in World::ALL.into_iter().enumerate() {
            assert_eq!(landscape::Scene::from(world).biome, index as u8);
        }
    }
}
