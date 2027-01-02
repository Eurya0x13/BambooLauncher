"""Run with python3 -B -m unittest discover -s scripts/ui -p 'test_*.py'."""

import os
import struct
import tempfile
import unittest
import zlib
from pathlib import Path
from unittest.mock import patch

import capture
from check_design import (
    DEFAULT_SPEC, ROOT, check_geometry, component_issues, component_uses, read_contract,
    recent_shelf_issues, rust_issues,
)


class ContractTests(unittest.TestCase):
    def test_current_contract(self):
        check_geometry(read_contract(DEFAULT_SPEC))

    def test_invalid_spring_cannot_keep_requesting_frames(self):
        for pair in ([0., 1.], [0.36, -0.1], [0.36, 1.1], [float("inf"), 0.8], [0.36]):
            with self.subTest(pair=pair):
                contract = read_contract(DEFAULT_SPEC)
                contract["motion"]["spring"]["pop"] = pair
                with self.assertRaisesRegex(ValueError, "spring"):
                    check_geometry(contract)

    def test_phone_window_baseline(self):
        contract = read_contract(DEFAULT_SPEC)
        self.assertEqual(contract["layout"]["compact"]["phone_viewport"], [800, 360])
        self.assertEqual(contract["desktop"]["initial_client_area"], [1280, 680])

        contract["desktop"]["initial_client_area"] = [800, 360]
        check_geometry(contract)

    def test_drift_is_rejected(self):
        for path, value in [
            ("space.s4", 17),
            ("space.s1", True),
            ("space.odd", 15),
            ("radius.panel", 1),
            ("typography.body.metrics", [15, 13]),
            ("component_size.menu_row", -1),
            ("component_size.sidebar_rail", 300),
            ("layout_measure.island_compact_min", 200),
            ("layout_measure.detail_column_min", 200),
            ("breakpoints.filter_one_column", 800),
            ("breakpoints.install_short", 200),
            ("layout.home.recent_compact_columns", 3),
            ("layout.home.recent_touch_columns", 3),
            ("layout.home.recent_tile_limit", False),
            ("layout.home.recent_tile_min_height", 40),
            ("layout.home.recent_tile_min_height", 85),
            ("component_size.recent_compact_art_height", 90),
            ("component_size.touch_hit", 48),
            ("component_size.recent_wide_height", 210),
            ("layout.install.max_width", 300),
            ("layout.install.task_row_height", 24),
            ("controls.touch_min_target", 40),
            ("breakpoints.compact_height", 400),
            ("breakpoints.compact_width", 540),
            ("layout.compact.main_padding", "unknown"),
            ("layout.regular.main_padding", "unknown"),
            ("desktop.main_padding", "s8"),
            ("android", {"fallback_below_width_dp": 600}),
            ("layout.compact.phone_viewport", [800]),
            ("layout.compact.phone_viewport", [800, 0]),
            ("desktop.initial_client_area", [799, 680]),
            ("desktop.initial_client_area", [1280, 359]),
            ("controls.android_height", {"small": 24}),
            ("components.field.single_line_height", "small"),
            ("components.switch.radius", "pill"),
            ("components.switch.thumb_pressed_size", 31),
            ("components.switch.thumb_off_size", 28),
            ("components.checkbox.stroke", 12),
            ("components.page_control.visible_dots", 0),
            ("components.page_control.inactive_alpha", 1.0),
            ("components.page_control.track_dark_alpha", 0.0),
            ("components.page_control.edge_scale", 0.0),
            ("components.page_control.scrub_scale", 1.6),
            ("component_size.page_pitch", 12),
            ("motion.page_scrub_hold_ms", 0),
            ("motion.haptic_tick_gap_ms", 0),
            ("motion.spring.press_down", [0.22, -0.62]),
            ("motion.spring.press_release", [0.38, -0.62]),
            ("components.linear_track.sweep_fraction", 1.0),
            ("components.linear_track.sweep_fraction", 0.0),
            ("motion.progress_sweep_ms", 0),
            ("components.wave.stroke", 0),
            ("components.wave.wavelength", 8),
            ("components.wave.gap", -1),
            ("motion.morph_rotation_ms", 0),
            ("motion.settle_ms", 0),
            ("components.slider.track_height", 1),
            ("components.slider.handle_height", 80),
            ("components.slider.handle_pressed_width", 12),
            ("components.slider.handle_gap", 0),
            ("components.slider.track_inside_radius", 9),
            ("component_size.settings_row", 40),
            ("component_size.settings_row_supporting", 50),
            ("radius.group_outer", 27),
            ("radius.group_outer", 33),
            ("layout.alert_width", 1000),
        ]:
            with self.subTest(path=path):
                contract = read_contract(DEFAULT_SPEC)
                current = contract
                *parents, key = path.split(".")
                for step in parents:
                    current = current[step]
                current[key] = value
                with self.assertRaises(ValueError):
                    check_geometry(contract)

    def test_reject_inline_values(self):
        for style in [
            ".gap(px(11.))", ".gap_x(units(5.))", ".px(ui_length(px(13.)))",
            ".gap(if compact { px(7.) } else { SPACE_S2 })",
            ".h(ui_length(if short { BUTTON_MEDIUM } else { px(42.) }))",
            ".header_padding(SPACE_S1, px(11.))", ".rounded(gpui_kit::px(9.))",
            ".g2(Curve::Uniform(px(13.)))", ".text_size(rems(1.5))",
            ".line_height(ui_length(px(21.)))", ".size(px(26. * scale))",
            ".fill_height(px(31.))", ".min_w(units(if compact { 42. } else { 80. }))",
            ".max_width(px(104.))", ".p_3()", ".text_xl()", ".rounded_lg()",
            "sized_icon(IconName::Check, px(17.))", "const PANEL_GAP: f32 = 7.;",
        ]:
            with self.subTest(style=style):
                errors = list(rust_issues("// fixture\n" + style))
                self.assertEqual([line for line, _ in errors], [2])

    def test_dynamic_and_semantic_expressions(self):
        ok = """
        // .p(px(3.))
        let text = r#".h(px(8.))"#;
        /* .gap(units(12.)) */
        row().gap(SPACE_S2).size(ui_length(BUTTON_MEDIUM))
            .min_w_0().w(px(available / columns as f32)).h(px(height * scale))
            .py(ui_length(if small { SPACE_S1 } else { SPACE_S2 }))
            .line_height(TEXT_BODY.line_height).rounded_full().g2(Curve::Panel)
        """
        self.assertEqual(list(rust_issues(ok)), [])

    def test_android_branch_is_checked_on_host(self):
        source = '#[cfg(target_os = "android")]\nfn item() { div().gap(\n units(7.)\n); }'
        self.assertEqual(next(rust_issues(source))[0], 2)


def png():
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    header = struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)
    rgb = zlib.compress(bytes([0, 255, 255, 255]))
    return capture.PNG + chunk(b"IHDR", header) + chunk(b"IDAT", rgb) + chunk(b"IEND", b"")


class ScreenshotTests(unittest.TestCase):
    focused = (
        f"mCurrentFocus=Window{{u0 {capture.PACKAGE}/{capture.PACKAGE}.LauncherActivity}}\n"
        f"mFocusedApp=ActivityRecord{{{capture.PACKAGE}/.LauncherActivity}}"
    ).encode()

    def setUp(self):
        target = ROOT / "target"
        target.mkdir(exist_ok=True)
        temp = tempfile.TemporaryDirectory(dir=target)
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def test_invalid_image(self):
        self.assertEqual(capture.validate_png(png()), (1, 1))
        for data in (b"", png()[:30], png()[:-1], png()[:-4] + bytes(4)):
            with self.assertRaises(ValueError):
                capture.validate_png(data)

    @patch("capture.subprocess.check_output")
    def test_android_never_writes_after_switching_apps(self, run):
        run.side_effect = [b"0", self.focused, png(), b"mCurrentFocus=Other"]
        with self.assertRaises(ValueError):
            capture.capture("android", "test", "physical", root=self.root)
        self.assertFalse(list(self.root.rglob("*.png")))

    @patch("capture.subprocess.check_output")
    def test_android_keeps_first_image(self, run):
        run.side_effect = [b"", self.focused, png(), self.focused]
        path, w, h = capture.capture("android", "detail", "phone", root=self.root)
        self.assertEqual((w, h, path.read_bytes()), (1, 1, png()))
        with self.assertRaises(ValueError):
            capture.capture("android", "detail", "phone", root=self.root)
        self.assertEqual(run.call_count, 4)

    @patch("capture.subprocess.check_output")
    def test_reject_emulator_and_paths(self, run):
        for name, device in (("../path", "serial"), ("label", "emulator-5554")):
            with self.assertRaises(ValueError):
                capture.capture("android", name, device, root=self.root)
        run.assert_not_called()
        run.return_value = b"1\n"
        with self.assertRaises(ValueError):
            capture.capture("android", "test", "localhost:5555", root=self.root)

    @patch.dict(os.environ, DISPLAY=":123")
    @patch("capture.subprocess.check_output")
    def test_desktop_only_captures_launcher(self, run):
        run.return_value = b'WM_CLASS(STRING) = "other"'
        with self.assertRaises(ValueError):
            capture.capture("desktop", "wrong", 1, root=self.root)
        self.assertEqual(run.call_count, 1)
        window = b'WM_CLASS(STRING) = "com.eurya0x13.BambooLauncher"'
        run.side_effect = [window, png(), window]
        path, _, _ = capture.capture("desktop", "right", 1, root=self.root)
        self.assertEqual(path.read_bytes(), png())


class ComponentBoundaryTests(unittest.TestCase):
    forbidden = ["gpui_kit::base", "gpui_kit::component"]

    def test_recent_shelf_rejects_a_second_table_at_any_breakpoint(self):
        shelf = Path("ui/src/desktop/home/shelf.rs")
        branch = shelf.with_suffix("") / "tablet.rs"
        widgets = Path("crates/ui-widgets/src/list/table.rs")
        code = "// uniform_list\nif compact { gpui_kit::uniform_list(id, count, rows) }"
        for path in (shelf, branch):
            self.assertEqual([n for n, _ in recent_shelf_issues(path, code)], [2])
        home = Path("ui/src/desktop/home.rs")
        self.assertTrue(list(recent_shelf_issues(home, "self.sync_tablet(m)")))
        self.assertTrue(list(recent_shelf_issues(widgets, "pub struct TableRow {}")))
        self.assertTrue(list(recent_shelf_issues(shelf, "view_switch(choices)")))
        self.assertEqual(list(recent_shelf_issues(shelf, 'Rail::new(m, count); "TableRow"')), [])
        self.assertEqual(list(recent_shelf_issues(Path("ui/src/desktop/instances.rs"), code)), [])

    def test_raw_and_grouped_imports(self):
        code = """
            use gpui_kit::{App, component::{Button as Raw, Label}, base as primitive};
            use gpui_kit::base::slider::Slider;
        """
        self.assertCountEqual(
            list(component_uses(code, self.forbidden)),
            [
                (2, "gpui_kit::component::{Button,Label}"),
                (2, "gpui_kit::base"),
                (3, "gpui_kit::base::slider::Slider"),
            ],
        )

    def test_comments_and_strings_do_not_create_exceptions(self):
        code = '''
            // Button::animated()
            /* gpui_kit::base::Slider */
            let example = r#"rgb(0x12) Button::animated()"#;
            let label = "gpui_kit::component::Button";
        '''
        self.assertEqual(list(component_uses(code, self.forbidden)), [])

    def test_style_and_button_alias(self):
        code = """use design::Button as Local;
fn page() {
    let gap = px(7.);
    row().gap(gap).bg(rgb(0x000000));
    Local::animated();
}
fn other() { row().gap(gap); }
"""
        self.assertCountEqual(
            list(component_uses(code, self.forbidden)),
            [(4, "local-size page"), (4, "color page"), (5, "animated page")],
        )

    def test_exception_cannot_expand_or_move(self):
        def check(code):
            return list(component_issues("a.rs", code, [], ["a.rs animated page"]))

        self.assertEqual(check("fn page() { Button::animated(); }"), [])
        self.assertEqual(
            check("fn page() { Button::animated(); Button::animated(); }"),
            [(1, "animated page")],
        )
        self.assertEqual(
            check("fn other() { Button::animated(); }"),
            [(1, "animated other"), (1, "remove obsolete exception a.rs animated page")],
        )
