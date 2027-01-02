#!/usr/bin/env bash
# Exercise real ENOSPC without filling the workspace or changing host mounts.
set -euo pipefail
cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR="$PWD/target"
mkdir -p "$CARGO_TARGET_DIR"
export TMPDIR
TMPDIR=$(mktemp -d "$CARGO_TARGET_DIR/restore-disk.XXXXXXXX")
trap 'rmdir "$TMPDIR"' EXIT

# Compile outside the small volume. Run each suite by itself in a private mount namespace.
# shellcheck disable=SC2016  # The inner shell expands TMPDIR and the test arguments.
cargo test --profile fast --locked -p bamboo-world -p bamboo-ui-store --lib \
    --no-run --message-format=json-render-diagnostics | python3 -c '
import json
import subprocess
import sys

targets = {"bamboo_ui_store": 2, "bamboo_world": 1}
for line in sys.stdin:
    msg = json.loads(line)
    if not msg.get("executable") or msg["target"]["name"] not in targets:
        continue
    count = targets.pop(msg["target"]["name"])
    result = subprocess.run([
        "unshare", "-Urnm", "bash", "-ec", sys.argv[1],
        "disk-test", msg["executable"], "real_enospc_", "--ignored",
        "--test-threads=1", "--nocapture",
    ], stdout=subprocess.PIPE, text=True)
    print(result.stdout)
    result.check_returncode()
    if f"test result: ok. {count} passed;" not in result.stdout:
        sys.exit("Unexpected number of real disk tests")
if targets:
    sys.exit(f"Missing test binaries: {targets}")
' 'mount -t tmpfs -o size=8m tmpfs "$TMPDIR"; exec "$@"'
