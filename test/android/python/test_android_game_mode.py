import unittest
from pathlib import Path
from xml.etree import ElementTree


class GameModePolicyTest(unittest.TestCase):
    def test_game_classification_keeps_platform_interventions(self):
        manifest = Path(__file__).resolve().parents[3] / "android/AndroidManifest.xml"
        app = ElementTree.parse(manifest).find("application")
        android = "{http://schemas.android.com/apk/res/android}"

        self.assertEqual(app.get(android + "appCategory"), "game")

        # Both the legacy metadata and Android 13+ XML can supersede OEM policy.
        metadata = {entry.get(android + "name") for entry in app.findall("meta-data")}
        self.assertNotIn("android.game_mode_config", metadata)
        self.assertNotIn("com.android.app.gamemode.performance.enabled", metadata)
        self.assertNotIn("com.android.app.gamemode.battery.enabled", metadata)
