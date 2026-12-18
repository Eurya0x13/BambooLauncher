#!/usr/bin/env bash
set -euo pipefail
root="$(cd -- "$(dirname -- "$0")/../../.." && pwd)"
classes="$(mktemp -d)"
trap 'rm -rf -- "$classes"' EXIT
javac --release 8 -d "$classes" "$root/android/java/dev/bamboo/game/CapturePermission.java" \
    "$root/test/android/java/CapturePermissionTest.java"
java -cp "$classes" dev.bamboo.game.CapturePermissionTest
javac --release 8 -d "$classes" "$root/test/android/openal/"{Pulse,PulseTest}.java
java -cp "$classes" dev.bamboo.audioqa.PulseTest
jar="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Android/Sdk}}/platforms/android-34/android.jar"
if [[ -f "$jar" ]]; then
    javac --release 8 -cp "$jar" \
        -d "$classes" "$root/android/java/dev/bamboo/game/OpenALOutput.java" \
        "$root/test/android/openal/OutputDefaultsTest.java"
    java -cp "$classes:$jar" dev.bamboo.game.OutputDefaultsTest
fi
"${CXX:-c++}" -std=c++17 -Wall -Wextra -Werror -pthread -I "$root/test/android/openal" \
    -I "$root/android/game/openal" "$root/test/android/openal/PlaybackPolicyTest.cpp" \
    -o "$classes/playback-test"
"$classes/playback-test"
echo "Oboe stream fallback and buffer monitor tests passed"
