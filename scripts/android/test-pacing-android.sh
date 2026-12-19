#!/usr/bin/env bash
# Run against an installed pacing probe. Requires a device that supports Swappy
# for the active window. Does not install apps or change display settings.
set -euo pipefail
serial=${1:?pass the adb serial of a device with the pacing probe installed}

if (( $# > 2 )); then
    echo "Usage: $0 adb-serial [expected-pacing.apk]" >&2
    exit 2
fi

app=com.eurya0x13.bamboo.launcher.gameprobe
dir=files/pacing-checks

phone() {
    adb -s "$serial" "$@"
}

private() {
    phone shell run-as "$app" "$@"
}

if [[ -n "$(phone shell pidof "$app:game" || true)" ]]; then
    echo 'Close the running game probe before running these checks.' >&2
    exit 1
fi
if (( $# == 2 )); then
    apk_path=$(phone shell pm path "$app" | sed -n '1s/^package://p')
    [[ -n "$apk_path" ]] || { echo 'Pacing probe is not installed.' >&2; exit 1; }
    expected=$(sha256sum -- "$2" | cut -d' ' -f1)
    installed=$(phone shell sha256sum "$apk_path" | cut -d' ' -f1)
    [[ "$installed" == "$expected" ]] \
        || { echo 'Installed probe APK differs from the expected build.' >&2; exit 1; }
fi

private mkdir -p files
private mkdir "$dir"

# Invoked by the EXIT trap, including failed device assertions.
# shellcheck disable=SC2329
cleanup() {
    if (( $1 != 0 )); then
        private cat "$dir/result.tsv" >&2 || true
        if [[ -n "${pid:-}" ]]; then phone logcat -d --pid="$pid" -s BambooGame:I \
            | tail -24 >&2 || true; fi
    fi
    phone shell am force-stop "$app"
    private rm -f "$dir/result.tsv" "$dir/resumed-1" "$dir/resumed-2"
    private rmdir "$dir"
}
trap 'cleanup "$?"' EXIT
phone shell am start -W -n "$app/dev.bamboo.game.GameActivity" >/dev/null
for ((i=0; i<30; i++)); do
    pid=$(phone shell pidof "$app:game" || true)
    [[ -z "$pid" ]] || break
    sleep 0.5
done
[[ -n "$pid" ]] || { echo 'The probe process failed to start.' >&2; exit 1; }
# Select the game buffer layer by exact component. Its ID changes when Android
# destroys and recreates the window, even when the application PID survives.
activity="$app/dev.bamboo.game.GameActivity"
game_layer() {
    phone shell dumpsys SurfaceFlinger --list | awk -v prefix="$activity#" '
        index($0, prefix) == 1 && substr($0, length(prefix)+1) ~ /^[0-9]+$/ { print }
    '
}
wait_layer() {
    local old=$1 seen
    for ((j=0; j<50; j++)); do
        seen=$(game_layer)
        if [[ -n "$seen" && "$seen" != *$'\n'* && "$seen" != "$old" ]]; then
            printf '%s\n' "$seen"
            return 0
        fi
        sleep 0.25
    done
    echo 'Timed out waiting for a new game buffer layer.' >&2
    return 1
}
recreated=0
for ((i=0; i<60; i++)); do
    report=$(private cat "$dir/result.tsv" 2>/dev/null || true)
    cycle=$((recreated + 1))
    if [[ "$cycle" -le 2 && "$report" == *"surface_cycle_${cycle}"$'\tREADY'* ]]; then
        first=$(wait_layer '')
        phone shell am start -W -a android.intent.action.MAIN \
            -c android.intent.category.HOME >/dev/null
        for ((j=0; j<50; j++)); do
            [[ "$(game_layer)" == "$first" ]] || break
            sleep 0.25
        done
        [[ "$(game_layer)" != "$first" ]] \
            || { echo 'Old game layer is still present.' >&2; exit 1; }
        phone shell am start -W -n "$activity" >/dev/null
        next=$(wait_layer "$first")
        [[ "$pid" == "$(phone shell pidof "$app:game")" ]]
        printf 'Verified window replacement in PID %s: %s -> %s\n' "$pid" "$first" "$next" >&2
        private touch "$dir/resumed-$cycle"
        recreated=$cycle
    fi
    if [[ "$report" == *$'suite\t'* ]]; then
        printf '%s\n' "$report"
        [[ "$recreated" == 2 ]]
        [[ "${report##*$'\n'}" == $'suite\tPASS' ]]
        exit
    fi
    sleep 1
done
echo 'Timed out waiting for the pacing probe to write its result.' >&2
exit 1
