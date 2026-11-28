#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
cache=${BAMBOO_MODERN_TEST_CACHE:-$root/target/modern-java-tests}
mkdir -p "$cache"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

# Obtain the exact named client and Linux libraries from Mojang's manifest.
python3 - "$cache" "$stage/classpath" <<'PY'
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha1
import json
from pathlib import Path
import sys
import time
from urllib.request import urlopen

cache, classpath = map(Path, sys.argv[1:])
def read(url):
    for attempt in range(4):
        try:
            with urlopen(url, timeout=120) as response:
                return response.read()
        except OSError:
            if attempt == 3:
                raise
            time.sleep(attempt + 1)
manifest = json.loads(read('https://piston-meta.mojang.com/mc/game/version_manifest_v2.json'))
version = next(item for item in manifest['versions'] if item['id'] == '26.3')
payload = read(version['url'])
assert sha1(payload).hexdigest() == version['sha1']
metadata = json.loads(payload)
def save(item):
    artifact, destination = item
    destination.parent.mkdir(parents=True, exist_ok=True)
    if not destination.is_file() or sha1(destination.read_bytes()).hexdigest() != artifact['sha1']:
        data = read(artifact['url'])
        assert sha1(data).hexdigest() == artifact['sha1'], destination
        destination.write_bytes(data)
    return destination
items = [(metadata['downloads']['client'], cache / '26.3.jar')]
for library in metadata['libraries']:
    rules = library.get('rules')
    allowed = not rules
    for rule in rules or []:
        os_rule = rule.get('os', {})
        if (not os_rule.get('name') or os_rule['name'] == 'linux') and not rule.get('features'):
            allowed = rule['action'] == 'allow'
    artifact = library.get('downloads', {}).get('artifact')
    if allowed and artifact:
        items.append((artifact, cache / 'libraries' / artifact['path']))
with ThreadPoolExecutor(max_workers=6) as executor:
    paths = list(executor.map(save, items))
classpath.write_text(':'.join(map(str, paths)))
PY

client="$cache/26.3.jar"
python3 scripts/core/build-minecraft-agent.py "$cache" "$stage/agent.jar"
classpath="$stage/classes:$(cat "$stage/classpath"):$stage/agent.jar"
mkdir -p "$stage/classes"
javac -cp "$classpath" -d "$stage/classes" \
    test/core/java/fixtures/cube-corners-26.3/CubeCornerVerticesTest.java \
    test/core/java/fixtures/particle-quads/ParticleQuadVerticesTest.java \
    test/core/java/fixtures/batched-atlas-26.3/BatchedAtlasRefreshTest.java
for test in CubeCornerVerticesTest ParticleQuadVerticesTest; do
    for mode in off on; do
        patched=false
        [[ "$mode" == on ]] && patched=true
        java -ea -Xverify:all -Dbamboo.terrain="$mode" -javaagent:"$stage/agent.jar=$client" \
            -cp "$classpath" "$test" "$patched" "$stage/$test-$mode.bin"
    done
    cmp "$stage/$test-off.bin" "$stage/$test-on.bin"
done
java -ea -Xverify:all -Dbamboo.terrain=on -javaagent:"$stage/agent.jar=$client" \
    -cp "$classpath" BatchedAtlasRefreshTest
echo 'Modern cube, particle and atlas tests passed'
