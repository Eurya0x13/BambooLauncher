#!/usr/bin/env bash
# Host regressions always run. Select the installed dedicated pacing APK for a device run.
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
if (( $# > 2 )); then echo "Usage: $0 [adb-serial [expected-pacing.apk]]" >&2; exit 2; fi
cache=${BAMBOO_PACING_TEST_CACHE:-$root/target/pacing-checks}
bash scripts/android/build-frame-context.sh "$cache" "$cache/frame-lifecycle.jar"
bash scripts/android/test-presenter.sh
bash scripts/android/test-room-connection.sh
PYTHONPATH="$root/scripts/android${PYTHONPATH:+:$PYTHONPATH}" \
    python3 -B -m unittest discover -s test/android/python
if (( $# >= 1 )); then
    bash scripts/android/test-pacing-android.sh "$@"
fi
