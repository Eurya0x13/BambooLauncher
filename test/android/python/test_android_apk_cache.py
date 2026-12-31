from hashlib import sha256
import runpy
from pathlib import Path
import tempfile
import unittest
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile


ROOT = Path(__file__).resolve().parents[3]
APK = runpy.run_path(str(ROOT / "scripts/android/package-apk.py"))


class ApkCacheTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(dir=ROOT / "target")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def test_guest_library_must_match_the_runtime_catalog_after_strip(self):
        library = self.root / "libguest_loader.so"
        library.write_bytes(b"original")
        digest = sha256(library.read_bytes()).hexdigest()
        worker = self.root / "worker.jar"
        with ZipFile(worker, "w") as archive:
            archive.writestr("bamboo-glibc/glibc-libs.tsv", f"ld.so\t{library.name}\t{digest}\n")
        APK["verify_guest_images"](worker, self.root)
        library.write_bytes(b"stripped")
        with self.assertRaisesRegex(ValueError, "libguest_loader"):
            APK["verify_guest_images"](worker, self.root)

    def test_fast_alignment_after_compressed_and_stored_entries(self):
        apk = self.root / "app.apk"
        source = self.root / "payload"
        source.write_bytes(b"content")

        with ZipFile(apk, "w") as archive:
            archive.writestr("manifest", b"xml", compress_type=ZIP_DEFLATED)

        with ZipFile(apk, "a", compression=ZIP_DEFLATED) as archive:
            for name in ("lib/arm64-v8a/liba.so", "assets/一.tar", "lib/arm64-v8a/libb.so"):
                APK["append_aligned"](archive, source, name)

        with ZipFile(apk) as archive:
            for entry in archive.infolist()[1:]:
                self.assertEqual(entry.compress_type, ZIP_STORED)
                offset = entry.header_offset + len(entry.FileHeader())
                self.assertEqual(offset % (16384 if entry.filename.endswith(".so") else 4), 0)
                self.assertEqual(archive.read(entry), b"content")

    def test_fingerprint_tracks_inputs_without_staging_paths(self):
        source = self.root / "classes.dex"
        source.write_bytes(b"dex")
        key = self.root / "validation.jks"
        key.write_bytes(b"key")
        files = [(source, "classes.dex", ZIP_DEFLATED)]
        fingerprint = APK["fingerprint"]
        expected = fingerprint(files, [key])
        copy = self.root / "another.dex"

        copy.write_bytes(source.read_bytes())
        self.assertEqual(expected, fingerprint([(copy, "classes.dex", ZIP_DEFLATED)], [key]))
        self.assertNotEqual(expected, fingerprint([(copy, "classes.dex", ZIP_STORED)], [key]))
        self.assertNotEqual(expected, fingerprint([(copy, "other.dex", ZIP_DEFLATED)], [key]))
        source.write_bytes(b"changed")
        self.assertNotEqual(expected, fingerprint(files, [key]))
        source.write_bytes(b"dex")
        key.write_bytes(b"new key")
        self.assertNotEqual(expected, fingerprint(files, [key]))

    def test_changed_or_incomplete_output_is_not_reused(self):
        apk = self.root / "app.apk"
        stamp = self.root / "app.apk.sha256"
        matches = APK["matches"]

        apk.write_bytes(b"apk")
        self.assertFalse(matches(apk, "key"))
        stamp.write_bytes(b"key")
        self.assertFalse(matches(apk, "key"))
        stamp.write_text("key " + APK["digest"](apk))
        self.assertTrue(matches(apk, "key"))
        self.assertFalse(matches(apk, "another"))
        apk.write_bytes(b"broken")
        self.assertFalse(matches(apk, "key"))
