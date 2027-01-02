#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
mkdir -p "$root/target"
work=$(mktemp -d "$root/target/trim-test.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
export TMPDIR="$work"
jdk=$(dirname "$(dirname "$(readlink -f "$(command -v javac)")")")
cd "$work"
"$jdk/bin/javac" --release 17 -d . "$root/test/android/java/TrimFinalizer.java"
"${CC:-cc}" -std=c11 -O2 -Wall -Werror -Wextra -D_GNU_SOURCE -pthread \
    -I"$root/android/game" -I"$jdk/include" -I"$jdk/include/linux" \
    "$root/test/android/native/c/game_trim_test.c" "$root/android/game/host/jvm_tuning.c" \
    -L"$jdk/lib/server" -Wl,-rpath,"$jdk/lib/server" -ljvm -ldl -Wl,--wrap=madvise -o trim-test
./trim-test 2>&1 | tee trim.log
if grep -q 'WARNING in native method' trim.log; then exit 1; fi
[[ $(grep -c 'BAMBOO_GAME_TRIM gc_requested=1' trim.log) == 2 ]]
if grep -q 'BAMBOO_GAME_PAGEOUT' trim.log; then exit 1; fi
[[ $(grep -c 'Pause Full (System.gc())' trim.log) == 2 ]]

# A successful JNI call must not be reported as a completed collection.
JAVA_TOOL_OPTIONS="${JAVA_TOOL_OPTIONS:-} -XX:+DisableExplicitGC" ./trim-test >disabled.log 2>&1
[[ $(grep -c 'BAMBOO_GAME_TRIM gc_requested=1' disabled.log) == 2 ]]
if grep -Eq 'Pause Full|completed=1|WARNING in native method' disabled.log; then
    cat disabled.log
    exit 1
fi
