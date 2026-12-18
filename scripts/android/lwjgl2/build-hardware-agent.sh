#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "$0")/../../.." && pwd)"
cache="$(realpath "${1:?pass the game assets cache}")"
output="$(realpath -m "${2:?pass the output agent JAR}")"
asm="$cache/asm-9.6.jar"
tree="$cache/asm-tree-9.6.jar"
relocator="$asm:$cache/asm-commons-9.6.jar"
stage="$(mktemp -d)"
trap 'rm -rf -- "$stage"' EXIT

fetch_asm() {
    local artifact=$1 digest=$2
    bash "$root/scripts/android/fetch-maven.sh" "org/ow2/asm/$artifact/9.6/$artifact-9.6.jar" \
        "$cache/$artifact-9.6.jar" "$digest"
}
fetch_asm asm 3c6fac2424db3d4a853b669f4e3d1d9c3c552235e19a319673f887083c2303a1
fetch_asm asm-tree c43ecf17b539c777e15da7b5b86553b377e2d39a683de6285567d5283888e7ef
fetch_asm asm-commons 7aefd0d5c0901701c69f7513feda765fb6be33af2ce7aa17c5781fc87657c511

if [[ -n ${3:-} ]]; then
    source "$root/scripts/android/lwjgl2/cache.sh"
    inputs=$(sha256sum "$asm" "$tree" "$cache/asm-commons-9.6.jar" \
        "$root/android/java/dev/bamboo/startup/StartupSignals.java" \
        "$root/android/java/dev/bamboo/"{agent,input,legacy}/*.java \
        "$root/core/java/tools/RelocateAsm.java" "$root/core/java/third_party/asm/ASM-LICENSE")
    if lwjgl_cache_lookup "$3" agent "$inputs" "${output##*/}"; then
        install -m 644 "$entry/${output##*/}" "$output"
        exit 0
    fi
fi

mkdir -p "$stage/classes" "$stage/tools" "$stage/shaded" "$stage/startup"
javac --release 8 -d "$stage/startup" "$root/android/java/dev/bamboo/startup/StartupSignals.java"
javac --release 8 -Xlint:all -Werror \
    -cp "$asm:$tree:$stage/startup" -d "$stage/classes" \
    "$root/android/java/dev/bamboo/agent/"*.java \
    "$root/android/java/dev/bamboo/input/"*.java \
    "$root/android/java/dev/bamboo/legacy/"*.java
unzip -oq "$asm" 'org/objectweb/asm/*.class' -d "$stage/classes"
unzip -oq "$tree" 'org/objectweb/asm/tree/*.class' -d "$stage/classes"
javac --release 17 -cp "$relocator" -d "$stage/tools" "$root/core/java/tools/RelocateAsm.java"
java -cp "$relocator:$stage/tools" RelocateAsm "$stage/classes" \
    "$stage/shaded" dev/bamboo/legacy/asm/
printf 'Premain-Class: dev.bamboo.legacy.LegacyHardwareAgent\n' > "$stage/manifest.mf"
jar --create --file "$output" --manifest "$stage/manifest.mf" -C "$stage/shaded" . \
    -C "$root/core/java/third_party/asm" ASM-LICENSE
if [[ -n ${3:-} ]]; then
    lwjgl_cache_store "$output"
fi
