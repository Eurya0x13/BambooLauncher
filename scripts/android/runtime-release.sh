# Shared by both ARM64 preparation scripts under their respective cache locks.
# A release override must supply both values. Empty CI variables use the repo pins.
runtime_release() {
    local repo=$1 tag=$2 digest=$3
    if [[ -z $tag && -z $digest ]]; then
        read -r tag digest < <(awk -v repo="$repo" '$1 == repo {print $2, $3}' \
            "$(dirname "${BASH_SOURCE[0]}")/runtime-releases.sha256") || {
            echo "Missing Android runtime release pin for $repo" >&2
            return 1
        }
    fi
    if [[ ! $tag =~ ^[a-zA-Z0-9][a-zA-Z0-9_.-]*$ || ! $digest =~ ^[a-f0-9]{64}$ ]]; then
        echo "Expected both release tag and SHA-256 for $repo" >&2
        return 1
    fi
    release_url="https://github.com/Eurya0x13/$repo/releases/download/$tag"
    release_hash=$digest
}

# Never publish a partial download, even when replacing a corrupt cache entry.
runtime_asset() {
    local path=$1 hash=$2 part
    [[ $hash =~ ^[a-f0-9]{64}$ ]] || { echo "Missing or invalid SHA-256 for $path" >&2; return 1; }
    if [[ -n ${BAMBOO_FAST_CACHE:-} && -f $path && $path == *.tar.xz ]]; then
        if python3 "$(dirname "${BASH_SOURCE[0]}")/build_cache.py" verify "$path" "$hash"; then
            return 0
        fi
    elif [[ -f $path ]] && printf '%s  %s\n' "$hash" "$path" | sha256sum --check --status; then
        return 0
    fi
    mkdir -p -- "$(dirname "$path")"
    part=$(mktemp "$path.part.XXXXXX")
    if curl -fsSL --retry 2 "$release_url/${path##*/}" -o "$part" &&
        printf '%s  %s\n' "$hash" "$part" | sha256sum --check --status; then
        mv -f -- "$part" "$path"
    else
        rm -f -- "$part"
        echo "Cannot download or verify $path" >&2
        return 1
    fi
}
