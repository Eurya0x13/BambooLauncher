import hashlib
import io
import os
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts/build-platform"))
import prepare


def crate(filename="src/lib.rs"):
    data = io.BytesIO()
    with tarfile.open(fileobj=data, mode="w:gz") as archive:
        for name, content in [
            ("Cargo.toml", b'[package]\nname = "example"\nversion = "1.0.0"\n'),
            (filename, b"original\n"),
        ]:
            member = tarfile.TarInfo(f"example-1.0.0/{name}")
            member.size = len(content)
            archive.addfile(member, io.BytesIO(content))
    return data.getvalue()


class VendorTests(unittest.TestCase):
    def setUp(self):
        target = ROOT / "target"
        target.mkdir(exist_ok=True)
        tmp = tempfile.TemporaryDirectory(dir=target)
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.home = self.root / "cargo-home"
        env = patch.dict(os.environ, CARGO_HOME=str(self.home))
        env.start()
        self.addCleanup(env.stop)
        vendor = self.root / "vendor"
        vendor.mkdir()
        self.patch = vendor / "example.patch"
        self.patch.write_bytes(
            b"--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-original\n+patched\n"
        )
        self.data = crate()
        checksum = hashlib.sha256(self.data).hexdigest()
        (vendor / "sources.toml").write_text(
            f'[example]\nversion = "1.0.0"\nsha256 = "{checksum}"\npatch = "example.patch"\n'
        )
        cache = self.root / "target/vendor"
        self.archive = cache / "archives/example-1.0.0.crate"
        self.source = cache / "sources/example/src/lib.rs"

    def test_reuse_cargo_archive_and_preserve_warm_source(self):
        local = self.home / "registry/cache/index" / self.archive.name
        local.parent.mkdir(parents=True)
        local.write_bytes(self.data)
        prepare.prepare(self.root, offline=True)
        self.assertEqual(self.source.read_bytes(), b"patched\n")
        self.assertEqual(self.archive.read_bytes(), self.data)
        self.assertEqual(local.read_bytes(), self.data)
        original = self.source.stat()
        with patch.object(prepare, "unpack", side_effect=AssertionError):
            prepare.prepare(self.root, offline=True)
        self.assertEqual(self.source.stat().st_mtime_ns, original.st_mtime_ns)

    def test_repatch_and_restore_missing_or_changed_files(self):
        self.archive.parent.mkdir(parents=True)
        self.archive.write_bytes(self.data)
        prepare.prepare(self.root, offline=True)
        self.patch.write_bytes(self.patch.read_bytes().replace(b"+patched", b"+updated"))
        prepare.prepare(self.root, offline=True)
        self.assertEqual(self.source.read_bytes(), b"updated\n")
        self.source.unlink()
        prepare.prepare(self.root, offline=True)
        self.assertEqual(self.source.read_bytes(), b"updated\n")
        self.source.write_bytes(b"corrupt")
        prepare.prepare(self.root, offline=True)
        self.assertEqual(self.source.read_bytes(), b"updated\n")

    def test_conflict_preserves_previous_source(self):
        self.archive.parent.mkdir(parents=True)
        self.archive.write_bytes(self.data)
        prepare.prepare(self.root, offline=True)
        self.patch.write_bytes(self.patch.read_bytes().replace(b"-original", b"-missing"))
        with self.assertRaisesRegex(SystemExit, "example.patch"):
            prepare.prepare(self.root, offline=True)
        self.assertEqual(self.source.read_bytes(), b"patched\n")

    @patch("urllib.request.urlopen")
    def test_verify_download_before_publishing(self, request):
        self.archive.parent.mkdir(parents=True)
        self.archive.write_bytes(b"broken cache")
        with self.assertRaisesRegex(SystemExit, "offline"):
            prepare.prepare(self.root, offline=True)
        request.assert_not_called()
        request.return_value = io.BytesIO(b"broken download")
        with self.assertRaisesRegex(SystemExit, "SHA-256"):
            prepare.prepare(self.root, offline=False)
        self.assertFalse(self.source.exists())
        request.return_value = io.BytesIO(self.data)
        prepare.prepare(self.root, offline=False)
        self.assertEqual(self.archive.read_bytes(), self.data)
        self.assertEqual(self.source.read_bytes(), b"patched\n")

    def test_archive_cannot_escape(self):
        self.archive.parent.mkdir(parents=True)
        self.archive.write_bytes(crate("../escape"))
        with self.assertRaisesRegex(ValueError, "invalid crate path"):
            prepare.unpack(self.archive, self.root)
