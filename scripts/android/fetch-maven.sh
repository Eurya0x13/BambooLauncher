#!/usr/bin/env bash
# Download pinned Android build inputs without repeatedly hitting a rate-limited host.
set -euo pipefail

path=${1:?pass the Maven artifact path}
file=${2:?pass the destination}
digest=${3:?pass the SHA-256 digest}

verified() {
    printf '%s  %s\n' "$digest" "$1" | sha256sum --check --status
}

if [[ -f "$file" ]] && verified "$file"; then
    exit 0
fi

repositories=(
    https://maven-central.storage-download.googleapis.com/maven2
    https://repo.maven.apache.org/maven2
)
if [[ "$path" == org/ow2/asm/* ]]; then
    repositories+=(https://maven.fabricmc.net)
fi

pending=$(mktemp "$file.part.XXXXXX")
trap 'rm -f -- "$pending"' EXIT
for repository in "${repositories[@]}"; do
    url="$repository/$path"
    printf 'Fetching %s\n' "$url" >&2
    if ! curl -fsSL --connect-timeout 15 --max-time 180 "$url" -o "$pending"; then
        continue
    fi
    if ! verified "$pending"; then
        printf 'SHA-256 mismatch for %s\n' "$url" >&2
        continue
    fi
    chmod 644 "$pending"
    mv -- "$pending" "$file"
    exit 0
done
printf 'No repository supplied a verified copy of %s\n' "$path" >&2
exit 1
