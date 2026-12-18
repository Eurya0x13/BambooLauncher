#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
assets=$(realpath "${1:?pass the prepared Android game-assets directory}")
shift
if (( $# > 2 )); then
    echo "Usage: $0 game-assets [modern-client.jar [client-mappings.txt]]" >&2
    exit 2
fi
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

"${CC:-cc}" -std=c11 -Wall -Wextra -Werror -I "$root/android/game/host" \
    "$root/test/android/native/c/startup_state_test.c" -o "$stage/startup-state-test"
"$stage/startup-state-test"

classpath="$assets/asm-9.11.1.jar:$assets/asm-tree-9.11.1.jar:$assets/asm-commons-9.11.1.jar"
java="$root/android/java/dev/bamboo"
javac --release 8 -d "$stage" "$java/startup/StartupSignals.java"
javac --release 17 -cp "$stage:$classpath" -sourcepath "$root/android/java" -d "$stage" \
    "$java/terrain/LwjglJniTable.java" "$root/test/android/java/LwjglJniTableTest.java" \
    "$java/terrain/VulkanSurfacePatch.java" "$root/test/android/java/VulkanSurfacePatchTest.java" \
    "$java/terrain/StartupNames.java" "$java/terrain/StartupPatch.java" \
    "$java/legacy/StartupModProgress.java" "$java/terrain/StartupModProgress.java" \
    "$java/input/TextWidgetPatch.java" "$root/test/android/java/TextWidgetPatchTest.java" \
    "$root/test/android/java/StartupPatchTest.java" \
    "$root/test/android/java/StartupModProgressTest.java"
java -Xverify:all -cp "$stage:$classpath" \
    dev.bamboo.terrain.LwjglJniTableTest "$assets/lwjgl-3.3.3.jar"
java -Xverify:all -cp "$stage:$classpath" dev.bamboo.terrain.StartupPatchTest "$@"
if (( $# > 0 )); then
    java -Xverify:all -cp "$stage:$classpath" dev.bamboo.terrain.VulkanSurfacePatchTest "$1"
fi
java -Xverify:all -cp "$stage:$classpath" dev.bamboo.terrain.StartupModProgressTest
java -Xverify:all -cp "$stage:$classpath" dev.bamboo.input.TextWidgetPatchTest
echo "Android startup host checks passed"
