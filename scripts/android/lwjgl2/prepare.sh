#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 3 ]]; then
    printf 'Usage: %s <Mojang LWJGL 2.9.4 JAR> <output-directory> <ASM 9.6 JAR>\n' "$0" >&2
    exit 2
fi

root="$(cd -- "$(dirname -- "$0")/../../.." && pwd)"
legacy_dir="$root/android/third_party/lwjgl2"
source_dir="$legacy_dir/java/org/lwjgl/opengl"
original_jar="$1"
output="$2"
asm="$3"
expected=833e721817f70d1445eec13d8ce5a86e12af70efac5014356302e2bbc68b3fe2
if ! printf '%s  %s\n' "$expected" "$original_jar" | sha256sum --check --status; then
    printf 'Expected the original Mojang LWJGL 2.9.4-nightly-20150209 JAR: %s\n' "$original_jar" >&2
    exit 1
fi

mkdir -p -- "$output"
staging="$(mktemp -d "$output/java.XXXXXX")"
trap 'rm -rf -- "$staging"' EXIT
mkdir -p "$staging/classes" "$staging/jni" "$staging/tools"
javac --release 8 -Xlint:all -Werror -classpath "$original_jar" \
    -d "$staging/classes" -h "$staging/jni" "$source_dir"/*.java
javac --release 17 -cp "$asm" \
    -d "$staging/tools" "$root/android/java/tools/PatchDesktopDisplayMode.java"
java -cp "$staging/tools:$asm" PatchDesktopDisplayMode "$original_jar" \
    "$staging/classes/org/lwjgl/opengl/Display.class"
javac --release 8 -Xlint:all -Werror -classpath "$original_jar" -d "$staging/classes" \
    "$root/android/game/lwjgl2/compat/BambooLegacyCapabilities.java"
javac --release 17 -cp "$asm" -d "$staging/tools" \
    "$root/android/java/tools/PatchLegacyGlCapabilities.java"
java -cp "$staging/tools:$asm" PatchLegacyGlCapabilities "$original_jar" \
    "$staging/classes/org/lwjgl/opengl/ContextCapabilities.class"
install -m 644 "$legacy_dir/zig-gl-entries.txt" "$staging/classes/org/lwjgl/opengl/"
cp -- "$original_jar" "$staging/bamboo-lwjgl2.jar"
# The upstream JAR seals its packages. Keep each stock and Bamboo class in that same JAR.
jar --update --file "$staging/bamboo-lwjgl2.jar" --date=2015-02-09T00:00:00Z \
    -C "$staging/classes" .
mv -- "$staging/bamboo-lwjgl2.jar" "$staging/jni/org_lwjgl_opengl_BambooWindow.h" "$output/"
