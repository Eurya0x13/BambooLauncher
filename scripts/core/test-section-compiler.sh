#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
cache=${BAMBOO_JAVA_TEST_CACHE:-$root/target/java-tests}
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

# test-java.sh prepares the verified client, mappings and official libraries.
client="$stage/client.jar"
mappings="$cache/1.21.4.txt"
native="$cache/lwjgl-3.3.3-natives-linux.jar"
# The fixture shares Minecraft's default package, which cannot mix signed and
# unsigned classes. Keep class bytes intact while removing archive signatures.
python3 - "$cache/1.21.4.jar" "$client" <<'PY'
import sys
import zipfile
with zipfile.ZipFile(sys.argv[1]) as source, zipfile.ZipFile(sys.argv[2], "w") as dest:
    for entry in source.infolist():
        name = entry.filename.upper()
        if name.startswith("META-INF/") and name.endswith((".SF", ".RSA", ".DSA", ".EC")):
            continue
        dest.writestr(entry, source.read(entry))
PY
if ! printf '%s  %s\n' e663738c519a06f6d659882fa8e4e09af7f10e921929ee5cc54a7587f62ed4c9 "$native" | sha256sum --check --status 2>/dev/null; then
    curl -fsSL --retry 3 --retry-all-errors \
        https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-linux.jar -o "$stage/native.jar"
    printf '%s  %s\n' e663738c519a06f6d659882fa8e4e09af7f10e921929ee5cc54a7587f62ed4c9 "$stage/native.jar" | sha256sum --check --status
    mv "$stage/native.jar" "$native"
fi
python3 scripts/core/build-minecraft-agent.py "$cache" "$stage/agent.jar"
classpath="$stage/classes:$client:$cache/lwjgl-3.3.3.jar:$native:$cache/modern-libraries/*"
mkdir -p "$stage/classes"
javac -cp "$classpath" -d "$stage/classes" test/core/java/fixtures/section-compiler-1.21.4/ChunkCompilerFixture.java
for mode in off on; do
    if ! java -ea -Xverify:all -Dbamboo.terrain="$mode" -Dbamboo.minecraft.clientMappings="$mappings" \
        -javaagent:"$stage/agent.jar=$client" -cp "$classpath" ChunkCompilerFixture \
        > "$stage/$mode.log" 2>&1; then
        cat "$stage/$mode.log" >&2
        exit 1
    fi
    grep '^CHUNK_OUTPUT ' "$stage/$mode.log" > "$stage/$mode.output"
    test "$(wc -l < "$stage/$mode.output")" -eq 2
done
if ! grep -q 'section traversal prepared' "$stage/on.log"; then
    cat "$stage/on.log" >&2
    exit 1
fi
diff -u "$stage/off.output" "$stage/on.output"
cat "$stage/on.output"

# Compare actual legacy particle vertices as well as the section mesh.
javac -cp "$classpath:$stage/agent.jar" -d "$stage/classes" \
    test/core/java/fixtures/particle-quads/LegacyParticleVertices.java
for mode in off on; do
    patched=false
    [[ "$mode" == on ]] && patched=true
    java -ea -Xverify:all -Dbamboo.terrain="$mode" -Dbamboo.minecraft.clientMappings="$mappings" \
        -javaagent:"$stage/agent.jar=$client" -cp "$classpath:$stage/agent.jar" \
        dev.bamboo.qa.LegacyParticleVertices "$patched" "$stage/particle-$mode.bin"
done
cmp "$stage/particle-off.bin" "$stage/particle-on.bin"
echo 'Legacy particle vertices match'
