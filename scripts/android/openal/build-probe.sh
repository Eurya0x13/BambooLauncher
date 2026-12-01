#!/usr/bin/env bash
# Build the acoustic playback A/B separately from the Minecraft launcher.
set -euo pipefail
here="$(cd -- "$(dirname -- "$0")" && pwd)"
root="$(cd -- "$here/../../.." && pwd)"
cache="$(mkdir -p -- "${1:?pass a build directory}" && cd -- "$1" && pwd)"
key="${2:?pass the validation keystore}"
sdk="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Android/Sdk}}"
ndk="${ANDROID_NDK_HOME:-$sdk/ndk/30.0.16138531}"
tools="$sdk/build-tools/36.0.0"
jar="$sdk/platforms/android-34/android.jar"
src="$root/test/android/openal"
work=$(mktemp -d "$cache/apk.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
native="$work/lib/arm64-v8a"
case "${3:-auto}" in
    auto) test_opensl=OFF ;;
    opensles) test_opensl=ON ;;
    *) echo "probe backend must be auto or opensles" >&2; exit 2 ;;
esac
bash "$here/build.sh" "$cache" "$ndk" "$native" "$test_opensl"
"$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android29-clang" \
    -Wall -Wextra -Werror -fPIC -shared -O2 "$src/player.c" -I "$cache/openal-soft-1.24.3/include" \
    -L "$native" -lopenal -Wl,--no-undefined -o "$native/libbamboo_audio_probe.so"
mkdir "$work/classes"
javac --release 8 -cp "$jar" -d "$work/classes" "$src/ProbeActivity.java" "$src/Pulse.java" \
    "$root/android/java/dev/bamboo/game/OpenALOutput.java"
mapfile -d '' classes < <(find "$work/classes" -name '*.class' -print0)
"$tools/d8" --min-api 29 --lib "$jar" --output "$work" "${classes[@]}"
"$tools/aapt2" link -I "$jar" --manifest "$src/AndroidManifest.xml" -o "$work/unsigned.apk"
python3 - "$work" <<'PY'
from pathlib import Path
from zipfile import ZipFile
import sys
work=Path(sys.argv[1])
native=work/'lib/arm64-v8a'
with ZipFile(work/'unsigned.apk', 'a') as z:
    for file in [work/'classes.dex', *native.glob('*.so')]:
        z.write(file, file.relative_to(work))
    for file in (native/'openal-notices').iterdir():
        z.write(file, 'assets/licenses/openal/'+file.name)
PY
"$tools/zipalign" -P 16 -f 4 "$work/unsigned.apk" "$work/aligned.apk"
"$tools/apksigner" sign --v4-signing-enabled false --ks "$key" --ks-pass pass:android \
    --out "$work/signed.apk" "$work/aligned.apk"
"$tools/apksigner" verify "$work/signed.apk"
mv "$work/signed.apk" "$cache/Bamboo-OpenAL-latency-qa.apk"
