"""Offline replay of the actual Android build's gpui-mobile patch series."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
PATCHES = ROOT / "android/third_party/gpui-mobile"
VALIDATION = Path(os.environ.get("VALIDATION_DIR", ROOT / "target/android-validation"))
SOURCE = VALIDATION.resolve() / "gpui-mobile"
BUILD = ROOT / "scripts/android/build-validation.sh"

# Load only the patch function. Record its release-index inputs in execution order
# so every historical prefix can be exercised without copying the series here.
REPLAY = r"""
set -euo pipefail
gpui_patches=$1
staging=$2
release_tag=$3
usage_error() { echo "$1" >&2; exit 2; }
git() {
    if [[ "$1" == apply && "${2:-}" == --cached ]]; then
        printf '%s\n' "$3" >> "$staging/series"
    fi
    command git "$@"
}
source <(sed -n '/^apply_mobile_patches() (/,/^)/p' "$4")
apply_mobile_patches "$PWD"
"""


class MobilePatchesTests(unittest.TestCase):
    def setUp(self):
        if not (SOURCE / ".git").exists():
            if "VALIDATION_DIR" in os.environ:
                self.fail(f"Missing gpui-mobile checkout at {SOURCE}")
            self.skipTest(f"No local gpui-mobile checkout at {SOURCE}")

        (ROOT / "target").mkdir(exist_ok=True)
        tmp = tempfile.TemporaryDirectory(dir=ROOT / "target")
        self.addCleanup(tmp.cleanup)
        self.stage = Path(tmp.name)
        self.repo = self.stage / "mobile"
        self.env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        self.env.update(GIT_ALLOW_PROTOCOL="file", GIT_NO_LAZY_FETCH="1", TMPDIR=tmp.name)
        self.run_command(
            "git", "clone", "-q", "--shared", "--no-checkout", SOURCE, self.repo, cwd=self.stage
        )
        revision = (PATCHES / "REVISION").read_text().strip()
        self.git("checkout", "-q", "--detach", revision)
        self.replay("release")
        self.series = (self.stage / "series").read_text().splitlines()
        self.assertCountEqual(self.series, map(str, PATCHES.glob("gpui-mobile-*.patch")))
        self.expected = self.git("write-tree", GIT_INDEX_FILE=str(self.stage / "gpui-index"))

    def run_command(self, *command, cwd=None, status=0, **env):
        result = subprocess.run(
            command, cwd=cwd or self.repo, env=self.env | env, text=True, capture_output=True
        )
        self.assertEqual(result.returncode, status, result.stderr or result.stdout)
        return result.stdout.strip()

    def git(self, *args, **env):
        return self.run_command("git", *args, **env)

    def replay(self, tag="", status=0):
        self.run_command(
            "bash", "-c", REPLAY, "replay", PATCHES, self.stage, tag, BUILD, status=status
        )

    def test_clean_incremental_and_repeated_builds_match_release(self):
        # Work backwards from the release tree. A previously applied prefix may
        # contain hunks that are intentionally replaced by later patches.
        for index in reversed(range(len(self.series))):
            with self.subTest(next_patch=Path(self.series[index]).name):
                self.git("restore", "--source", self.expected, "--worktree", "--", ".")
                self.git("apply", "--reverse", *reversed(self.series[index:]))
                self.replay()
                self.git("diff", "--exit-code", self.expected, "--")
        self.replay()
        self.git("diff", "--exit-code", self.expected, "--")
        self.replay("release")
        self.git("diff", "--exit-code", self.expected, "--")
        self.git("diff", "--cached", "--exit-code", "HEAD", "--")

    def test_release_rejects_local_changes_without_discarding_them(self):
        # Edit a tracked file outside the patch contexts to exercise the release
        # index comparison itself, not a failure to apply a conflicting patch.
        readme = self.repo / "README.md"
        edited = readme.read_bytes() + b"\nlocal edits\n"
        readme.write_bytes(edited)
        self.replay("release", status=2)
        self.assertEqual(readme.read_bytes(), edited)
