"""Check command boundaries without ever running an ADB or Cargo command."""

from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[3]
with patch.object(sys, "path", [str(ROOT / "scripts/android"), *sys.path]):
    import dev_shell


class ShellTest(unittest.TestCase):
    def setUp(self):
        target = ROOT / "target"
        target.mkdir(exist_ok=True)
        directory = tempfile.TemporaryDirectory(dir=target)
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.apk = self.root / "apk" / dev_shell.APK_NAME
        self.apk.parent.mkdir()
        with ZipFile(self.apk, "w") as archive:
            for library in ("bootstrap", "launcher"):
                archive.writestr(f"lib/arm64-v8a/libbamboo_{library}.so", b"library")
        self.device = Mock(spec=dev_shell.Device)
        self.build = Mock()
        for name, value in (("VALIDATION", self.root), ("build", self.build)):
            guard = patch.object(dev_shell, name, value)
            guard.start()
            self.addCleanup(guard.stop)

    def invoke(self, *args):
        options = dev_shell.arguments(["--serial", "test", *map(str, args)])
        dev_shell.deploy(options, self.device)

    def test_install_is_the_only_apk_build(self):
        self.invoke("install")
        self.build.assert_called_once_with("--dev-shell")
        self.device.install.assert_called_once_with(self.apk)
        self.device.require_shell.assert_called_once_with(self.apk)
        self.device.restart.assert_called_once_with("bundled")

    def test_updates_never_package_or_install(self):
        digest = "b" * 64
        with patch.object(dev_shell, "library_digest", return_value=digest):
            self.invoke("update")
            self.invoke("update", "--no-build")
        self.build.assert_called_once_with("--launcher-only")
        self.device.install.assert_not_called()
        self.device.publish_library.assert_called_with(
            self.root / "dev-shell/libbamboo_launcher.so", digest
        )
        self.device.restart.assert_called_with(digest)
        self.device.prune.assert_called_with(digest)

    def test_rejected_launch_keeps_the_previous_artifact(self):
        self.device.restart.side_effect = RuntimeError("wrong digest")
        with patch.object(dev_shell, "library_digest", return_value="a" * 64):
            with self.assertRaisesRegex(RuntimeError, "wrong digest"):
                self.invoke("update", "--no-build")
        self.build.assert_not_called()
        self.device.prune.assert_not_called()

    def test_token_changes_do_not_restart(self):
        file = self.root / "preview.toml"
        file.write_bytes(b'[theme.light]\naccent = "#FF5500"\n')
        self.invoke("tokens", file)
        self.invoke("reset-tokens")
        self.device.publish_tokens.assert_called_once_with(file.read_bytes())
        self.device.clear_tokens.assert_called_once_with()
        self.device.install.assert_not_called()
        self.device.restart.assert_not_called()
        self.build.assert_not_called()

    def test_watch_waits_for_stable_changes_after_an_incomplete_write(self):
        original = b"[theme.light]"
        changed = b"[theme.dark]"
        reads = [original, original, ValueError("incomplete"), changed, original, changed, changed]
        with patch.object(dev_shell, "read_tokens", side_effect=reads) as read:
            with patch.object(dev_shell.time, "sleep"):
                updates = dev_shell.watch_tokens(self.root / "preview.toml")
                self.assertEqual(next(updates), original)
                self.assertEqual(next(updates), changed)
                self.assertEqual(read.call_count, len(reads))

    def test_malformed_or_oversized_data_never_reaches_device(self):
        file = self.root / "preview.toml"
        for data in (b"[incomplete", b"", b"x=1\n#" + bytes(128 * 1024)):
            file.write_bytes(data)
            with self.assertRaises((ValueError, RuntimeError)):
                self.invoke("tokens", file)
        self.device.publish_tokens.assert_not_called()
        self.build.assert_not_called()

    def test_validation_apk_and_unrelated_device_are_rejected(self):
        self.device.require_shell.side_effect = RuntimeError("wrong device APK")
        with self.assertRaisesRegex(RuntimeError, "wrong device APK"):
            self.invoke("update")
        with ZipFile(self.apk, "w") as archive:
            archive.writestr("lib/arm64-v8a/libbamboo_launcher.so", b"library")
        with self.assertRaisesRegex(RuntimeError, "bootstrap"):
            self.invoke("update")
        self.device.publish_library.assert_not_called()
        self.build.assert_not_called()

    def test_reset_clears_only_development_overrides(self):
        self.invoke("reset")
        self.device.clear_tokens.assert_called_once_with()
        self.device.clear_library.assert_called_once_with()
        self.device.restart.assert_called_once_with("bundled")
        self.device.install.assert_not_called()
        self.build.assert_not_called()


if __name__ == "__main__":
    unittest.main()
