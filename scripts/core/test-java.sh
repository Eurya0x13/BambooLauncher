#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
cache=${BAMBOO_JAVA_TEST_CACHE:-$root/target/java-tests}
mkdir -p "$cache"
mkdir -p "$cache/modern-libraries"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
bash scripts/core/prepare-agent-deps.sh "$cache"

python3 - "$cache" <<'PY'
from hashlib import sha1
import json
from pathlib import Path
import sys
import urllib.request

cache = Path(sys.argv[1])
with urllib.request.urlopen("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
                        timeout=30) as response:
    manifest = json.load(response)
for version_id in ("1.21.4", "1.12.2", "1.20.1", "26.4"):
    version = next(item for item in manifest["versions"] if item["id"] == version_id)
    with urllib.request.urlopen(version["url"], timeout=30) as response:
        metadata = response.read()
    assert sha1(metadata).hexdigest() == version["sha1"]
    downloads = json.loads(metadata)["downloads"]
    names = [("client", version_id + ".jar")]
    for key, name in names:
        artifact = downloads[key]
        destination = cache / name
        if (not destination.is_file()
                or sha1(destination.read_bytes()).hexdigest() != artifact["sha1"]):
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
            if (not destination.is_file()
                    or sha1(destination.read_bytes()).hexdigest() != artifact["sha1"]):
                with urllib.request.urlopen(artifact["url"], timeout=120) as response:
                    payload = response.read()
                assert sha1(payload).hexdigest() == artifact["sha1"]
                destination.write_bytes(payload)
PY

mkdir -p "$stage/classes"
classpath="$cache/asm-9.11.1.jar:$cache/asm-tree-9.11.1.jar:$cache/lwjgl-3.3.3.jar"
classpath+=":$cache/lwjgl-opengl-3.3.3.jar:$cache/modern-libraries/*"
javac --release 17 -cp "$classpath" -sourcepath android/java:test/android/java \
    -d "$stage/classes" test/android/java/{GpuHudTest,FrameLimitHookTest}.java
java -ea -Xverify:all -cp "$stage/classes:$classpath" dev.bamboo.terrain.FrameLimitHookTest \
    "$cache"/{1.20.1,1.21.4,26.4}.jar
bash scripts/android/check-startup.sh "$cache" "$cache/26.4.jar"
java -ea -Xverify:all -cp "$stage/classes:$classpath" dev.bamboo.terrain.GpuHudTest \
    "$cache/1.21.4.jar" "$(sha1sum "$cache/1.21.4.jar" | cut -d' ' -f1)"

lwjgl_url=https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl/2.9.4-nightly-20150209
curl -fsSL --retry 3 --retry-all-errors \
    "$lwjgl_url/lwjgl-2.9.4-nightly-20150209.jar" \
    -o "$cache/lwjgl-2.9.4.jar"
printf '%s  %s\n' 833e721817f70d1445eec13d8ce5a86e12af70efac5014356302e2bbc68b3fe2 \
    "$cache/lwjgl-2.9.4.jar" | sha256sum --check --status
mobilegl=$(bash scripts/android/mobilegl/checkout-mobilegl.sh "$cache/mobilegl")
javac --release 17 -cp "$cache/asm-9.11.1.jar" \
    -d "$stage/classes" test/android/java/LegacyGlScopeTest.java
java --class-path "$stage/classes:$cache/asm-9.11.1.jar" LegacyGlScopeTest \
    "$cache/1.12.2.jar" "$cache/lwjgl-2.9.4.jar" \
    "$mobilegl/MobileGL/MG_Impl/GetProcAddress.cpp" android/third_party/lwjgl2/zig-gl-entries.txt
if [[ -n "${JAVA_HOME_17_X64:-}" ]]; then
    PATH="$JAVA_HOME_17_X64/bin:$PATH" bash scripts/android/lwjgl2/prepare.sh \
        "$cache/lwjgl-2.9.4.jar" "$stage/lwjgl" "$cache/asm-9.11.1.jar"
else
    bash scripts/android/lwjgl2/prepare.sh \
        "$cache/lwjgl-2.9.4.jar" "$stage/lwjgl" "$cache/asm-9.11.1.jar"
fi
legacy_classpath="$classpath:$stage/lwjgl/bamboo-lwjgl2.jar"
javac --release 17 -cp "$legacy_classpath" -sourcepath android/java:test/android/java \
    -d "$stage/classes" test/android/java/LegacyHardwareTest.java
java -ea -Xverify:all -cp "$stage/classes:$legacy_classpath" \
    dev.bamboo.legacy.LegacyHardwareTest "$cache/1.12.2.jar"
