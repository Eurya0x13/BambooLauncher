//! System back owns one destination until its terminal phase. A preview never
//! runs navigation, restores focus or flushes edits.
use crate::design_system::{MotionPreset, MotionSpring, VelocityTracker};
use gpui_kit::BackGesturePhase;
use std::time::Instant;

pub(super) struct Track<T> {
    target: T,
    edge: f32,
    origin: f32,
    progress: MotionSpring,
    finger: Option<VelocityTracker>,
}

impl<T: PartialEq> Track<T> {
    fn input(
        current: &mut Option<Self>,
        target: T,
        phase: BackGesturePhase,
        progress: f32,
        right: bool,
        now: Instant,
    ) -> bool {
        if phase == BackGesturePhase::Started {
            let origin = current
                .as_ref()
                .filter(|old| old.target == target && old.finger.is_none())
                .map_or(0., |old| old.progress.value());
            *current = Some(Self {
                target,
                edge: if right { -1. } else { 1. },
                origin,
                progress: MotionSpring::rest(origin),
                finger: Some(VelocityTracker::new(now)),
            });
            return false;
        }

        let Some(track) = current else { return false };
        if track.target != target {
            *current = None;
            return false;
        }
        let Some(finger) = &mut track.finger else {
            return false;
        };
        match phase {
            BackGesturePhase::Progressed => {
                let offset = (track.edge - track.origin) * progress.clamp(0., 1.);
                finger.push(now, offset);
                track.progress = MotionSpring::rest(track.origin + offset);
            }
            BackGesturePhase::Cancelled => {
                finger.push(now, track.progress.value() - track.origin);
                let velocity = finger.velocity().clamp(-4., 4.);
                track.finger = None;
                track
                    .progress
                    .fling(0., now, MotionPreset::Settle, velocity, false);
            }
            BackGesturePhase::Committed => {
                *current = None;
                return true;
            }
            BackGesturePhase::Started => unreachable!(),
        }
        false
    }

    fn frame(&mut self, now: Instant, reduced: bool) -> (f32, bool) {
        let amount = self.progress.sample(now, reduced).clamp(-1., 1.);
        if reduced {
            (0., false)
        } else {
            (amount, self.progress.running())
        }
    }
}

#[cfg(target_os = "android")]
pub(super) use platform::Target;

#[cfg(target_os = "android")]
mod platform {
    use super::{Instant, Track};
    use crate::android::BackInput;
    use crate::design_system::{BackPreview, tokens::SPACE_S8};
    use crate::desktop::app_shell::{AppShell, Route, SettingsTab};
    use bamboo_ui_model::DetailTab;
    use gpui_kit::{App, Context, FocusHandle, PlatformInput, WeakEntity, Window};

    #[derive(PartialEq)]
    enum Layer {
        Menu,
        Dialog,
        Composer,
        Drawer,
        Selection,
        Search,
        Settings(SettingsTab),
        Detail(DetailTab),
        Page,
    }

    #[derive(PartialEq)]
    pub(in crate::desktop::app_shell) struct Target {
        route: Route,
        layer: Layer,
        focus: Option<FocusHandle>,
    }

    impl AppShell {
        fn destination(&self, window: &Window, cx: &App) -> Target {
            let layer = if Self::menu_handles_back(window, cx) {
                Layer::Menu
            } else if self.has_appearance_dialog()
                || self.has_account_dialog()
                || self.icon_picker.is_some()
                || self.has_loader_dialog()
                || self.overlay.is_some()
                || self.has_tool_dialog()
                || self.has_server_form()
            {
                Layer::Dialog
            } else if self.home.composer.is_some() {
                Layer::Composer
            } else if self.appearance.compact && self.instance_list.filters_open {
                Layer::Drawer
            } else if self.appearance.compact
                && self.route == Route::Instances
                && (self.instance_list.search_open
                    || !self.instance_list.query.read(cx).value().is_empty())
            {
                Layer::Search
            } else if self.has_instance_multi_select() {
                Layer::Selection
            } else {
                match self.route {
                    Route::Resources => match self.resources.read(cx).back_layer() {
                        (true, _) => Layer::Dialog,
                        (_, true) => Layer::Drawer,
                        _ => Layer::Page,
                    },
                    Route::Settings if self.settings_nav.search.active(cx) => Layer::Search,
                    Route::Settings => Layer::Settings(self.settings_tab),
                    Route::Detail(_) => Layer::Detail(self.detail.tab),
                    _ => Layer::Page,
                }
            };
            Target {
                route: self.route,
                layer,
                focus: window.focused(cx),
            }
        }

        pub(in crate::desktop::app_shell) fn dispatch_back(
            owner: &WeakEntity<Self>,
            input: BackInput,
            window: &mut Window,
            cx: &mut App,
        ) -> bool {
            // Dispatch outside the shell update: a child may itself navigate.
            let gesture = match input {
                BackInput::Invoke => None,
                BackInput::Gesture { event, from_right } => {
                    let phase = event.phase;
                    let progress = event.progress;
                    let result = window.dispatch_event(PlatformInput::BackGesture(event), cx);
                    if result.default_prevented || !result.propagate {
                        return owner
                            .update(cx, |shell, cx| shell.reset_preview(cx))
                            .is_ok();
                    }
                    Some((phase, progress, from_right))
                }
            };
            owner
                .update(cx, |shell, cx| {
                    let Some((phase, progress, right)) = gesture else {
                        shell.reset_preview(cx);
                        shell.handle_back(window, cx);
                        return;
                    };
                    if !window.is_window_active()
                        || !window.is_visible()
                        || !shell.can_handle_android_back(cx)
                    {
                        shell.reset_preview(cx);
                        return;
                    }
                    let target = shell.destination(window, cx);
                    let commit = Track::input(
                        &mut shell.back,
                        target,
                        phase,
                        progress,
                        right,
                        Instant::now(),
                    );
                    if commit {
                        shell.handle_back(window, cx);
                    }
                    cx.notify();
                })
                .is_ok()
        }

        pub(in crate::desktop::app_shell) fn reset_preview(&mut self, cx: &mut Context<Self>) {
            if self.back.take().is_some() {
                cx.notify();
            }
        }

        pub(in crate::desktop::app_shell) fn preview(
            &mut self,
            window: &Window,
            cx: &mut Context<Self>,
        ) -> BackPreview {
            let mut frame = BackPreview::default();
            if self.back.is_some() {
                let target = self.destination(window, cx);
                if !window.is_window_active()
                    || !window.is_visible()
                    || self.back.as_ref().is_some_and(|back| back.target != target)
                {
                    self.back = None;
                }
            }
            if let Some(back) = &mut self.back {
                let (value, moving) = back.frame(
                    Instant::now(),
                    cx.reduce_motion() || window.is_a11y_active(),
                );
                match back.target.layer {
                    Layer::Dialog => frame.dialog = value.abs(),
                    Layer::Composer => frame.composer = SPACE_S8 * value,
                    Layer::Drawer => frame.drawer = value.abs(),
                    Layer::Menu | Layer::Search | Layer::Selection => {}
                    _ if self.route != Route::Home => frame.page = SPACE_S8 * value,
                    _ => {}
                }
                if moving {
                    window.request_animation_frame();
                } else if back.finger.is_none() {
                    self.back = None;
                }
            }
            frame.publish(window, cx);
            frame
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::BackGesturePhase::*;
    use std::time::Duration;

    #[test]
    fn commits_once_and_never_pops_a_replacement_layer() {
        let mut track = None;
        let mut update =
            |target, phase| Track::input(&mut track, target, phase, 0.7, false, Instant::now());
        assert!(!update(1, Committed));
        assert!(!update(1, Started));
        assert!(!update(1, Progressed));
        assert!(!update(2, Committed));
        assert!(!update(2, Started));
        assert!(update(2, Committed));
        assert!(!update(2, Committed));
        assert!(!update(2, Started));
        assert!(!update(2, Cancelled));
        assert!(!update(2, Committed));
    }

    #[test]
    fn cancellation_returns_to_rest_and_reentry_keeps_the_visible_pose() {
        let mut track = None;
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let input = |track: &mut Option<Track<()>>, phase, p, right, ms| {
            assert!(!Track::input(track, (), phase, p, right, at(ms)));
        };
        input(&mut track, Started, 0., true, 0);
        input(&mut track, Progressed, 0.8, true, 16);
        assert_eq!(track.as_mut().unwrap().frame(at(16), false), (-0.8, false));
        input(&mut track, Cancelled, 0., true, 80);
        let (pose, moving) = track.as_mut().unwrap().frame(at(150), false);
        assert!(moving && pose > -0.8 && pose < 0.);
        input(&mut track, Started, 0., false, 151);
        assert_eq!(track.as_mut().unwrap().frame(at(151), false), (pose, false));
        input(&mut track, Progressed, 1., false, 165);
        assert_eq!(track.as_mut().unwrap().frame(at(165), false), (1., false));
        assert_eq!(track.as_mut().unwrap().frame(at(165), true), (0., false));
        input(&mut track, Cancelled, 0., false, 180);
        assert_eq!(track.as_mut().unwrap().frame(at(2180), false), (0., false));
    }
}
