import tomllib
import unittest
from xml.etree import ElementTree as ET

from release_manifest import A, ROOT, release_manifest, version_code


class AndroidReleaseTest(unittest.TestCase):
    def test_launcher_crates_share_the_release_version(self):
        manifests = [ROOT / "core/Cargo.toml", ROOT / "ui/Cargo.toml"]
        manifests.extend((ROOT / "crates").glob("*/Cargo.toml"))

        for path in manifests:
            with self.subTest(crate=path.parent.name):
                package = tomllib.loads(path.read_text())["package"]
                self.assertEqual(package["version"], {"workspace": True})

    def test_qa_and_release_are_isolated(self):
        workspace = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]
        version = workspace["package"]["version"]
        release = release_manifest(f"v{version}").getroot()
        qa = ET.parse(ROOT / "android/AndroidManifest.xml").getroot()

        self.assertEqual(release.get("package"), qa.get("package"))
        self.assertEqual(release.get(A + "versionName"), version)
        self.assertGreater(int(release.get(A + "versionCode")), int(qa.get(A + "versionCode")))

        for root, debug in ((release, False), (qa, True)):
            app = root.find("application")
            self.assertEqual(app.get(A + "debuggable"), str(debug).lower())
            permissions = {p.get(A + "name") for p in root.findall("uses-permission")}
            self.assertEqual("android.permission.REQUEST_INSTALL_PACKAGES" in permissions,
                             not debug)
            receivers = [r.get(A + "exported") for r in app.findall("receiver")
                         if r.get(A + "name") == ".UpdateInstaller"]
            self.assertEqual(receivers, [] if debug else ["false"])
            profileable = [p.get(A + "shell") for p in app.findall("profileable")]
            self.assertEqual(profileable, [] if debug else ["true"])

    def test_requires_matching_stable_tag_and_monotonic_code(self):
        with self.assertRaises(ValueError):
            release_manifest("v0.0.0-rc.1")

        for version in ("1.2.3-rc", "1.2.3+build", "1.2.1000", "1.1000.0", "2100.0.0", "1.02.3"):
            with self.assertRaises(ValueError):
                version_code(version)

        self.assertLess(version_code("1.999.999"), version_code("2.0.0"))
        self.assertLess(version_code("1.2.999"), version_code("1.3.0"))
