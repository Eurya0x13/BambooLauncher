"""Set BAMBOO_QA_EMULATOR to an isolated emulator with LauncherActivity in front."""

import os
import re
import subprocess
import time
import unittest
import xml.etree.ElementTree as ET


SERIAL = os.environ.get("BAMBOO_QA_EMULATOR")
PACKAGE = "com.eurya0x13.bamboo.launcher"


@unittest.skipUnless(SERIAL, "requires a foreground launcher on an isolated Android emulator")
class LauncherAccessibilityTest(unittest.TestCase):
    def adb(self, *args):
        return subprocess.check_output(
            ["adb", "-s", SERIAL, *args], timeout=60, text=True
        ).strip()

    def test_accesskit_survives_client_disconnect(self):
        self.assertRegex(SERIAL, r"^emulator-[0-9]+$")
        self.assertEqual(self.adb("shell", "getprop", "ro.kernel.qemu"), "1")
        pid = self.adb("shell", "pidof", "-s", PACKAGE)
        self.assertTrue(pid.isdecimal())
        controls = False
        for _ in range(5):
            focus = self.adb("shell", "dumpsys", "window")
            self.assertRegex(focus, rf"mCurrentFocus=.*{re.escape(PACKAGE)}/.*LauncherActivity")

            # The initial dump can finish before GPUI publishes its first virtual tree.
            dump = self.adb("exec-out", "uiautomator", "dump", "/dev/tty")
            xml, end, _ = dump.partition("</hierarchy>")
            self.assertTrue(end, "UiAutomation did not return a hierarchy")
            controls |= any(
                node.get("package") == PACKAGE
                and node.get("class") in ("android.widget.Button", "android.widget.ToggleButton")
                and bool(node.get("content-desc"))
                for node in ET.fromstring(xml + end).iter("node")
            )

            # Leave time for the queued native events to reach the Android UI thread.
            time.sleep(1)
            self.assertEqual(self.adb("shell", "pidof", "-s", PACKAGE), pid)
        self.assertTrue(controls, "no named GPUI controls after reconnecting")
