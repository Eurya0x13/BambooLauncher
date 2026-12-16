# Only APK builds supply a persistent cache. Standalone tests still build
# directly from source and can use read-only input directories.
lwjgl_cache_lookup() {
    local directory=$1 group=$2
    local inputs=$3
    shift 3
    local key
    key=$(
        {
            printf '%s\0' "$group" "$@" "${JAVA_HOME:-}" "${JAVA_TOOL_OPTIONS:-}"
            sha256sum "${BASH_SOURCE[0]}" "$0"
            if [[ -n ${BAMBOO_FAST_CACHE:-} ]]; then
                # Validation already hashed the JDK and queried javac once.
                cat "$BAMBOO_FAST_CACHE/tools" || exit 1
            else
                javac -version 2>&1
            fi
            printf '%s\n' "$inputs"
        } | sha256sum | cut -d' ' -f1
    ) || exit 1
    entry="$directory/$group-$key"
    mkdir -p "$directory"
    if [[ -f "$entry/SHA256SUMS" ]] &&
        (cd "$entry" && sha256sum --status --check SHA256SUMS); then
        echo "Reusing LWJGL 2 $group"
        return 0
    fi
    return 1
}

lwjgl_cache_store() {
    local tmp
    tmp=$(mktemp -d "$entry.XXXXXX")
    install -m 644 "$@" "$tmp/"
    (cd "$tmp" && sha256sum -- * > SHA256SUMS)
    mkdir -p "$entry"
    mv -f "$tmp/"* "$entry/"
    rmdir "$tmp"
}
