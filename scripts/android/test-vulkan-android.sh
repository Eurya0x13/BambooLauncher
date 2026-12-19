#!/usr/bin/env bash
# Run against an installed sdl3-vulkan probe built in the matching mode.
set -euo pipefail
root="$(cd -- "$(dirname -- "$0")/../.." && pwd)"
serial="${1:?pass the adb serial}"
mode="${2:?pass clear or draw}"
out="${3:?pass a screenshot and log output directory}"
case "$mode" in
    clear) app=com.eurya0x13.bamboo.launcher.vulkanprobe ;;
    draw) app=com.eurya0x13.bamboo.launcher.vulkanfeatureprobe ;;
    *) echo 'The Vulkan probe mode must be clear or draw' >&2; exit 2 ;;
esac
mkdir -p -- "$out"
activity="$app/dev.bamboo.game.GameActivity"

phone() {
    timeout 12 adb -s "$serial" "$@"
}

phone shell am force-stop "$app"
start="$(phone shell 'date +%m-%d\ %H:%M:%S.000')"
phone shell am start -W -n "$activity"
pid="$(phone shell pidof "$app:game")"

wait_for_log() {
    for attempt in {1..24}; do
        phone logcat -d --pid "$pid" -T "$start" \
            -s BambooGame BambooVulkanProbe > "$out/vulkan-probe.log"
        if rg -q "$1" "$out/vulkan-probe.log"; then return 0; fi
        if rg -q 'BambooVulkanProbe.*ERROR' "$out/vulkan-probe.log"; then break; fi
        sleep 0.5
    done

    tail -35 "$out/vulkan-probe.log" >&2
    return 1
}

wait_for_log 'PRESENT generation=[0-9]+ frame=1 '
# Let Android's Activity transition finish before inspecting the displayed pixels.
sleep 1
phone exec-out screencap -p > "$out/initial.png"
phone shell input keyevent KEYCODE_HOME
wait_for_log 'BAMBOO_SURFACE_RETIRED generation='
phone shell am start -W -n "$activity"
wait_for_log 'PRESENT generation=[0-9]+ frame=2 '
test "$pid" = "$(phone shell pidof "$app:game")"
sleep 1
phone exec-out screencap -p > "$out/resumed.png"
java "$root/test/android/java/VulkanProbePixels.java" "$mode" "$out/initial.png" "$out/resumed.png"
rg 'DEVICE |SWAPCHAIN |DRAW |PRESENT |BAMBOO_VK_SURFACE_' "$out/vulkan-probe.log"
