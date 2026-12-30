#!/usr/bin/env bash
# Shared Android SDK/NDK paths and verified download helper.

bamboo_android_host_tag() {
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64) echo linux-x86_64 ;;
        Linux-aarch64) echo linux-aarch64 ;;
        Darwin-*) echo darwin-x86_64 ;;
        *) echo linux-x86_64 ;;
    esac
}

BAMBOO_ANDROID_NDK_VERSION="${BAMBOO_ANDROID_NDK_VERSION:-30.0.16138531}"
BAMBOO_ANDROID_BUILD_TOOLS_VERSION="${BAMBOO_ANDROID_BUILD_TOOLS_VERSION:-36.0.0}"
BAMBOO_ANDROID_PLATFORM_VERSION="${BAMBOO_ANDROID_PLATFORM_VERSION:-34}"

BAMBOO_ANDROID_SDK="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Android/Sdk}}"
BAMBOO_ANDROID_NDK="${ANDROID_NDK_HOME:-$BAMBOO_ANDROID_SDK/ndk/$BAMBOO_ANDROID_NDK_VERSION}"
BAMBOO_ANDROID_HOST_TAG="${BAMBOO_ANDROID_HOST_TAG:-$(bamboo_android_host_tag)}"
BAMBOO_ANDROID_NDK_PREBUILT="$BAMBOO_ANDROID_NDK/toolchains/llvm/prebuilt/$BAMBOO_ANDROID_HOST_TAG"
BAMBOO_ANDROID_NDK_BIN="$BAMBOO_ANDROID_NDK_PREBUILT/bin"
BAMBOO_ANDROID_BUILD_TOOLS="$BAMBOO_ANDROID_SDK/build-tools/$BAMBOO_ANDROID_BUILD_TOOLS_VERSION"
BAMBOO_ANDROID_JAR="$BAMBOO_ANDROID_SDK/platforms/android-$BAMBOO_ANDROID_PLATFORM_VERSION/android.jar"

bamboo_verify_sha256() {
    local digest="$1" file="$2"
    printf '%s  %s\n' "$digest" "$file" | sha256sum --check --status
}

bamboo_fetch_verified() {
    local url="$1" digest="$2" dest="$3" max_time="${4:-180}"
    if bamboo_verify_sha256 "$digest" "$dest" 2>/dev/null; then
        return 0
    fi
    mkdir -p -- "$(dirname -- "$dest")"
    curl -fsSL --retry 2 --connect-timeout 15 --max-time "$max_time" "$url" -o "$dest.part"
    bamboo_verify_sha256 "$digest" "$dest.part"
    mv -- "$dest.part" "$dest"
}
