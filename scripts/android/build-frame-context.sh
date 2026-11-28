#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
java="$root/android/java"
probe="$java/dev/bamboo/probe"
cache=$(realpath -m "${1:?pass the Android game asset cache}")
output=$(realpath -m "${2:?pass the output probe JAR}")
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

asm="$cache/asm-9.6.jar"
commons="$cache/asm-commons-9.6.jar"
mkdir -p -- "$cache"
fetch_asm() {
    local artifact=$1 digest=$2 jar="$cache/$1-9.6.jar"
    if ! printf '%s  %s\n' "$digest" "$jar" | sha256sum --check --status 2>/dev/null; then
        if ! curl -fsSL --retry 2 --connect-timeout 15 --max-time 120 \
            "https://repo.maven.apache.org/maven2/org/ow2/asm/$artifact/9.6/$artifact-9.6.jar" -o "$stage/$artifact.jar"; then
            curl -fsSL --retry 2 --connect-timeout 15 --max-time 120 \
                "https://maven.fabricmc.net/org/ow2/asm/$artifact/9.6/$artifact-9.6.jar" -o "$stage/$artifact.jar"
        fi
        printf '%s  %s\n' "$digest" "$stage/$artifact.jar" | sha256sum --check --status
        install -m 644 "$stage/$artifact.jar" "$jar"
    fi
}
fetch_asm asm 3c6fac2424db3d4a853b669f4e3d1d9c3c552235e19a319673f887083c2303a1
fetch_asm asm-commons 7aefd0d5c0901701c69f7513feda765fb6be33af2ce7aa17c5781fc87657c511

mkdir "$stage/classes" "$stage/tools" "$stage/relocated"
javac --release 17 -cp "$asm" -d "$stage/classes" \
    "$probe/FrameLifecycle.java" "$probe/FramePacing.java" "$probe/PacingScenario.java"
unzip -oq "$asm" 'org/objectweb/asm/*.class' -d "$stage/classes"
javac --release 17 -cp "$asm:$commons" -d "$stage/tools" "$root/core/java/tools/RelocateAsm.java"
java -cp "$asm:$commons:$stage/tools" RelocateAsm "$stage/classes" "$stage/relocated" dev/bamboo/probe/asm/
printf 'Premain-Class: dev.bamboo.probe.FrameLifecycle\n' > "$stage/manifest.mf"
jar --create --file "$output" --manifest "$stage/manifest.mf" -C "$stage/relocated" . \
    -C "$root/core/java/third_party/asm" ASM-LICENSE
