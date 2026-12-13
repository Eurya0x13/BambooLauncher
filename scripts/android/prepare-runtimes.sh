#!/usr/bin/env bash
set -euo pipefail

scripts=$(cd -- "$(dirname -- "$0")" && pwd)
directory="${1:?pass the runtime asset cache directory}"
if [[ ${2:-arm64-v8a} != arm64-v8a ]]; then
    echo 'Android requires ARM64 BambooJDK' >&2
    exit 2
fi
mkdir -p -- "$directory"
exec {lock}>"$directory/.prepare.lock"
flock "$lock"
source_dir=${BAMBOO_JDK_MULTI:-"$scripts/../../../BambooJDK/.build/multi"}
if [[ -n ${BAMBOO_JDK_RELEASE:-} ]]; then
    # Release archives and Guest metadata share a single pinned manifest.
    hash=${BAMBOO_JDK_SUMS_SHA256:?missing BambooJDK manifest digest}
    [[ $hash =~ ^[a-f0-9]{64}$ ]] || exit 2
    base="https://github.com/Eurya0x13/BambooJDK/releases/download/$BAMBOO_JDK_RELEASE"
    source_dir=$(mktemp -d "$directory/.release.XXXXXX")
    trap 'rm -rf -- "$source_dir"' EXIT
    curl -fsSL --retry 2 "$base/SHA256SUMS" -o "$source_dir/SHA256SUMS"
    printf '%s  %s\n' "$hash" "$source_dir/SHA256SUMS" | sha256sum --check --status
    for major in 8 17 21 25; do
        for suffix in tar.xz guest.json; do
            name="jre$major-android-arm64.$suffix"
            curl -fsSL --retry 2 "$base/$name" -o "$source_dir/$name"
        done
    done
fi
python3 "$scripts/prepare-runtimes.py" "$source_dir" "$directory"
