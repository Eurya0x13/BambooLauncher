#!/usr/bin/env bash
set -euo pipefail

cache="${1:?pass the Performance Tuner cache directory}"
native="${2:?pass the native library directory}"
payload="${3:?pass the APK assets directory}"
version=2.0.0
url="https://dl.google.com/android/maven2/androidx/games/games-performance-tuner/$version"
url+="/games-performance-tuner-$version.aar"
aar="$cache/games-performance-tuner-$version.aar"
digest=7f118f768003cce22029b4ac63fb0915c41d852196859a71cc77ce86757f3689
license_url=https://android.googlesource.com/platform/frameworks/opt/gamesdk
license_url+=/+/f81f888fe11e9540dd580edf5993232172ed3cbe/LICENSE
license_digest=00f7f4e6f379ec182639009fb3f5e84e683a0f0357c3ec67a89732a77ec15397

mkdir -p "$cache" "$native" "$payload/tuningfork" "$payload/licenses/tuningfork"
if ! printf '%s  %s\n' "$digest" "$aar" | sha256sum --check --status 2>/dev/null; then
    curl -fsSL --retry 2 --connect-timeout 15 --max-time 120 "$url" -o "$aar.part"
    printf '%s  %s\n' "$digest" "$aar.part" | sha256sum --check --status
    mv -- "$aar.part" "$aar"
fi
if ! printf '%s  %s\n' "$license_digest" "$cache/LICENSE" \
    | sha256sum --check --status 2>/dev/null; then
    curl -fsSL --retry 2 --connect-timeout 15 --max-time 60 "$license_url?format=TEXT" \
        | base64 -d > "$cache/LICENSE.part"
    printf '%s  %s\n' "$license_digest" "$cache/LICENSE.part" | sha256sum --check --status
    mv -- "$cache/LICENSE.part" "$cache/LICENSE"
fi
install -m 644 "$cache/LICENSE" "$payload/licenses/tuningfork/LICENSE"
printf 'AndroidX Games Performance Tuner %s\n%s\nSHA-256 %s\n' "$version" "$url" "$digest" \
    > "$payload/licenses/tuningfork/SOURCE.txt"

python3 - "$aar" "$cache/include" "$native" "$payload/tuningfork/tuningfork_settings.bin" <<'PY'
import struct
import sys
from pathlib import Path
from zipfile import ZipFile

aar, include, native, settings = map(Path, sys.argv[1:])
module = "prefab/modules/tuningfork/"
with ZipFile(aar) as sdk:
    headers = module + "include/"
    for entry in sdk.infolist():
        if entry.filename.startswith(headers) and not entry.is_dir():
            header = include / entry.filename.removeprefix(headers)
            header.parent.mkdir(parents=True, exist_ok=True)
            header.write_bytes(sdk.read(entry))
    (native / "libtuningfork.so").write_bytes(
        sdk.read(module + "libs/android.arm64-v8a/libtuningfork.so")
    )


def varint(value):
    result = bytearray()
    while value >= 128:
        result.append((value & 127) | 128)
        value >>= 7
    result.append(value)
    return bytes(result)


def integer(field, value):
    return varint(field << 3) + varint(value)


def message(field, payload):
    return varint((field << 3) | 2) + varint(len(payload)) + payload


# com.google.tuningfork.Settings from games-performance-tuner/proto/tuningfork.proto.
# TIME_BASED, 10s windows, six instruments, and one default annotation combination.
keys = (1, 2, 64000, 64001, 64002, 64003)
aggregation = integer(1, 1) + integer(2, 10000) + integer(3, len(keys)) + integer(4, 1)
histograms = bytearray()
for key in keys:
    bounds = b"\x15" + struct.pack("<f", 0) + b"\x1d" + struct.pack("<f", 50)
    histograms += message(2, integer(1, key) + bounds + integer(4, 100))
settings.write_bytes(message(1, aggregation) + histograms)
PY
