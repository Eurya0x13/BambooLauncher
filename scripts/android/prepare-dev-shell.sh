#!/usr/bin/env bash
# Prepare the opt-in validation variant without modifying the production manifest.
set -euo pipefail
root="$(cd -- "$(dirname -- "$0")/../.." && pwd -P)"
staging="$(cd -- "${1:?missing staging directory}" && pwd -P)"
ndk_bin="${2:?missing NDK bin directory}"
[[ "$staging" == "$root"/target/* ]] || {
    echo "Development shell staging must be inside $root/target" >&2
    exit 2
}

python3 -B - "$root/android/AndroidManifest.xml" "$staging/AndroidManifest.xml" <<'PY'
import sys
from xml.etree import ElementTree as ET

namespace = "http://schemas.android.com/apk/res/android"
ET.register_namespace("android", namespace)
android = "{" + namespace + "}"
name = android + "name"
value = android + "value"
manifest = ET.parse(sys.argv[1])
app = manifest.find("application")
if (
    manifest.getroot().get("package") != "com.eurya0x13.bamboo.launcher"
    or app is None
    or name in app.attrib
    or app.get(android + "debuggable") != "true"
    or app.get(android + "extractNativeLibs") != "true"
):
    raise SystemExit("Expected a debuggable Bamboo validation manifest")

launchers = [
    metadata
    for activity in app.findall("activity")
    if activity.get(name) == ".LauncherActivity"
    for metadata in activity.findall("meta-data")
    if metadata.get(name) == "android.app.lib_name"
]
if len(launchers) != 1 or launchers[0].get(value) != "bamboo_launcher":
    raise SystemExit("Expected LauncherActivity to load bamboo_launcher")

app.set(name, ".DevApplication")
app.set(android + "label", "Bamboo Launcher Dev")
launchers[0].set(value, "bamboo_bootstrap")
with open(sys.argv[2], "xb") as output:
    manifest.write(output, encoding="utf-8", xml_declaration=True)
PY

mkdir -p "$staging/lib/arm64-v8a"
"$ndk_bin/aarch64-linux-android29-clang" -shared -fPIC -fvisibility=hidden -O2 \
    -Wall -Wextra -Werror -Wl,-z,max-page-size=16384 -Wl,-z,defs \
    -Wl,-soname,libbamboo_bootstrap.so "$root/android/dev-shell/bootstrap.c" \
    -o "$staging/lib/arm64-v8a/libbamboo_bootstrap.so" -landroid -llog -ldl
