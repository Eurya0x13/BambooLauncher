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
    local artifact=$1 digest=$2 destination="$cache/$1-9.6.jar"
    if ! printf '%s  %s\n' "$digest" "$destination" | sha256sum --check --status 2>/dev/null; then
        if ! curl -fsSL --retry 2 --connect-timeout 15 --max-time 90 \
            "https://repo.maven.apache.org/maven2/org/ow2/asm/$artifact/9.6/$artifact-9.6.jar" -o "$stage/$artifact.jar"; then
            curl -fsSL --retry 2 --connect-timeout 15 --max-time 90 \
                "https://maven.fabricmc.net/org/ow2/asm/$artifact/9.6/$artifact-9.6.jar" -o "$stage/$artifact.jar"
        fi
        printf '%s  %s\n' "$digest" "$stage/$artifact.jar" | sha256sum --check --status
        install -m 644 "$stage/$artifact.jar" "$destination"
    fi
}
fetch_asm asm 3c6fac2424db3d4a853b669f4e3d1d9c3c552235e19a319673f887083c2303a1
fetch_asm asm-tree c43ecf17b539c777e15da7b5b86553b377e2d39a683de6285567d5283888e7ef
fetch_asm asm-commons 7aefd0d5c0901701c69f7513feda765fb6be33af2ce7aa17c5781fc87657c511

launchwrapper="$cache/launchwrapper-1.12.jar"
launchwrapper_sha=57f402b626d16cc2705bf2a37add7adbb074f0ca3b3102fa6e23aa303dae682f
if ! printf '%s  %s\n' "$launchwrapper_sha" "$launchwrapper" | sha256sum --check --status; then
    curl -fsSL --retry 2 --connect-timeout 15 --max-time 90 \
        https://libraries.minecraft.net/net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar \
        -o "$stage/launchwrapper-1.12.jar"
    printf '%s  %s\n' "$launchwrapper_sha" "$stage/launchwrapper-1.12.jar" | sha256sum --check --status
    install -m 644 "$stage/launchwrapper-1.12.jar" "$launchwrapper"
fi

mkdir -p "$stage/classes" "$stage/tools" "$stage/shaded" "$stage/startup"
javac --release 8 -d "$stage/startup" "$root/android/java/dev/bamboo/startup/StartupSignals.java"
javac --release 8 -Xlint:all -Werror -sourcepath "$root/core/java" \
    -cp "$asm:$tree:$launchwrapper:$stage/startup" -d "$stage/classes" \
    "$root/core/java/dev/bamboo/atlas/"*.java \
    "$root/core/java/dev/bamboo/legacy/"*.java \
    "$root/core/java/dev/bamboo/terrain/"{CubeCornerScratch,ParticleQuadScratch,TerrainFaceCulling}.java \
    "$root/android/java/dev/bamboo/input/"*.java \
    "$root/android/java/dev/bamboo/legacy/"*.java
unzip -oq "$asm" 'org/objectweb/asm/*.class' -d "$stage/classes"
unzip -oq "$tree" 'org/objectweb/asm/tree/*.class' -d "$stage/classes"
javac --release 17 -cp "$relocator" -d "$stage/tools" "$root/core/java/tools/RelocateAsm.java"
java -cp "$relocator:$stage/tools" RelocateAsm "$stage/classes" "$stage/shaded" dev/bamboo/legacy/asm/
printf 'Premain-Class: dev.bamboo.legacy.LegacyHardwareAgent\n' > "$stage/manifest.mf"
jar --create --file "$output" --manifest "$stage/manifest.mf" -C "$stage/shaded" . \
    -C "$root/core/java" dev/bamboo/terrain/legacy-renderer-mappings.txt \
    -C "$root/core/java/third_party/asm" ASM-LICENSE
