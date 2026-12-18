# Ninja tracks Mesa source and meson.build changes. Only run setup explicitly
# when the external cross configuration or requested build options change.
mesa_setup() {
    local stamp="$build/.bamboo-setup" key
    key=$(
        {
            printf '%s\0' "$src" "$ndk" "$@"
            sha256sum "$work/android.ini" "$ndk/source.properties" "${BASH_SOURCE[0]}"
            meson --version
        } | sha256sum | cut -d' ' -f1
    )
    if [[ -f "$build/build.ninja" && -f "$build/meson-private/coredata.dat" &&
          -f "$stamp" && $(<"$stamp") == "$key" ]]; then
        return
    fi
    rm -f "$stamp"
    meson setup --reconfigure "$build" "$src" \
        --cross-file "$work/android.ini" --wrap-mode=nofallback "$@"
    printf '%s\n' "$key" > "$stamp"
}
