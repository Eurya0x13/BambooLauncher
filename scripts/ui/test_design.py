"""Run with python3 -B -m unittest discover -s scripts/ui -p 'test_*.py'."""

import os
import struct
import tempfile
import unittest
import zlib
from pathlib import Path
from unittest.mock import patch

import capture
from check_design import DEFAULT_SPEC, ROOT, check_geometry, read_contract, rust_issues


class ContractTests(unittest.TestCase):
    def test_current_contract(self):
        check_geometry(read_contract(DEFAULT_SPEC))

    def test_drift_is_rejected(self):
        for path, value in [
            ("space.s4", 17),
            ("space.s1", True),
            ("space.odd", 15),
            ("radius.panel", 1),
            ("typography.body.metrics", [15, 13]),
            ("component_size.menu_row", -1),
            ("breakpoints.filter_one_column", 800),
            ("breakpoints.install_short", 200),
            ("layout.home.recent_touch_columns", 6),
            ("layout.home.recent_tile_limit", False),
            ("component_size.recent_touch_art_height", 90),
            ("component_size.recent_wide_height", 210),
            ("layout.install.desktop_max_width", 300),
            ("layout.install.task_row_height", 24),
            ("controls.android_min_target_dp", 40),
            ("controls.android_height", {"small": 24}),
            ("components.field.desktop_single_line_height", "small"),
            ("components.switch.radius", "pill"),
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
