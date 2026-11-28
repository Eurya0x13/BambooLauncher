#!/usr/bin/env bash
set -euo pipefail

# GitHub-hosted Android and native-test jobs use the Linux x86-64 runner.
version=0.16.0
digest=70e49664a74374b48b51e6f3fdfbf437f6395d42509050588bd49abe52ba3d00
archive="$RUNNER_TEMP/zig-$version.tar.xz"
destination="$RUNNER_TEMP/zig-$version"
curl -fsSL --retry 3 --retry-all-errors \
    "https://ziglang.org/download/$version/zig-x86_64-linux-$version.tar.xz" -o "$archive"
printf '%s  %s\n' "$digest" "$archive" | sha256sum --check --status
mkdir -p "$destination"
tar -xJf "$archive" -C "$destination" --strip-components=1
"$destination/zig" version
printf '%s\n' "$destination" >> "$GITHUB_PATH"
