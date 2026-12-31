# shellcheck shell=bash
# The build and APK scripts consume the variables set by these functions.
# shellcheck disable=SC2034
# Each input directory contains one HAL and its own loader. The app can stage both.
vulkan_driver_config() {
    case "$1" in
        panvk)
            driver_id=VK_DRIVER_ID_MESA_PANVK
            driver_library=libvulkan_panfrost.so
            driver_notice=PANVK-NOTICE
            archive_name=jmvk.zip
            driver_entry=$driver_library
            driver_url=https://github.com/JimVulkan/mali-panvk/releases/download/v1.7.0
            driver_url+=/mali-panvk-27.0.0-devel-r11.zip
            driver_sha256=fb2ddaa2456988e458fc39ece5ede507729c22f138477f481e185d38596b8dc3
            ;;
        turnip)
            driver_id=VK_DRIVER_ID_MESA_TURNIP
            driver_library=libvulkan_turnip.so
            driver_notice=TURNIP-NOTICE
            archive_name=mesa-turnip-android-26.3.1.zip
            driver_entry=libvulkan_freedreno.so
            driver_url=https://github.com/nihui/mesa-turnip-android-driver/releases/download
            driver_url+=/26.3.1/$archive_name
            driver_sha256=9f38529b5f5f6640c1d600a398cc5218cdf7706066e68e8d2fbc7cbde644a8c0
            ;;
        *) printf 'Unknown Vulkan driver: %s\n' "$1" >&2; return 2 ;;
    esac
    driver_loader="libbamboo_vulkan_$1.so"
}

# The Turnip archive contains only the HAL. Its license travels with the launcher.
unpack_vulkan_driver() {
    local kind=$1 archive=$2 package=$3 notices
    vulkan_driver_config "$kind" || return
    unzip -p "$archive" "$driver_entry" > "$package/$driver_library" || return
    if [[ ! -s "$package/$driver_library" ]]; then
        echo "Empty $driver_entry in $archive" >&2
        return 1
    fi
    if [[ "$kind" == turnip ]]; then
        notices="$(dirname "${BASH_SOURCE[0]}")/../../../android/third_party/$kind"
        install -m 644 "$notices/$driver_notice" "$package/$driver_notice" || return
    else
        unzip -p "$archive" NOTICE.txt > "$package/$driver_notice" || return
    fi
    printf '\nSource package: %s\nSHA-256: %s\n' \
        "$driver_url" "$driver_sha256" >> "$package/$driver_notice"
}

vulkan_driver_package() {
    local dir=$1 kind found=''
    for kind in panvk turnip; do
        vulkan_driver_config "$kind"
        if [[ -s "$dir/$driver_library" ]]; then
            if [[ -n "$found" ]]; then
                echo "Multiple Vulkan drivers in $dir" >&2
                return 2
            fi
            found=$kind
        fi
    done
    if [[ -z "$found" ]]; then
        echo "Missing Vulkan driver in $dir" >&2
        return 2
    fi
    vulkan_driver_config "$found"
    driver_kind=$found
    if [[ ! -s "$dir/$driver_notice" ]]; then
        echo "Missing $driver_notice in $dir" >&2
        return 2
    fi
}

# Both HALs must share the exact same adrenotools binary and license files.
stage_vulkan_driver() {
    local src=$1 dest=$2 shared
    vulkan_driver_package "$src"
    mkdir -p "$dest/vulkan-notices"
    for shared in libadrenotools.so libmain_hook.so libhook_impl.so; do
        if [[ -f "$dest/$shared" ]]; then
            cmp "$src/$shared" "$dest/$shared" || return 2
        else
            install -m 644 "$src/$shared" "$dest/"
        fi
    done
    install -m 644 "$src/$driver_loader" "$src/$driver_library" "$dest/"
    install -m 644 "$src/ADRENOTOOLS-LICENSE" "$src/LINKERNSBYPASS-LICENSE" \
        "$src/$driver_notice" "$dest/vulkan-notices/"
}
