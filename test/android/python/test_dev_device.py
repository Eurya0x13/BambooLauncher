import hashlib
from pathlib import Path
import runpy
import shlex
import subprocess
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]
MODULE = runpy.run_path(str(ROOT / "scripts/android/dev_device.py"))
Device = MODULE["Device"]
PACKAGE = MODULE["PACKAGE"]
RUN = subprocess.run


class DeviceTest(unittest.TestCase):
    def setUp(self):
        (ROOT / "target").mkdir(exist_ok=True)
        temp = tempfile.TemporaryDirectory(dir=ROOT / "target")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.private = self.root / "files/bamboo-dev"
        self.apk = self.root / "development shell.apk"
        self.apk.write_bytes(b"shell")
        self.remote = "/data/app/ab$c='test'/base.apk"
        self.remote_id = "34:45:46:47:48"
        self.hash = hashlib.sha256(self.apk.read_bytes()).hexdigest()
        self.lib = self.root / "launcher.so"
        self.lib.write_bytes(bytes(range(256)) * 1024)
        self.digest = hashlib.sha256(self.lib.read_bytes()).hexdigest()
        self.device = Device("abc:123")
        self.commands = []
        self.pid = "12"
        self.busy = ""
        self.services = "ACTIVITY MANAGER SERVICES\n  (nothing)"
        self.logs = "loaded bundled"
        self.maps = None
        self.started = False
        mock = patch("subprocess.run", side_effect=self.adb)
        mock.start()
        self.addCleanup(mock.stop)

    def adb(self, command, **kwargs):
        self.assertEqual(command[:3], ["adb", "-s", "abc:123"])
        if command[3] == "install":
            self.assertEqual(command[4:], ["-r", str(self.apk)])
            return subprocess.CompletedProcess(command, 0, b"Success\n", b"")
        self.assertEqual(command[3:5], ["shell", "-T"])
        args = shlex.split(command[5])
        self.commands.append(args)
        if args[:4] == ["run-as", PACKAGE, "sh", "-c"]:
            self.assertEqual(len(args), 5)
            return RUN(args[2:], cwd=self.root, **kwargs)
        if args == ["pm", "path", PACKAGE]:
            output = f"package:{self.remote}"
        elif args == ["stat", "-c", "%d:%i:%s:%Y:%Z", self.remote]:
            output = self.remote_id
        elif args == ["sha256sum", self.remote]:
            output = f"{self.hash}  {self.remote}"
        elif args == ["run-as", PACKAGE, "id", "-u"]:
            output = "10123"
        elif args[:3] == ["run-as", PACKAGE, "grep"]:
            self.assertEqual(args[3:], ["-F", "libbamboo_launcher", "/proc/48/maps"])
            if self.maps is None:
                return subprocess.CompletedProcess(command, 2, b"", b"Permission denied")
            output = self.maps
        elif args[:2] == ["sh", "-c"]:
            process = args[2].split()[1]
            if process == PACKAGE:
                output = self.pid
            else:
                output = "36" if process == PACKAGE + self.busy else ""
        elif args[:3] == ["dumpsys", "activity", "services"]:
            output = self.services
        elif args == ["am", "force-stop", PACKAGE]:
            self.pid = ""
            output = ""
        elif args[0] == "date":
            output = "12-24 12:00:00.000"
        elif args == ["am", "start", "-W", "-n", f"{PACKAGE}/.LauncherActivity"]:
            self.started = True
            self.pid = "48"
            output = "Status: ok"
        elif args[0] == "logcat":
            self.assertIn("--pid=48", args)
            self.assertIn("12-24 12:00:00.000", args)
            self.assertIn("BambooDev:I", args)
            output = self.logs
        else:
            self.fail(args)
        return subprocess.CompletedProcess(command, 0, output.encode(), b"")

    def test_install_and_match_exact_base_apk(self):
        self.device.install(self.apk)
        self.device.require_shell(self.apk)
        self.assertIn(["run-as", PACKAGE, "id", "-u"], self.commands)
        self.device.require_shell(self.apk)
        self.assertEqual(self.commands.count(["sha256sum", self.remote]), 1)
        self.hash = "d" * 64
        self.remote_id = "34:55:46:47:48"
        with self.assertRaisesRegex(RuntimeError, "differs"):
            self.device.require_shell(self.apk)
        self.remote_id = "34:45:46:47:48"
        self.apk.write_bytes(b"replacement")
        with self.assertRaisesRegex(RuntimeError, "differs"):
            self.device.require_shell(self.apk)

    def test_upload_binary_and_tokens_independently(self):
        self.device.publish_tokens(b"old")
        pending = self.private / "pending"
        pending.touch()
        self.device.publish_library(self.lib, self.digest)
        self.assertFalse(pending.exists())
        self.assertEqual(self.private.stat().st_mode & 0o777, 0o700)
        library = self.private / f"libbamboo_launcher-{self.digest}.so"
        active = self.private / "active"
        tokens = self.private / "tokens.toml"
        self.assertEqual(active.read_bytes(), f"{self.digest}\n".encode())
        self.assertEqual(self.lib.read_bytes(), library.read_bytes())
        self.device.publish_tokens(b"new\n")
        self.assertEqual(tokens.read_bytes(), b"new\n")
        for file in (library, active, tokens):
            self.assertEqual(file.stat().st_mode & 0o777, 0o400)
        pending.touch()
        self.device.clear_library()
        self.assertFalse(active.exists() or pending.exists())
        self.assertTrue(library.exists() and tokens.exists())
        self.device.clear_tokens()
        self.assertFalse(tokens.exists())

    def test_corrupt_upload_preserves_last_release(self):
        self.device.publish_library(self.lib, self.digest)
        before = set(self.private.iterdir())
        self.lib.write_bytes(b"truncated")
        with self.assertRaisesRegex(RuntimeError, "SHA-256"):
            self.device.publish_library(self.lib, self.digest)
        self.assertEqual(before, set(self.private.iterdir()))
        self.assertEqual((self.private / "active").read_text(), self.digest + "\n")
        library = self.private / f"libbamboo_launcher-{self.digest}.so"
        self.assertEqual(hashlib.sha256(library.read_bytes()).hexdigest(), self.digest)

    def test_invalid_arguments_never_reach_shell(self):
        with self.assertRaises(RuntimeError):
            Device("")
        with self.assertRaises(RuntimeError):
            self.device.publish_library(self.lib, "0" * 63 + ";")
        with self.assertRaises(RuntimeError):
            self.device.prune("../")
        self.assertFalse(self.commands)

    def test_refuse_active_game_room_or_download_before_stopping(self):
        for self.busy in (":game", ":terracotta", ""):
            self.services = "" if self.busy else "isForeground=true"
            with self.assertRaises(RuntimeError):
                self.device.restart("bundled")
            with self.assertRaises(RuntimeError):
                self.device.install(self.apk)
        self.assertNotIn(["am", "force-stop", PACKAGE], self.commands)

    def test_confirm_fresh_process_and_reject_fallback(self):
        self.device.restart("bundled")
        self.assertTrue(self.started)
        self.pid = "12"
        with self.assertRaisesRegex(RuntimeError, "loaded bundled"):
            self.device.restart(self.digest)
        self.pid = "12"
        self.logs = f"loaded {self.digest}"
        self.device.restart(self.digest)

    def test_confirm_actual_executable_without_logcat_and_reject_mixed_libraries(self):
        self.logs = ""
        line = "1000-2000 r-xp 001000 fd:08 123 "
        path = f"/data/data/{PACKAGE}/files/bamboo-dev/libbamboo_launcher-{self.digest}.so"
        self.maps = line + path
        self.device.restart(self.digest)
        self.assertFalse(any(cmd[0] == "logcat" for cmd in self.commands))
        self.pid = "12"
        self.maps += "\n" + line + "/data/app/x/lib/arm64/libbamboo_launcher.so"
        with self.assertRaisesRegex(RuntimeError, "Multiple launcher"):
            self.device.restart(self.digest)

    def test_startup_marker_or_dead_process_prevents_confirmation(self):
        self.device.publish_library(self.lib, self.digest)
        self.logs = f"loaded {self.digest}"
        pending = self.private / "pending"
        pending.touch()
        with patch("time.monotonic", side_effect=[0, 0, 16]), patch("time.sleep"):
            with self.assertRaisesRegex(RuntimeError, "Could not confirm"):
                self.device.restart(self.digest)
        self.assertTrue(pending.exists())
        self.pid = "12"
        with patch("time.sleep", side_effect=lambda _: setattr(self, "pid", "")):
            with self.assertRaisesRegex(RuntimeError, "exited"):
                self.device.restart(self.digest)

    def test_prune_skips_foreign_files_and_checks_selection(self):
        self.device.publish_library(self.lib, self.digest)
        current = self.private / f"libbamboo_launcher-{self.digest}.so"
        old = self.private / f"libbamboo_launcher-{'a' * 64}.so"
        old.write_bytes(b"old")
        old.chmod(0o400)
        for name in ("other.so", "libbamboo_launcher-aa.so", f"libbamboo_launcher-{'X' * 64}.so"):
            (self.private / name).touch(mode=0o400)
        (self.private / f"libbamboo_launcher-{'b' * 64}.so").symlink_to(old)
        (self.private / f"libbamboo_launcher-{'c' * 64}.so").touch(mode=0o600)
        before = set(self.private.iterdir())
        self.device.prune("bundled")
        self.device.prune("e" * 64)
        self.assertEqual(set(self.private.iterdir()), before)
        pending = self.private / "pending"
        pending.touch()
        self.device.prune(self.digest)
        self.assertTrue(old.exists())
        pending.unlink()
        self.device.prune(self.digest)
        self.assertEqual(set(self.private.iterdir()), before - {old})
        self.device.clear_library()
        self.device.prune("bundled")
        expected = before - {old, current, self.private / "active"}
        self.assertEqual(set(self.private.iterdir()), expected)
