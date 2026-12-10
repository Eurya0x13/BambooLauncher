#!/usr/bin/env bash
set -euo pipefail

here="$(cd -- "$(dirname -- "$0")/../../../android/third_party/mobilegl" && pwd)"
source="${1:?pass the pinned MobileGL checkout}"
trace="${2:?pass 0 or 1 for renderer tracing}"
present_suffix=-mali-g
# The existing pin presents before the window discard and fence refactor.
if [[ "$(git -C "$source" rev-parse HEAD)" == 8120eb01ad7527dc7cd99779584b49e66a9484b9 ]]; then
    present_suffix=
fi
base=("$here/mobilegl-native-swap${present_suffix}.patch" "$here/mobilegl-swap-result.patch" "$here/mobilegl-swap-interval.patch")
observers=("$here/mobilegl-frame-observer.patch" "$here/mobilegl-present-trace${present_suffix}.patch" "$here/mobilegl-work-trace.patch")
active=("${base[@]}")
case "$trace" in
    0) ;;
    1) active+=("${observers[@]}") ;;
    *) exit 2 ;;
esac

# Reconstruct the small set of forked files from the pinned checkout. This also
# upgrades old generated trees and switches tracing without depending on their prior patch order.
scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT
mapfile -t paths < <(GIT_CEILING_DIRECTORIES="$(dirname -- "$scratch")" git -C "$scratch" apply --numstat "${base[@]}" "${observers[@]}" | cut -f3 | sort -u)
mapfile -t tracked < <(git -C "$source" ls-tree -r --name-only HEAD -- "${paths[@]}")
git -C "$source" archive HEAD -- "${tracked[@]}" | tar -x -C "$scratch"
(cd -- "$scratch" && GIT_CEILING_DIRECTORIES="$(dirname -- "$scratch")" git apply "${active[@]}")
for path in "${paths[@]}"; do
    if [[ -f "$scratch/$path" ]]; then
        if ! cmp -s "$scratch/$path" "$source/$path"; then
            install -Dm644 "$scratch/$path" "$source/$path"
        fi
    else
        # Headers introduced solely by inactive patches.
        rm -f -- "$source/$path"
    fi
done
