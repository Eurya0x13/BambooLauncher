#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
cache=${BAMBOO_LEGACY_JAVA_CACHE:-$root/target/legacy-java-tests}
mkdir -p "$cache/libraries"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

python3 - "$cache" <<'PY'
from hashlib import sha1
import json
from pathlib import Path
import sys
import urllib.request

cache = Path(sys.argv[1])
with urllib.request.urlopen("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json", timeout=30) as source:
    manifest = json.load(source)
version = next(item for item in manifest["versions"] if item["id"] == "1.12.2")
with urllib.request.urlopen(version["url"], timeout=30) as source:
    metadata = source.read()
assert sha1(metadata).hexdigest() == version["sha1"]
metadata = json.loads(metadata)
artifacts = [(metadata["downloads"]["client"], cache / "1.12.2.jar")]
older = next(item for item in manifest["versions"] if item["id"] == "1.8.9")
with urllib.request.urlopen(older["url"], timeout=30) as source:
    older_metadata = source.read()
assert sha1(older_metadata).hexdigest() == older["sha1"]
artifacts.append((json.loads(older_metadata)["downloads"]["client"], cache / "1.8.9.jar"))
for library in metadata["libraries"]:
    artifact = library.get("downloads", {}).get("artifact")
    if artifact and not library["name"].startswith("org.lwjgl.lwjgl:lwjgl:"):
        artifacts.append((artifact, cache / "libraries" / Path(artifact["path"]).name))
for artifact, path in artifacts:
    if not path.is_file() or sha1(path.read_bytes()).hexdigest() != artifact["sha1"]:
        with urllib.request.urlopen(artifact["url"], timeout=120) as source:
            data = source.read()
        assert sha1(data).hexdigest() == artifact["sha1"]
        path.write_bytes(data)
PY

fetch() {
    local url=$1 file=$2 expected=$3
    if ! printf '%s  %s\n' "$expected" "$file" | sha256sum --check --status 2>/dev/null; then
        curl -fsSL --retry 3 --retry-all-errors "$url" -o "$stage/download"
        printf '%s  %s\n' "$expected" "$stage/download" | sha256sum --check --status
        mv "$stage/download" "$file"
    fi
}
for artifact in asm asm-tree asm-commons; do
    case "$artifact" in
        asm) digest=3c6fac2424db3d4a853b669f4e3d1d9c3c552235e19a319673f887083c2303a1 ;;
        asm-tree) digest=c43ecf17b539c777e15da7b5b86553b377e2d39a683de6285567d5283888e7ef ;;
        asm-commons) digest=7aefd0d5c0901701c69f7513feda765fb6be33af2ce7aa17c5781fc87657c511 ;;
    esac
    fetch "https://repo.maven.apache.org/maven2/org/ow2/asm/$artifact/9.6/$artifact-9.6.jar" "$cache/$artifact-9.6.jar" "$digest"
done
fetch https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl/2.9.4-nightly-20150209/lwjgl-2.9.4-nightly-20150209.jar \
    "$cache/lwjgl.jar" 833e721817f70d1445eec13d8ce5a86e12af70efac5014356302e2bbc68b3fe2
bash scripts/android/lwjgl2/prepare.sh "$cache/lwjgl.jar" "$stage/lwjgl" "$cache/asm-9.6.jar"
bash scripts/android/lwjgl2/build-hardware-agent.sh "$cache" "$stage/agent.jar"
classpath="$stage/classes:$stage/agent.jar:$stage/lwjgl/bamboo-lwjgl2.jar:$cache/asm-9.6.jar:$cache/asm-tree-9.6.jar:$cache/libraries/*"
mkdir -p "$stage/classes"
javac --release 17 -cp "$classpath" -d "$stage/classes" \
    test/android/java/LegacyAtlasTest.java test/android/java/LegacyDebugTextTest.java
for test in LegacyAtlasTest LegacyDebugTextTest; do
    java -ea -Xverify:all -cp "$classpath" "dev.bamboo.legacy.$test" \
        "$cache/1.8.9.jar" 3870888a6c3d349d3771a3e9d16c9bf5e076b908 \
        "$cache/1.12.2.jar" 0f275bc1547d01fa5f56ba34bdc87d981ee12daf
done

zig build-obj android/game/lwjgl2/compat/compat.zig -lc -O ReleaseFast -fPIC \
    "-femit-bin=$stage/compat.o"
jdk=$(dirname "$(dirname "$(readlink -f "$(command -v javac)")")")
cc -std=c11 -Wall -Wextra -Werror -Wno-unused-parameter -shared -fPIC \
    -I "$jdk/include" -I "$jdk/include/linux" -I android/game/lwjgl2/compat \
    test/android/native/legacy_gl_capabilities_jni.c "$stage/compat.o" \
    -lEGL -lGL -lm -o "$stage/liblwjgl.so"
utility="$cache/libraries/lwjgl_util-2.9.4-nightly-20150209.jar"
javac --release 17 -cp "$classpath" -d "$stage/classes" test/android/java/LegacyLwjglBindingTest.java
EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 java -ea -Xverify:all \
    "-javaagent:$stage/agent.jar=$cache/1.12.2.jar" \
    -Dbamboo.android.legacyMobileGL=true \
    -Dbamboo.android.clientSha1=0f275bc1547d01fa5f56ba34bdc87d981ee12daf \
    "-Dorg.lwjgl.librarypath=$stage" -cp "$utility:$classpath:$cache/1.12.2.jar" \
    dev.bamboo.legacy.LegacyLwjglBindingTest "$cache/1.12.2.jar" \
    0f275bc1547d01fa5f56ba34bdc87d981ee12daf "$stage/lwjgl/bamboo-lwjgl2.jar" "$utility"
