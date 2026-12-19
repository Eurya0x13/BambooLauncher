import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import build_cache


ROOT = Path(__file__).resolve().parents[3]
SCRIPTS = ROOT / "scripts/android"


class BuildCacheTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(dir=ROOT / "target")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        env = patch.dict(os.environ, BAMBOO_FAST_CACHE=str(self.root / "cache"))
        env.start()
        self.addCleanup(env.stop)

    def test_digest_uses_inode_and_ctime_even_when_mtime_restored(self):
        payload = self.root / "runtime.tar.xz"
        payload.write_bytes(b"a" * (1024 * 1024))
        old = payload.stat()
        first = build_cache.digest(payload)

        with patch("hashlib.file_digest", side_effect=AssertionError("read unchanged payload")):
            self.assertEqual(first, build_cache.digest(payload))

        payload.write_bytes(b"b" * old.st_size)
        os.utime(payload, ns=(old.st_atime_ns, old.st_mtime_ns))
        self.assertNotEqual(first, build_cache.digest(payload))

    def test_invalidation_and_failed_build(self):
        script = self.root / "build.sh"
        script.write_text("""set -eu
script_dir=$1
source "$script_dir/build-cache.sh"
stage_end() { echo "$1"; }
produce() {
    cat src/*.c > "$products/lib.so"
    if [[ -e fail ]]; then exit 7; fi
}
cached_stage game produce src change.patch tools
""")
        sources = self.root / "src"
        sources.mkdir()
        files = [sources / "one.c", self.root / "change.patch", self.root / "tools"]
        for path in files:
            path.write_text("a")

        def run(status=0):
            result = subprocess.run(["bash", script, SCRIPTS], cwd=self.root,
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, status, result.stderr)
            return result.stdout.strip()

        self.assertEqual(run(), "game.miss")

        for path in [*files, sources / "two.c"]:
            self.assertEqual(run(), "game.hit")
            path.write_text("b")
            self.assertEqual(run(), "game.miss")

        script.write_text(script.read_text() + "# changed recipe\n")
        self.assertEqual(run(), "game.miss")
        (self.root / "cache/game/files/lib.so").write_text("bad")
        (self.root / "fail").touch()
        self.assertEqual(run(7), "game.miss")
        (self.root / "fail").unlink()
        self.assertEqual(run(), "game.miss")
        self.assertEqual(run(), "game.hit")

    def test_concurrency(self):
        for cpus, memory in [(4, 4096), (16, 12288), (64, 32768)]:
            rust, native, room = build_cache.jobs(cpus, memory)
            self.assertLessEqual(max(rust + 2 * native, room), min(cpus, memory // 512))
        self.assertEqual(build_cache.jobs(16, 9216), (6, 4, 4))
        self.assertEqual(build_cache.jobs(1, 384), (1, 1, 1))
