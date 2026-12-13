import hashlib
import io
import json
from pathlib import Path
import runpy
import tarfile
import tempfile
import unittest


SCRIPTS = Path(__file__).resolve().parents[3] / "scripts/android"
RUNTIMES = runpy.run_path(str(SCRIPTS / "prepare-runtimes.py"))


class AndroidCarrierTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.cache = self.root / "cache"
        self.cache.mkdir()
        for major in (8, 17, 21, 25):
            self.make_runtime(major)

    def make_runtime(self, major, **changes):
        folder = self.root / "dist"
        folder.mkdir(parents=True, exist_ok=True)
        name = f"jre{major}-android-arm64"
        archive = folder / f"{name}.tar.xz"
        manifest = folder / f"{name}.guest.json"
        lib = "lib/aarch64" if major == 8 else "lib"
        profile = dict.fromkeys(RUNTIMES["REQUIRED"], 1)
        profile.update(major=major, abi="arm64-v8a")
        with tarfile.open(archive, "w:xz", preset=0) as tar:
            for key, path in [
                ("libjava", f"{lib}/libjava.so"),
                ("libjvm", f"{lib}/server/libjvm.so"),
                ("classes", "lib/rt.jar" if major == 8 else "lib/modules"),
            ]:
                content = f"{major}/{path}".encode()
                entry = tarfile.TarInfo("./" + path)
                entry.size = len(content)
                tar.addfile(entry, io.BytesIO(content))
                profile[key] = hashlib.sha256(content).hexdigest()
        profile.update(changes)
        manifest.write_text(json.dumps(profile))
        (folder / "SHA256SUMS").write_text("".join(
            f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n"
            for path in sorted(folder.glob("jre*-android-arm64.*"))
        ))
        return archive

    def test_both_jre_layouts_produce_one_arm64_catalog(self):
        RUNTIMES["prepare"](self.root / "dist", self.cache)
        rows = (self.cache / "runtimes.sha256").read_text().splitlines()
        self.assertEqual([line.split()[1] for line in rows],
                         [f"jre{v}-android-arm64.tar.xz" for v in (8, 17, 21, 25)])
        for row in rows:
            digest, name = row.split()
            self.assertEqual(digest, hashlib.sha256((self.cache / name).read_bytes()).hexdigest())

    def test_explicit_local_template_for_split_builds(self):
        for major in (8, 17, 21, 25):
            folder = self.root / f"jdk-{major}"
            folder.mkdir()
            for path in (self.root / "dist").glob(f"jre{major}-android-arm64.*"):
                path.rename(folder / path.name)
            (folder / "SHA256SUMS").write_text("".join(
                f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n"
                for path in folder.glob("jre*")
            ))
        RUNTIMES["prepare"](self.root / "jdk-{major}", self.cache)
        self.assertEqual(len((self.cache / "runtimes.sha256").read_text().splitlines()), 4)

    def test_old_router_does_not_replace_working_cache(self):
        self.make_runtime(25, guest_carrier_router=0, guest_env_router=1)
        catalog = self.cache / "runtimes.sha256"
        catalog.write_text("previous")
        with self.assertRaisesRegex(ValueError, "guest_carrier_router"):
            RUNTIMES["prepare"](self.root / "dist", self.cache)
        self.assertEqual(list(self.cache.iterdir()), [catalog])
        self.assertEqual(catalog.read_text(), "previous")

    def test_rejects_mixed_libraries_and_wrong_architecture(self):
        for key in ("libjava", "libjvm", "classes", "abi"):
            with self.subTest(key=key):
                self.make_runtime(8, **{key: "mismatched"})
                with self.assertRaisesRegex(ValueError, "digest mismatch|Wrong BambooJDK"):
                    RUNTIMES["prepare"](self.root / "dist", self.cache)

    def test_rejects_corrupt_archive(self):
        self.make_runtime(17).write_bytes(b"partial")
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            RUNTIMES["prepare"](self.root / "dist", self.cache)
