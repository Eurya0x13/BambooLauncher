#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
test_root=${BAMBOO_ROOM_TEST_TMP:-$root/target}
mkdir -p "$test_root"
scratch=$(mktemp -d "$test_root/room-test.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
mapfile -t stubs < <(find "$root/test/android/java/room-stubs" -name '*.java' -print)
javac --release 8 -d "$scratch" "${stubs[@]}" \
    "$root/android/java/com/eurya0x13/bamboo/launcher/RoomConnection.java" \
    "$root/test/android/java/RoomConnectionTest.java"
java -ea -cp "$scratch" com.eurya0x13.bamboo.launcher.RoomConnectionTest
