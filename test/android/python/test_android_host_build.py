"""Exercise the launcher Ninja graph without an Android SDK or device."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[3]
SCRIPT = ROOT / "scripts/android/build-game-host.py"


@unittest.skipUnless(shutil.which("ninja"), "Ninja is required")
class HostBuildTest(unittest.TestCase):
    def test_incremental_dependencies(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
            root = Path(tmp)
            work = root / "host build"
            work.mkdir()
            (root / "source.properties").write_text("fake ndk")
            (root / "compat.zig").touch()
            (root / "shader.glsl").touch()
            (root / "exports.map").touch()
            (root / "libSDL3.a").touch()
            (root / "window.c").write_text('#include "lwjgl-natives.inc"\n')
            (root / "input.c").touch()

            # Use a real compiler for header dependency discovery. Stub
            # Android linking and Zig, which require the cross toolchain.
            compiler = root / "compiler"
            compiler.write_text("""#!/bin/bash
set -eu
case "$1" in
    version) echo test ;;
    build-obj) out=${!#}; touch "${out#-femit-bin=}" ;;
    -shared) touch "${!#}" ;;
    *) exec cc "$@" ;;
esac
""")
            compiler.chmod(0o755)
            (root / "zig").symlink_to(compiler)

            def run(header=""):
                with tempfile.TemporaryDirectory(dir=root) as temp:
                    stage = Path(temp)
                    native = stage / "lib/arm64-v8a"
                    native.mkdir(parents=True)
                    (stage / "lwjgl-natives.inc").write_text(header)
                    result = subprocess.run([
                        sys.executable, SCRIPT, work, stage, root, root, compiler,
                        "-shared", "-I", stage, root / "window.c", root / "input.c",
                        stage / "legacy-gl.o", root / "libSDL3.a",
                        f"-Wl,--version-script={root}/exports.map",
                        "-o", native / "libbamboo_game.so",
                    ], env=dict(os.environ, PATH=f"{root}:{os.environ['PATH']}"),
                       text=True, capture_output=True)
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    self.assertTrue((native / "libbamboo_game.so").is_file())

                    return sorted(line.split("] ", 1)[1] for line in result.stdout.splitlines()
                                  if line.startswith("["))

            link = "LINK libbamboo_game.so"
            self.assertEqual(run(), ["CC 0-window.o", "CC 1-input.o", link, "ZIG legacy-gl.o"])
            self.assertEqual(run(), [])
            (root / "input.c").write_text("int value;")
            self.assertEqual(run(), ["CC 1-input.o", link])
            self.assertEqual(run("// changed"), ["CC 0-window.o", link])
            (root / "shader.glsl").write_text("shader")
            self.assertEqual(run("// changed"), [link, "ZIG legacy-gl.o"])
            (root / "exports.map").write_text("new exports")
            self.assertEqual(run("// changed"), [link])
            (root / "libSDL3.a").write_bytes(b"new archive")
            self.assertEqual(run("// changed"), [link])
