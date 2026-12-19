#!/usr/bin/env bash
# Exercise the installed validation APK's JNI libraries without launching an Activity.
set -euo pipefail
cd "$(dirname "$0")/../.."
serial=${1:?pass the adb device serial}
pkg=com.eurya0x13.bamboo.launcher
adb_cmd=(adb -s "$serial" shell -T)
app=("${adb_cmd[@]}" run-as "$pkg")
out=target/android-native-check
mkdir -p "$out"/{classes,jars,tmp}
export TMPDIR="$PWD/$out/tmp"
while read -r sha module version; do
    file="$module-$version.jar"
    jar="$out/jars/$file"
    path="org/lwjgl/$module/$version/$file"
    if [[ $module == jna ]]; then path="net/java/dev/jna/jna/$version/$file"; fi
    if [[ $module == lwjgl-tinyfd ]]; then
        bash scripts/android/fetch-maven.sh "$path" "$jar" "$sha"
    elif ! echo "$sha  $jar" | sha256sum --status -c 2>/dev/null; then
        curl -fsSL --retry 3 "https://libraries.minecraft.net/$path" -o "$jar"
    fi
    echo "$sha  $jar" | sha256sum -c
done <<'JARS'
3bff6a1489b8e54cf130344bc5e8744db331045ad2fc736612576e1d80eb1f48 jna 3.4.0
5ded9391e6116e10dc8fbd1b50ba91473a98fea026f50722d7b26cb592405814 lwjgl 3.4.3-mojang
bc04687e8fd103456c45e4febd3f325b4d9703a01b3b6c642277a6f7287b1829 lwjgl-freetype 3.4.3-mojang-2.15.0
e19864b967f3d9c62cb6e47b27158411189f512c1706d850c32b1e383fabe6c3 lwjgl-jemalloc 3.4.3-mojang
8066a8236308b058aa0bfb463fc0721ecbf1ebc3897962492936619f0c6788e9 lwjgl-shaderc 3.4.3-mojang
38bce461aa9f38b3f2143f94101fe305ccea05c66443f996edb0ea119255fda3 lwjgl-spvc 3.4.3-mojang
069a6658eefae96f1fd96aa13d1da4d89fc5c6c4bfee7916a9451f25a0596b74 lwjgl-stb 3.4.3-mojang
c05382c17c2e107eecd2b11f65d84b7cd7061ed89f33226d7223db66785f3ced lwjgl-tinyfd 3.4.3
JARS
javac --release 17 -cp "$out/jars/*" -d "$out/classes" \
    test/android/java/{Jna340DispatchTest,Lwjgl343NativeTest,LwjglSharedNativeTest}.java
apk=$("${adb_cmd[@]}" pm path "$pkg" | head -1)
[[ $apk == package:*/base.apk ]]
lib=${apk#package:}
folder=$("${app[@]}" mktemp -d cache/native-check.XXXXXXXX)
[[ $folder == cache/native-check.???????? ]]
trap '"${app[@]}" rm -rf "$folder"' EXIT
tar -C "$out" -cf - classes jars | "${app[@]}" tar -xf - -C "$folder"
"${app[@]}" sh -s -- "$folder" "${lib%/*}/lib/arm64" <<'DEVICE'
set -eu
dir=$PWD/$1
lib=$2
alias_lib() {
    test -r "$lib/libbamboo_$1.so"
    ln -s "$lib/libbamboo_$1.so" "$dir/lib$2.so"
}
alias_lib jnidispatch_3_4 jnidispatch
alias_lib lwjgl_3_4_3_core lwjgl
alias_lib lwjgl_stb lwjgl_stb
alias_lib lwjgl_tinyfd lwjgl_tinyfd
alias_lib lwjgl_freetype freetype
alias_lib lwjgl_jemalloc jemalloc
alias_lib lwjgl_shaderc shaderc
alias_lib lwjgl_spirv_cross spirv-cross
export LD_LIBRARY_PATH="$dir:$lib"
run() {
    files/runtimes/java-25/*/bin/java --enable-native-access=ALL-UNNAMED \
        -Dorg.lwjgl.system.allocator=system -XX:-UsePerfData \
        -Djava.io.tmpdir="$dir" -Dorg.lwjgl.librarypath="$dir" \
        -cp "$dir/classes:$dir/jars/*" "$@"
}
run Jna340DispatchTest "$dir"
run Lwjgl343NativeTest
run LwjglSharedNativeTest /system/fonts/Roboto-Regular.ttf
DEVICE
