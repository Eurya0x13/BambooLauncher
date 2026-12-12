#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "$0")/../.." && pwd)"
catalog="$root/android/third_party/android-openjdk/runtimes.sha256"
directory="${1:?pass the runtime asset cache directory}"
abi="${2:-arm64-v8a}"
case "$abi" in
    arm64-v8a) arch=arm64 ;;
    x86_64) arch=x86_64 ;;
    *) printf 'Unsupported Android JRE ABI: %s\n' "$abi" >&2; exit 2 ;;
esac
source_url=https://github.com/Eurya0x13/BambooJDK/releases/download/v0.1.2
mkdir -p -- "$directory"

fetch_runtime() (
    set -euo pipefail
    local digest="$1" name="$2" file="$directory/$2"
    if printf '%s  %s\n' "$digest" "$file" | sha256sum --check --status 2>/dev/null; then
        return
    fi
    local temporary
    temporary="$(mktemp "$directory/.$name.XXXXXX")"
    trap 'rm -f -- "$temporary"' EXIT
    curl -fsSL --retry 2 --connect-timeout 15 --max-time 240 \
        "$source_url/$name" -o "$temporary"
    printf '%s  %s\n' "$digest" "$temporary" | sha256sum --check --status
    mv -- "$temporary" "$file"
)

workers=()
while read -r digest name; do
    fetch_runtime "$digest" "$name" &
    workers+=("$!")
done < <(rg -- "-android-$arch\.tar\.xz$" "$catalog")
status=0
for worker in "${workers[@]}"; do
    wait "$worker" || status=1
done
test "$status" -eq 0
test "${#workers[@]}" -eq 4
rg -- "-android-$arch\.tar\.xz$" "$catalog" > "$directory/runtimes.sha256"
