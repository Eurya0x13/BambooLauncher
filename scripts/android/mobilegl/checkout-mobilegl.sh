#!/usr/bin/env bash
set -euo pipefail

cache="${1:?pass the MobileGL cache directory}"
repository=https://github.com/Eurya0x13/MobileGL
commit=99afafd7cf5dc6c60985855684bba5a2ce27e626
source="$cache/source-${commit:0:12}"

export GIT_LFS_SKIP_SMUDGE=1
if [[ ! -d "$source/.git" ]]; then
    git init --quiet "$source"
fi
if [[ "$(git -C "$source" config --get remote.origin.url)" != "$repository.git" ]]; then
    git -C "$source" config remote.origin.url "$repository.git"
fi
if ! git -C "$source" rev-parse --verify --quiet HEAD >/dev/null; then
    git -C "$source" fetch --quiet --depth 1 --no-tags origin "$commit"
    git -C "$source" checkout --quiet --detach "$commit"
fi
if [[ "$(git -C "$source" rev-parse HEAD)" != "$commit" ]]; then
    printf 'Unexpected MobileGL source commit in %s\n' "$source" >&2
    exit 1
fi
printf '%s\n' "$source"
