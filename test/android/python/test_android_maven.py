import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


FETCH = Path(__file__).resolve().parents[3] / "scripts/android/fetch-maven.sh"
DIGEST = hashlib.sha256(b"verified").hexdigest()


class MavenDownloadTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.file = self.root / "dependency.jar"
        curl = self.root / "curl"

        curl.write_text("""#!/bin/bash
set -eu
while [[ $1 != https://* ]]; do shift; done
echo "$1" >> requests
case "$1" in
    https://maven-central.storage-download.googleapis.com/*)
        echo 'curl: (22) HTTP 429' >&2
        exit 22 ;;
    https://repo.maven.apache.org/*) printf '%s' "$RESPONSE" > "$3" ;;
    *) exit 1 ;;
esac
""")
        curl.chmod(0o755)

    def fetch(self, response):
        return subprocess.run(
            ["bash", FETCH, "org/example/dependency.jar", self.file, DIGEST],
            cwd=self.root, capture_output=True, text=True,
            env=dict(os.environ, PATH=f"{self.root}:{os.environ['PATH']}", RESPONSE=response),
        )

    def test_rate_limit_falls_back_and_verified_cache_skips_network(self):
        result = self.fetch("verified")
        self.assertEqual(result.returncode, 0, result.stderr)
        requests = self.root / "requests"
        self.assertEqual(len(requests.read_text().splitlines()), 2)
        requests.unlink()
        self.assertEqual(self.fetch("offline").returncode, 0)
        self.assertFalse(requests.exists())
        self.assertEqual(self.file.read_bytes(), b"verified")

    def test_bad_download_never_replaces_existing_file(self):
        self.file.write_bytes(b"old")
        result = self.fetch("truncated")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("SHA-256 mismatch", result.stderr)
        self.assertEqual(self.file.read_bytes(), b"old")
        self.assertFalse(list(self.root.glob("*.part.*")))
