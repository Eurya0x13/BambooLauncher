import runpy
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

collector = runpy.run_path(
    str(Path(__file__).resolve().parents[3] / "scripts/android/collect-debug.py"))


class DebugCollectorTest(unittest.TestCase):
    def test_secrets(self):
        for line in ('--accessToken secret', '--accessToken=secret', 'access_token=secret&x=1',
                     '{"refreshToken":"secret"}', 'Authorization: Bearer secret',
                     'client_secret="secret with spaces"', 'password: secret'):
            with self.subTest(line=line):
                self.assertNotIn("secret", collector["redact_text"](line).split("=")[-1])

    def test_only_diagnostic_files_by_default(self):
        adb = Mock()
        base = "/sdcard/Android/data/example.app/files/"
        adb.shell.return_value = "".join(
            f"1\t10\t{base}{name}\n" for name in
            ["runtime-env.txt", "mobilegl.log", "room.log", "../mobilegl.log", "logs/latest.log"])
        adb.pull_bytes.return_value = (b"access_token=secret", "ok")
        files, _ = collector["discover_and_pull_game_logs"](adb, "example.app")

        self.assertEqual(set(files), {"game-logs/runtime-env.txt", "game-logs/mobilegl.log"})
        self.assertNotIn(b"secret", b"".join(files.values()))

    @patch("subprocess.Popen")
    def test_watch_preserves_buffer(self, popen):
        adb = Mock()
        adb._base_cmd.return_value = ["adb"]
        adb.shell.return_value = "12-16 13:40:30.000"
        popen.return_value.stdout = []
        recorder = collector["LiveLogcatRecorder"](adb)

        recorder.start()
        recorder.stop()
        adb.run.assert_not_called()
        self.assertIn(adb.shell.return_value, popen.call_args.args[0])

    def test_thread_windows_require_matching_identity_and_counters(self):
        sample = collector["ThreadSample"](42, 10.0, -10, "3-7", "Render thread", (100, 200, 1))
        updated = sample._replace(uptime=12.25, counters=(1000100, 2000200, 4))
        first = {i: sample for i in range(4)}
        second = {0: updated, 1: updated._replace(start=43), 2: updated._replace(counters=None),
                  3: updated._replace(counters=(0, 200, 2)), 4: updated}
        report = collector["format_thread_delta"](first, second)

        self.assertIn("skipped=4", report)
        self.assertEqual(report.splitlines()[-1].split(),
                         ["0", "-10", "3-7", "1.00", "2.00", "3", "2.25", "Render", "thread"])

    def test_maps_retries_denied_read_and_keeps_only_library_names(self):
        adb = Mock()
        adb.run.side_effect = [Mock(returncode=1), Mock(returncode=0, stdout=(
            "1-2 r-xp 0 00:01 2 /private/path/libMobileGL.so\n"
            "3-4 r--p 0 00:01 3 /private/path/world.dat\n"))]
        result = collector["try_collect_maps"](adb, "example.app", 123)

        self.assertIn("RUN-AS", result)
        self.assertIn("libMobileGL.so", result)
        self.assertNotIn("private", result)
        self.assertNotIn("world.dat", result)
