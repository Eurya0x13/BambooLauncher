# Fast builds only. One writer per validation directory (build-validation.sh).
# Run the producer in a subshell so failures cannot publish partial results.
# The producer writes only to $products. Inputs include its defining script.
cached_stage() {
    local group=$1 producer=$2 entry key start=$EPOCHREALTIME
    shift 2
    if [[ -z ${BAMBOO_FAST_CACHE:-} ]]; then
        products="$staging/products-$group"
        mkdir -p "$products"
        ( "$producer" )
    else
        key=$(python3 "$script_dir/build_cache.py" key "$0" "$script_dir/build-cache.sh" "$@")
        entry="$BAMBOO_FAST_CACHE/$group"
        products="$entry/files"
        if [[ -f "$entry/key" && $(<"$entry/key") == "$key" ]] &&
            python3 "$script_dir/build_cache.py" check "$entry"; then
            stage_end "$group.hit" "$start"
            return
        fi
        stage_end "$group.miss" "$start"
        rm -rf -- "$entry"
        mkdir -p "$products"
        ( "$producer" )
        python3 "$script_dir/build_cache.py" seal "$entry"
        printf '%s\n' "$key" > "$entry/key"
    fi
}

# Link read-only inputs into the private staging directory. No duplicate .so
# writes, and the packager can identify the original verified cache files.
stage_files() {
    local src=$1 dest=$2 file
    mkdir -p "$dest"
    for file in "$src"/*; do
        ln -s -- "$file" "$dest/"
    done
}
