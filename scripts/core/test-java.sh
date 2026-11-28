#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
cache=${BAMBOO_JAVA_TEST_CACHE:-$root/target/java-tests}
mkdir -p "$cache"
mkdir -p "$cache/modern-libraries"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

python3 scripts/core/build-minecraft-agent.py "$cache" "$stage/agent.jar"
curl -fsSL --retry 3 --retry-all-errors \
    https://maven.fabricmc.net/org/ow2/asm/asm-analysis/9.11.1/asm-analysis-9.11.1.jar \
    -o "$cache/asm-analysis-9.11.1.jar"
printf '%s  %s\n' 3a91769287d0a186333d6e384e5d4eec37e4b8f705dcf920ff4aea4cc452fac2 \
    "$cache/asm-analysis-9.11.1.jar" | sha256sum --check --status

python3 - "$cache" <<'PY'
from hashlib import sha1
import json
from pathlib import Path
import sys
import urllib.request

cache = Path(sys.argv[1])
with urllib.request.urlopen("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json", timeout=30) as response:
    manifest = json.load(response)
for version_id in (
    "1.21.4", "1.17", "1.18.2", "1.16.5", "1.15", "1.14.4", "1.14.3", "1.14",
    "1.13.2", "1.12.2", "1.10", "1.8.2", "1.8", "1.7.10",
):
    version = next(item for item in manifest["versions"] if item["id"] == version_id)
    with urllib.request.urlopen(version["url"], timeout=30) as response:
        metadata = response.read()
    assert sha1(metadata).hexdigest() == version["sha1"]
    downloads = json.loads(metadata)["downloads"]
    names = [("client", version_id + ".jar")]
    if "client_mappings" in downloads:
        names.append(("client_mappings", version_id + ".txt"))
    for key, name in names:
        artifact = downloads[key]
        destination = cache / name
        if not destination.is_file() or sha1(destination.read_bytes()).hexdigest() != artifact["sha1"]:
            with urllib.request.urlopen(artifact["url"], timeout=120) as response:
                payload = response.read()
            assert sha1(payload).hexdigest() == artifact["sha1"]
            destination.write_bytes(payload)
    if version_id == "1.21.4":
        for library in json.loads(metadata)["libraries"]:
            artifact = library.get("downloads", {}).get("artifact")
            if not artifact or library["name"].startswith("org.lwjgl:"):
                continue
            destination = cache / "modern-libraries" / Path(artifact["path"]).name
            if not destination.is_file() or sha1(destination.read_bytes()).hexdigest() != artifact["sha1"]:
                with urllib.request.urlopen(artifact["url"], timeout=120) as response:
                    payload = response.read()
                assert sha1(payload).hexdigest() == artifact["sha1"]
                destination.write_bytes(payload)
PY

mkdir -p "$stage/classes"
python3 - "$cache" <<'PY'
from pathlib import Path
import runpy
import sys

module = runpy.run_path("scripts/core/build-minecraft-agent.py")
for key in ("lwjgl", "lwjgl-natives-linux", "opengl", "stb"):
    module["dependency"](Path(sys.argv[1]), key)
PY
classpath="$cache/asm-9.11.1.jar:$cache/asm-tree-9.11.1.jar:$cache/asm-analysis-9.11.1.jar:$cache/fabric-loader-0.16.14.jar:$cache/quilt-loader-0.30.2.jar:$cache/lwjgl-3.3.3.jar:$cache/lwjgl-opengl-3.3.3.jar:$cache/lwjgl-stb-3.3.3.jar:$cache/modern-libraries/*"
javac --release 17 -cp "$classpath" -sourcepath core/java:android/java:test/core/java:test/android/java \
    -d "$stage/classes" test/core/java/SectionTraversalTest.java \
    test/core/java/CubeCornerLayoutTest.java test/core/java/LegacyCubeVerticesTest.java test/core/java/ParticleQuadLayoutTest.java \
    test/core/java/TerrainFacingLayoutTest.java test/core/java/NativeAtlasVisibilityTest.java test/android/java/ModernAtlasTest.java \
    test/android/java/GpuHudTest.java
for test in SectionTraversalTest ModernAtlasTest; do
    java -ea -Xverify:all -cp "$stage/classes:$classpath" "dev.bamboo.terrain.$test" \
        "$cache/1.21.4.jar" "$cache/1.21.4.txt"
done
java -ea -Xverify:all -cp "$stage/classes:$classpath:$cache/lwjgl-3.3.3-natives-linux.jar:$stage/agent.jar" \
    dev.bamboo.terrain.NativeAtlasVisibilityTest \
    "$cache/1.13.2.jar" bundled "$cache/1.14.jar" bundled "$cache/1.14.4.jar" "$cache/1.14.4.txt" \
    "$cache/1.15.jar" "$cache/1.15.txt" "$cache/1.16.5.jar" "$cache/1.16.5.txt"
for test in CubeCornerLayoutTest LegacyCubeVerticesTest; do
    java -ea -Xverify:all -cp "$stage/classes:$classpath:$stage/agent.jar" "dev.bamboo.terrain.$test" \
        "$cache/1.7.10.jar" bundled "$cache/1.8.jar" bundled "$cache/1.8.2.jar" bundled \
        "$cache/1.12.2.jar" bundled "$cache/1.13.2.jar" bundled "$cache/1.14.jar" bundled
done
java -ea -Xverify:all -cp "$stage/classes:$classpath:$stage/agent.jar" dev.bamboo.terrain.CubeCornerLayoutTest \
    "$cache/1.14.4.jar" "$cache/1.14.4.txt" "$cache/1.16.5.jar" "$cache/1.16.5.txt" \
    "$cache/1.21.4.jar" "$cache/1.21.4.txt"
java -ea -Xverify:all -cp "$stage/classes:$classpath:$stage/agent.jar" dev.bamboo.terrain.ParticleQuadLayoutTest \
    "!$cache/1.8.2.jar" bundled "$cache/1.10.jar" bundled "$cache/1.12.2.jar" bundled "$cache/1.13.2.jar" bundled \
    "$cache/1.14.jar" bundled "$cache/1.14.4.jar" "$cache/1.14.4.txt" "$cache/1.16.5.jar" "$cache/1.16.5.txt" \
    "$cache/1.21.4.jar" "$cache/1.21.4.txt"
java -ea -Xverify:all -cp "$stage/classes:$classpath:$stage/agent.jar" dev.bamboo.terrain.TerrainFacingLayoutTest \
    "!$cache/1.7.10.jar" bundled "$cache/1.8.jar" bundled "$cache/1.8.2.jar" bundled \
    "$cache/1.12.2.jar" bundled "$cache/1.13.2.jar" bundled "$cache/1.14.jar" bundled "$cache/1.14.3.jar" bundled \
    "$cache/1.14.4.jar" "$cache/1.14.4.txt" \
    "$cache/1.15.jar" "$cache/1.15.txt" "$cache/1.16.5.jar" "$cache/1.16.5.txt" "$cache/1.17.jar" "$cache/1.17.txt" \
    "$cache/1.18.2.jar" "$cache/1.18.2.txt" "$cache/1.21.4.jar" "$cache/1.21.4.txt"
java -ea -Xverify:all -cp "$stage/classes:$classpath" dev.bamboo.terrain.GpuHudTest \
    "$cache/1.21.4.jar" "$(sha1sum "$cache/1.21.4.jar" | cut -d' ' -f1)"

curl -fsSL --retry 3 --retry-all-errors \
    https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl/2.9.4-nightly-20150209/lwjgl-2.9.4-nightly-20150209.jar \
    -o "$cache/lwjgl-2.9.4.jar"
printf '%s  %s\n' 833e721817f70d1445eec13d8ce5a86e12af70efac5014356302e2bbc68b3fe2 \
    "$cache/lwjgl-2.9.4.jar" | sha256sum --check --status
mobilegl=$(bash scripts/android/mobilegl/checkout-mobilegl.sh "$cache/mobilegl")
javac --release 17 -cp "$cache/asm-9.11.1.jar" -d "$stage/classes" test/android/java/LegacyGlScopeTest.java
java --class-path "$stage/classes:$cache/asm-9.11.1.jar" LegacyGlScopeTest \
    "$cache/1.12.2.jar" "$cache/lwjgl-2.9.4.jar" \
    "$mobilegl/MobileGL/MG_Impl/GetProcAddress.cpp" android/third_party/lwjgl2/zig-gl-entries.txt
if [[ -n "${JAVA_HOME_17_X64:-}" ]]; then
    PATH="$JAVA_HOME_17_X64/bin:$PATH" bash scripts/android/lwjgl2/prepare.sh \
        "$cache/lwjgl-2.9.4.jar" "$stage/lwjgl" "$cache/asm-9.11.1.jar"
else
    bash scripts/android/lwjgl2/prepare.sh "$cache/lwjgl-2.9.4.jar" "$stage/lwjgl" "$cache/asm-9.11.1.jar"
fi
legacy_classpath="$classpath:$stage/lwjgl/bamboo-lwjgl2.jar:$cache/launchwrapper-1.12.jar"
javac --release 17 -cp "$legacy_classpath" -sourcepath core/java:android/java:test/android/java \
    -d "$stage/classes" test/android/java/LegacyHardwareTest.java
java -ea -Xverify:all -cp "$stage/classes:$legacy_classpath" dev.bamboo.legacy.LegacyHardwareTest "$cache/1.12.2.jar"
