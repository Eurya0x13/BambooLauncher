#!/usr/bin/env bash
# Usage: test-linux-update.sh <trusted release tar.gz> <version> <published SHA-256>
set -euo pipefail
archive=$(realpath "${1:?missing release archive}")
export BAMBOO_RELEASE_VERSION=${2:?missing version}
export BAMBOO_RELEASE_SHA256=${3:?missing SHA-256}
[[ $BAMBOO_RELEASE_VERSION =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ $BAMBOO_RELEASE_SHA256 =~ ^[a-f0-9]{64}$ ]]

cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR="$PWD/target"
mkdir -p target
export TMPDIR="$CARGO_TARGET_DIR"
dir=$(mktemp -d "$TMPDIR/update-test.XXXXXXXX")
cleanup() {
    if [[ -n ${server:-} ]]; then
        kill "$server" 2>/dev/null || true
        wait "$server" || true
    fi
    rm -rf -- "$dir"
}
trap cleanup EXIT
export TMPDIR=$dir
cp "$archive" "$dir/release.tar.gz"
echo "$BAMBOO_RELEASE_SHA256  $dir/release.tar.gz" | sha256sum -c -
suite=$(cargo test --profile fast --locked -p bamboo-update --lib --no-run \
    --message-format=json-render-diagnostics | python3 -c '
import json, sys
for line in sys.stdin:
    entry = json.loads(line)
    if entry.get("executable") and entry["target"]["name"] == "bamboo_update":
        print(entry["executable"])
')
test -x "$suite"
export BAMBOO_UPDATE_FIXTURE="$dir"
export HOME="$dir/home" XDG_CONFIG_HOME="$dir/config" XDG_DATA_HOME="$dir/data"
export XDG_CACHE_HOME="$dir/cache" XDG_RUNTIME_DIR="$dir/run" XDG_STATE_HOME="$dir/state"
unset WAYLAND_DISPLAY DISPLAY XAUTHORITY BAMBOO_CURSEFORGE_PREVIEW
mkdir -m 700 "$HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$XDG_RUNTIME_DIR" "$XDG_STATE_HOME"
instance="$XDG_DATA_HOME/BambooLauncher/instances/instance-update"
mkdir -p "$instance/game"
echo '{"name":"Update","version":"1.21.1","location":"isolated"}' >"$instance/instance.json"
cat >"$dir/bus.conf" <<EOF
<busconfig>
  <type>session</type>
  <listen>unix:abstract=bamboo-update-$BASHPID</listen>
  <policy context="default">
    <allow own="*"/>
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
  </policy>
</busconfig>
EOF

run_case() {
    dbus-run-session --config-file="$dir/bus.conf" -- "$suite" \
        --ignored --nocapture linux_release_window_and_rollback \
        | tee "$dir/result"
    grep -q 'test result: ok. 1 passed' "$dir/result"
}
run_case
Xvfb -displayfd 3 -screen 0 1280x720x24 -nolisten tcp 3>"$dir/display" &
server=$!
for _ in {1..100}; do
    [[ -s $dir/display ]] && break
    sleep .1
done
kill -0 "$server"
read -r number <"$dir/display"
[[ $number =~ ^[0-9]+$ ]]
export DISPLAY=:$number

# Launch the restored file itself before replacing it again.
dbus-run-session --config-file="$dir/bus.conf" -- bash -eu -c '
    cd "$BAMBOO_UPDATE_FIXTURE"
    ./bamboo-launcher --bamboo-update-started >ready &
    child=$!
    trap "kill $child 2>/dev/null || true; wait $child || true" EXIT
    for _ in {1..450}; do
        kill -0 "$child"
        if grep -Fxq "BAMBOO_WINDOW_READY $BAMBOO_RELEASE_VERSION" ready; then
            echo "Restored launcher ready"
            exit 0
        fi
        sleep .1
    done
    exit 1
'
run_case
tar -xOzf "$dir/release.tar.gz" bamboo-launcher | cmp - "$dir/bamboo-launcher"
