# Copyright (c) 2026 eurya0x13
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[3]
SCRIPTS = ROOT / "scripts/android"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class MobileGlPackageTest(unittest.TestCase):
    def setUp(self):
        (ROOT / "target").mkdir(exist_ok=True)
        temp = tempfile.TemporaryDirectory(dir=ROOT / "target")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.cache = self.root / "cache"
        self.output = self.root / "install"
        self.pins = self.root / "runtime-releases.sha256"
        shutil.copytree(SCRIPTS / "mobilegl", self.root / "mobilegl")
        shutil.copy(SCRIPTS / "runtime-release.sh", self.root)

        # The fixture library contains llvm-readelf's output, so no Android SDK is needed.
        reader = self.root / "toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf"
        reader.parent.mkdir(parents=True)
        reader.write_text('#!/bin/sh\ncat "$3"\n')
        reader.chmod(0o755)
        curl = self.root / "curl"
        curl.write_text('#!/bin/sh\nexit 9\n')
        curl.chmod(0o755)

        self.release = self.package(False)
        self.diagnostics = self.package(True)
        self.pin = f"BambooMGL v1 {digest(self.release)}"
        self.pins.write_text(f"{self.pin} {digest(self.diagnostics)}\n")

    def package(self, diagnostics):
        stage = self.root / "stage"
        stage.mkdir(exist_ok=True)
        symbols = ["WindowSwapHook", "SwapIntervalObserver"]
        if diagnostics:
            symbols.extend(("WindowSwapObserver", "FrameTraceSample"))

        library = stage / "libMobileGL.so"
        library.write_text("Machine: AArch64\nLOAD 0x4000\n" + "".join(
            f"1: 0 8 FUNC GLOBAL DEFAULT 1 MobileGL_SetAndroid{name}\n" for name in symbols
        ))
        (stage / "SHA256SUMS").write_text(f"{digest(library)}  libMobileGL.so\n")
        rev = "a" * 40
        (stage / "REVISION").write_text(rev + "\n")
        (stage / "SOURCE.txt").write_text(f"https://github.com/Eurya0x13/BambooMGL/commit/{rev}\n")
        for name in ("LICENSE", "COPYING", "COPYING.LESSER", "README.md"):
            (stage / name).touch()

        suffix = "-diagnostics" if diagnostics else ""
        archive = self.root / f"BambooMGL-android-arm64-v8a{suffix}.tar.gz"
        with tarfile.open(archive, "w:gz") as tar:
            tar.add(stage, arcname=".")

        folder = self.cache / ".releases" / digest(archive)
        folder.mkdir(parents=True)
        return Path(shutil.copy(archive, folder))

    def prepare(self, timeline, ok=True, **overrides):
        env = {
            "PATH": f"{self.root}:{os.environ['PATH']}",
            "BAMBOO_ANDROID_FRAME_TIMELINE": timeline,
        }
        result = subprocess.run(
            ["bash", self.root / "mobilegl/build-mobilegl.sh", self.cache, self.root, self.output],
            env={**env, **overrides}, text=True, capture_output=True,
        )
        self.assertEqual(result.returncode == 0, ok, result.stderr)
        if ok:
            installed = (self.output / "libMobileGL.so").read_text()
            self.assertEqual("FrameTraceSample" in installed, timeline == "1")
            self.assertTrue((self.output / "mobilegl-notices/REVISION").is_file())

    def test_switch_packages_and_keep_existing_single_pin_usable(self):
        self.prepare("0")
        self.prepare("1")
        self.prepare("0")
        self.pins.write_text(self.pin + "\n")
        self.prepare("0")
        self.prepare("1", ok=False)

    def test_local_package_requires_digest_and_correct_exports(self):
        archive = str(self.diagnostics)
        sha = digest(self.diagnostics)
        self.prepare("1", BAMBOO_MGL_ARCHIVE=archive, BAMBOO_MGL_SHA256=sha)
        self.prepare("1", ok=False, BAMBOO_MGL_ARCHIVE=archive)
        self.prepare("1", ok=False, BAMBOO_MGL_SHA256=sha)
        self.prepare("1", ok=False, BAMBOO_MGL_ARCHIVE=archive, BAMBOO_MGL_SHA256="0" * 64)
        self.prepare("0", ok=False, BAMBOO_MGL_ARCHIVE=archive, BAMBOO_MGL_SHA256=sha)
        self.prepare("1", ok=False, BAMBOO_MGL_ARCHIVE=str(self.release),
                     BAMBOO_MGL_SHA256=digest(self.release))
