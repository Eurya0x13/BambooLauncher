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
source_dir=${BAMBOO_JDK_MULTI:-}
if [[ -z $source_dir ]]; then
    source "$scripts/runtime-release.sh"
    runtime_release BambooJDK "${BAMBOO_JDK_RELEASE:-}" "${BAMBOO_JDK_SUMS_SHA256:-}"
    source_dir="$directory/.releases/$release_hash"
    runtime_asset "$source_dir/SHA256SUMS" "$release_hash"
    for major in 8 17 21 25; do
        for suffix in tar.xz guest.json; do
            name="jre$major-android-arm64.$suffix"
            hash=$(awk -v file="$name" '$2 == file {print $1}' "$source_dir/SHA256SUMS")
            runtime_asset "$source_dir/$name" "$hash"
        done
    done
fi
python3 "$scripts/prepare-runtimes.py" "$source_dir" "$directory"
