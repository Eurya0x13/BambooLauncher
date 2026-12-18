#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
cache=${BAMBOO_LEGACY_TEST_CACHE:-$root/target/legacy-gl-tests}
mkdir -p "$cache"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

zig test -lc --dep legacy_gl -Mroot=test/android/zig/legacy_gl_matrix.zig \
    -Mlegacy_gl=android/game/lwjgl2/compat/compat.zig
zig build-obj android/game/lwjgl2/compat/compat.zig -lc -O ReleaseFast -fPIC \
    "-femit-bin=$stage/compat.o"

for test in geometry fixed lists immediate; do
    cc -std=c11 -Wall -Wextra -Werror -I android/game/lwjgl2/compat \
        "test/android/native/legacy_gl_$test.c" "$stage/compat.o" \
        -lEGL -lGL -lm -o "$stage/$test"
    EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 "$stage/$test"
done
for option in --no-map --fail-map; do
    EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 "$stage/geometry" "$option"
done

fetch() {
    local url=$1 file=$2 expected=$3
    if ! printf '%s  %s\n' "$expected" "$file" | sha256sum --check --status 2>/dev/null; then
        curl -fsSL --retry 3 --retry-all-errors "$url" -o "$stage/download"
        printf '%s  %s\n' "$expected" "$stage/download" | sha256sum --check --status
        mv "$stage/download" "$file"
    fi
}
lwjgl_url=https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl/2.9.4-nightly-20150209
fetch "$lwjgl_url/lwjgl-2.9.4-nightly-20150209.jar" \
    "$cache/lwjgl.jar" 833e721817f70d1445eec13d8ce5a86e12af70efac5014356302e2bbc68b3fe2
fetch https://maven.fabricmc.net/org/ow2/asm/asm/9.6/asm-9.6.jar \
    "$cache/asm.jar" 3c6fac2424db3d4a853b669f4e3d1d9c3c552235e19a319673f887083c2303a1
bash scripts/android/lwjgl2/prepare.sh "$cache/lwjgl.jar" "$stage/lwjgl" "$cache/asm.jar"
mkdir -p "$stage/ime-test"
javac --release 8 -cp "$stage/lwjgl/bamboo-lwjgl2.jar" \
    -d "$stage/ime-test" test/android/java/LegacyGameTextTest.java
jar uf "$stage/lwjgl/bamboo-lwjgl2.jar" -C "$stage/ime-test" .
java -cp "$stage/lwjgl/bamboo-lwjgl2.jar" org.lwjgl.opengl.LegacyGameTextTest
jdk=$(dirname "$(dirname "$(readlink -f "$(command -v javac)")")")
cc -std=c11 -Wall -Wextra -Werror -Wno-unused-parameter -shared -fPIC \
    -I "$jdk/include" -I "$jdk/include/linux" -I android/game/lwjgl2/compat \
    test/android/native/legacy_gl_capabilities_jni.c "$stage/compat.o" \
    -lEGL -lGL -lm -o "$stage/liblwjgl.so"
mkdir -p "$stage/classes"
javac -cp "$stage/lwjgl/bamboo-lwjgl2.jar" \
    -d "$stage/classes" test/android/java/LegacyGlCapabilitiesTest.java
EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 java -Xverify:all \
    "-Dorg.lwjgl.librarypath=$stage" \
    -cp "$stage/classes:$stage/lwjgl/bamboo-lwjgl2.jar" LegacyGlCapabilitiesTest
