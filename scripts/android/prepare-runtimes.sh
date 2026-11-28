#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "$0")/../.." && pwd)"
catalog="$root/android/third_party/android-openjdk/runtimes.sha256"
directory="${1:?pass the runtime asset cache directory}"
source_url=https://github.com/AngelAuraMC/angelauramc-openjdk-build/releases/download
mkdir -p -- "$directory"

fetch_runtime() (
    set -euo pipefail
    local digest="$1" name="$2" file="$directory/$2"
    if printf '%s  %s\n' "$digest" "$file" | sha256sum --check --status 2>/dev/null; then
        return
    fi
    local major="${name#jre}"
    major="${major%%-*}"
    local temporary
    temporary="$(mktemp "$directory/.$name.XXXXXX")"
    trap 'rm -f -- "$temporary"' EXIT
    curl -fsSL --retry 2 --connect-timeout 15 --max-time 240 \
        "$source_url/download_jre$major/$name" -o "$temporary"
    printf '%s  %s\n' "$digest" "$temporary" | sha256sum --check --status
    mv -- "$temporary" "$file"
)

workers=()
while read -r digest name; do
    fetch_runtime "$digest" "$name" &
    workers+=("$!")
done < "$catalog"
status=0
for worker in "${workers[@]}"; do
    wait "$worker" || status=1
done
test "$status" -eq 0
install -C -m 644 "$catalog" "$directory/runtimes.sha256"
