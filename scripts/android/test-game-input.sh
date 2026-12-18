#!/usr/bin/env bash
set -euo pipefail
root="$(cd -- "$(dirname -- "$0")/../.." && pwd)"
sdk="${ANDROID_HOME:-$HOME/Android/Sdk}"
platform="$sdk/platforms/android-34/android.jar"
tools="$sdk/build-tools/36.0.0"
scratch="$(mktemp -d)"
device=(adb)
if [[ -n ${ANDROID_SERIAL:-} ]]; then device+=(-s "$ANDROID_SERIAL"); fi
package="dev.bamboo.qa.ime.p$$"
trap 'rm -rf -- "$scratch"; "${device[@]}" uninstall "$package" >/dev/null' EXIT
cd "$scratch"
mkdir classes
javac --release 8 -cp "$platform" -d classes \
    "$root/android/java/dev/bamboo/game/GameTextInput.java" \
    "$root/android/java/dev/bamboo/game/GameInputControls.java" \
    "$root/android/java/dev/bamboo/game/GameInputKeys.java" \
    "$root/android/java/dev/bamboo/game/GameEditConnection.java" \
    "$root/test/android/java/GameEditConnectionTest.java"
jar cf classes.jar -C classes .
"$tools/d8" --min-api 29 --lib "$platform" --output . classes.jar
cat > AndroidManifest.xml <<XML
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="$package">
    <uses-sdk android:minSdkVersion="29" android:targetSdkVersion="34"/>
    <application android:debuggable="true"/>
    <instrumentation android:name="dev.bamboo.game.GameEditConnectionTest"
        android:targetPackage="$package"/>
</manifest>
XML
"$tools/aapt2" link -I "$platform" --manifest AndroidManifest.xml -o check.apk
python3 - <<'PYZIP'
from zipfile import ZipFile
with ZipFile("check.apk", "a") as apk:
    apk.write("classes.dex")
PYZIP
keytool -genkeypair -keystore test.p12 -storepass android \
    -alias test -dname CN=Test -keyalg RSA -validity 1 >/dev/null 2>&1
"$tools/apksigner" sign --ks test.p12 --ks-pass pass:android check.apk
"${device[@]}" install check.apk
"${device[@]}" shell am instrument -w "$package/dev.bamboo.game.GameEditConnectionTest" \
    | tee results
rg -q 'result=Game IME tests passed' results
