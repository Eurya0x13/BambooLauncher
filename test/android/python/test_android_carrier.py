import hashlib
import io
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch


SCRIPTS = Path(__file__).resolve().parents[3] / "scripts/android"
with patch.object(sys, "path", [str(SCRIPTS), *sys.path]):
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

    def release_env(self):
        curl = self.root / "curl"
        curl.write_text("""#!/bin/bash
set -eu
while [[ $1 != https:* ]]; do shift; done
echo "$1" >> "$FIXTURE/calls"
test "$2" = -o
cp "$FIXTURE/dist/${1##*/}" "$3"
""")
        curl.chmod(0o755)

        return {
            "PATH": f"{self.root}:{os.environ['PATH']}",
            "FIXTURE": str(self.root),
            "BAMBOO_JDK_RELEASE": "fixture",
            "BAMBOO_JDK_SUMS_SHA256": RUNTIMES["digest"](self.root / "dist/SHA256SUMS"),
        }

    def run_release(self, env, success=True):
        result = subprocess.run(
            ["bash", SCRIPTS / "prepare-runtimes.sh", self.cache],
            env=env, capture_output=True, text=True,
        )
        self.assertEqual(result.returncode == 0, success, result.stderr)

    def test_release_reuses_offline_cache_and_repairs_one_archive(self):
        env = self.release_env()
        calls = self.root / "calls"
        self.run_release(env)
        self.assertEqual(len(calls.read_text().splitlines()), 9)
        dist = self.root / "dist"
        dist.rename(self.root / "offline")
        self.run_release(env)
        self.assertEqual(len(calls.read_text().splitlines()), 9)
        name = "jre8-android-arm64.tar.xz"
        cached = self.cache / ".releases" / env["BAMBOO_JDK_SUMS_SHA256"] / name
        cached.write_bytes(b"broken")
        self.run_release(env, success=False)
        self.assertEqual((self.cache / name).read_bytes(),
                         (self.root / "offline" / name).read_bytes())
        (self.root / "offline").rename(dist)
        calls.unlink()
        self.run_release(env)
        self.assertEqual(calls.read_text().splitlines(), [
            f"https://github.com/Eurya0x13/BambooJDK/releases/download/fixture/{name}"
        ])

    def test_partial_override_and_wrong_release_digest_fail_closed(self):
        env = self.release_env()
        for key in ("BAMBOO_JDK_RELEASE", "BAMBOO_JDK_SUMS_SHA256"):
            self.run_release({**env, key: ""}, success=False)

        self.assertFalse((self.root / "calls").exists())
        self.run_release({**env, "BAMBOO_JDK_SUMS_SHA256": "0" * 64}, success=False)
        self.assertFalse(list(self.cache.rglob("SHA256SUMS*")))
        self.assertFalse((self.cache / "runtimes.sha256").exists())

    def test_sdk_digest_cache_and_local_override(self):
        env = self.release_env()
        archive = self.root / "dist/glibc-worker-android-arm64-v8a.tar.gz"

        with tarfile.open(archive, "w:gz") as tar:
            tar.addfile(tarfile.TarInfo("borrowed/probe"))

        env.update(BAMBOO_GLIBC_WORKER_RELEASE="fixture",
                   BAMBOO_GLIBC_WORKER_SHA256=RUNTIMES["digest"](archive))

        # Stop after extraction at the mandatory inner SDK checksum check.
        def stage(folder, options):
            result = subprocess.run(
                ["bash", SCRIPTS / "glibc-worker/prepare.sh", "", self.cache,
                 folder, self.root, "0"], env=options, capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("SHA256SUMS", result.stderr)

        stage(self.root / "first", env)
        archive.unlink()
        stage(self.root / "second", env)
        self.assertTrue((self.root / "second/borrowed/probe").exists())
        stage(self.root / "third", {**env, "BAMBOO_ANDROID_JNI_SDK": str(self.root)})
        self.assertFalse((self.root / "third/borrowed").exists())
        self.assertEqual((self.root / "calls").read_text().splitlines(), [
            f"https://github.com/Eurya0x13/glibc-worker/releases/download/fixture/{archive.name}"
        ])

    def test_local_jdk_precedes_release_without_network(self):
        env = self.release_env()
        self.run_release({**env, "BAMBOO_JDK_MULTI": str(self.root / "dist")})
        self.assertFalse((self.root / "calls").exists())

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

    def test_verified_cache_rechecks_only_changed_runtime(self):
        prepare = RUNTIMES["prepare"]
        source = self.root / "dist"
        prepare(source, self.cache)

        with patch.object(tarfile, "open", wraps=tarfile.open) as opened:
            prepare(source, self.cache)
            opened.assert_not_called()
            name = "jre17-android-arm64.tar.xz"
            (self.cache / name).write_bytes(b"broken")
            prepare(source, self.cache)
            self.assertEqual(opened.call_count, 1)
            self.assertEqual((self.cache / name).read_bytes(), (source / name).read_bytes())

        self.make_runtime(21, libjvm="wrong")

        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            prepare(source, self.cache)
