// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Gallery comparison based on MochiTabPageTransition.kt and MochiMotionTokens.kt.
// Run gallery --pages <directory> with three 1440 × 900 launcher captures.
use super::*;
use bamboo_design::design_system::content::text::BlurTextState;
use bamboo_design::page_scaffold::PageExposure;
use std::time::{Duration, Instant};

// Source-pixel boundaries in the reference captures, independent of preview size.
const RAIL: f32 = 232.;
const PANEL: f32 = 934.;
const RIGHT: f32 = 1440.;
const BOTTOM: f32 = 900.;
const ROUTES: [&str; 3] = ["实例", "资源", "多人联机"];
const VARIANTS: [&str; 3] = ["A  Mochi 景深", "B  连续叠化", "C  分区接力"];

pub(super) struct PageDemo {
    captures: Vec<Arc<RenderImage>>,
    title: BlurTextState,
    layers: [Spring; 3],
    target: usize,
    variant: usize,
    slow: bool,
}

impl PageDemo {
    pub(super) fn load() -> Option<Self> {
        let mut args = std::env::args_os().skip(1);
        if args.next()? != "--pages" {
            return None;
        }
        let dir = std::path::PathBuf::from(args.next().expect("--pages requires a folder"));
        let captures = ["instances", "resources", "online"].map(|name| {
            let path = dir.join(format!("{name}.png"));
            let pixels = bamboo_ui_wallpaper::open(&path)
                .unwrap_or_else(|e| panic!("{} {e}", path.display()));
            assert_eq!(pixels.dimensions(), (RIGHT as u32, BOTTOM as u32));
            bamboo_ui_wallpaper::render(&pixels, 0)
        });
        let now = Instant::now();
        Some(Self {
            captures: captures.into(),
            title: BlurTextState::default(),
            layers: std::array::from_fn(|i| Spring::rest(f32::from(i == 0), now)),
            target: 0,
            variant: 0,
            slow: false,
        })
    }

    fn select(&mut self, next: usize, reduced: bool) {
        // Match the 0.42 s response (critical damping), not a 420 ms cutoff.
        // The local Spring takes time to settle and has dimensionless omega 9.6.
        let duration = if reduced {
            Duration::ZERO
        } else {
            let rate = if self.slow { 4. } else { 1. };
            if self.variant == 0 {
                Duration::from_secs_f32(rate * 0.42 * 9.6 / std::f32::consts::TAU)
            } else {
                PageExposure::duration().mul_f32(rate)
            }
        };
        let now = Instant::now();
        for (i, layer) in self.layers.iter_mut().enumerate() {
            *layer = layer.aim(f32::from(i == next), now, duration);
        }
        self.target = next;
    }

    pub(super) fn render(&self, window: &mut Window, cx: &mut Context<Gallery>) -> Div {
        let now = Instant::now();
        let reduced = cx.reduce_motion() || window.is_a11y_active();
        let weights = self.layers.map(|s| s.position(now).clamp(0., 1.));
        if !reduced && self.layers.iter().any(|l| l.moving(now)) {
            window.request_animation_frame();
        }
        let c = palette(cx);
        let controls = row()
            .w_full()
            .px(SPACE_S4)
            .py(SPACE_S3)
            .flex_wrap()
            .children(VARIANTS.iter().enumerate().map(|(i, name)| {
                Button::new(("variant", i), *name)
                    .selected(self.variant == i)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let demo = view.pages.as_mut().unwrap();
                        demo.title.reset();
                        demo.variant = i;
                        demo.select(demo.target, true);
                        cx.notify();
                    }))
            }))
            .child(div().flex_1())
            .children(ROUTES.iter().enumerate().map(|(i, name)| {
                Button::new(("route", i), *name)
                    .selected(self.target == i)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.pages.as_mut().unwrap().select(i, reduced);
                        cx.notify();
                    }))
            }))
            .child(
                Button::new("slow", "0.25×")
                    .selected(self.slow)
                    .on_click(cx.listener(|view, _, _, cx| {
                        let demo = view.pages.as_mut().unwrap();
                        demo.slow = !demo.slow;
                        cx.notify();
                    })),
            );
        let width = window.viewport_size().width;
        let height = window.viewport_size().height - BUTTON_LARGE - SPACE_S3 * 2.;
        let source = self.captures[0]
            .size(0)
            .map(|px_count| px(px_count.0 as f32));
        let scale = (width / source.width).min(height / source.height).max(0.1);
        let mut frame = div()
            .relative()
            .overflow_hidden()
            .flex_none()
            .w(source.width * scale)
            .h(source.height * scale);
        // Warm the destination images beneath the opaque, stationary rail.
        let order = (0..ROUTES.len())
            .filter(|&i| i != self.target)
            .chain(std::iter::once(self.target));
        let mut total = 0.;
        for i in order {
            let selected = self.target == i;
            let warm = if selected { 1. } else { 1. / 255. };
            frame = frame.child(self.slice(i, scale, 0., RAIL, 1., 0., warm));
            let p = if reduced {
                f32::from(selected)
            } else {
                weights[i]
            };
            if p < 0.0001 {
                continue;
            }
            match self.variant {
                0 => {
                    let alpha = smooth((p - 0.35) / 0.65);
                    let zoom = 0.94 + 0.06 * p;
                    frame = frame.child(self.slice(i, scale, RAIL, RIGHT, zoom, 0., alpha));
                }
                1 => {
                    // Normalize coverage even when a third route interrupts the turn.
                    total += p;
                    frame = frame.child(self.slice(i, scale, RAIL, RIGHT, 1., 0., p / total));
                }
                _ if i == 0 => {
                    // The grid spans the workspace. Never cut an island in two.
                    let alpha = PageExposure::sample(p, false).scene;
                    frame = frame.child(self.slice(i, scale, RAIL, RIGHT, 1., 0., alpha));
                }
                _ => {
                    // Let the landscape carry through while the two sets of
                    // labels take turns. Keep the same pose on reversal.
                    let PageExposure {
                        scene,
                        controls: ink,
                    } = PageExposure::sample(p, true);
                    let rise = f32::from(SPACE_S4) * (1. - ink);
                    frame = frame
                        .child(self.slice(i, scale, RAIL, PANEL, 1., 0., scene))
                        .child(self.slice(i, scale, PANEL, RIGHT, 1., rise, ink));
                }
            }
        }
        if self.variant == 2 {
            let heading = TEXT_HERO
                .apply_scaled(div().absolute(), scale)
                .left(px(270.5 * scale))
                .top(px(40. * scale))
                .whitespace_nowrap()
                .font(title_font(gpui_kit::FontWeight::BOLD))
                .child(self.title.text(ROUTES[self.target]));
            frame = frame.child(heading);
        }
        column()
            .size_full()
            .items_center()
            .gap_0()
            .bg(c.canvas)
            .text_color(c.text)
            .child(controls.bg(c.surface))
            .child(frame)
    }

    fn slice(
        &self,
        i: usize,
        scale: f32,
        left: f32,
        right: f32,
        zoom: f32,
        dy: f32,
        alpha: f32,
    ) -> Div {
        let pos = |x| px(x * scale);
        let center = (left + right) * 0.5;
        let tile = |x: f32, end: f32, y: f32| {
            div()
                .absolute()
                .left(pos(x).round())
                .top(pos(y).round())
                .w(pos(end).round() - pos(x).round())
                .bottom_0()
                .overflow_hidden()
                .child(
                    img(self.captures[i].clone())
                        .absolute()
                        .left(pos(center * (1. - zoom)) - pos(x).round())
                        .top(pos(BOTTOM * 0.5 * (1. - zoom) + dy) - pos(y).round())
                        .w(pos(RIGHT * zoom))
                        .h(pos(BOTTOM * zoom))
                        .object_fit(ObjectFit::Fill)
                        .opacity(alpha),
                )
        };
        if self.variant == 2 && left == RAIL {
            // Omit the baked title, preserving the neighboring tabs. The shared
            // title layer is drawn once, on its own uninterrupted timeline.
            let edge = if i == 0 { 352. } else { 424. };
            div()
                .absolute()
                .inset_0()
                .child(tile(left, edge, 86.))
                .child(tile(edge, right, 0.))
        } else {
            tile(left, right, 0.)
        }
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
