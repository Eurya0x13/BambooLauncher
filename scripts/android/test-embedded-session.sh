#!/usr/bin/env bash
set -euo pipefail

out=$(realpath "${1:?embedded-session build directory}")
jre=$(realpath "${2:?extracted ARM64 BambooJDK 17}")
adb=(adb -s "${3:?device serial}")
package=com.eurya0x13.bamboo.launcher.embeddedsession
activity="$package/dev.bamboo.game.GameActivity"
apk="$out/bamboo-embedded-session.apk"
bundle="$out/embedded-session.jar"
vm_hash=fdeb2cefb4b4dad07ab07f6bb72b79d8d81b2ed5de2e93f09fb99a0e5ad71fcf
modules_hash=c4592c1cb08042d288d8021065525490a1ba1a86c11bfc68eed6ae9314da21d7
(cd "$jre" && sha256sum -c <<< "$vm_hash  lib/server/libjvm.so
$modules_hash  lib/modules")

if "${adb[@]}" shell pm path "$package" | grep -q '^package:'; then
    printf 'The dedicated QA package is already installed.\n' >&2
    exit 1
fi

work=$(mktemp -d "$out/run.XXXXXX")
trap 'printf "Evidence %s\n" "$work"' EXIT
"${adb[@]}" install --streaming -t "$apk"
base=$("${adb[@]}" shell pm path "$package" | tr -d '\r')
apk_hash=$(sha256sum "$apk" | cut -d ' ' -f1)
installed_hash=$("${adb[@]}" shell sha256sum "${base#package:}" | cut -d ' ' -f1)
[[ "$apk_hash" == "$installed_hash" ]]
cleanup() {
    "${adb[@]}" uninstall "$package"
    printf 'Evidence %s\n' "$work"
}
trap cleanup EXIT

"${adb[@]}" shell run-as "$package" mkdir -p files/java17
tar -C "$jre" -czf "$work/jre.tar.gz" lib conf release
"${adb[@]}" shell -T run-as "$package" tar -xzf - -C files/java17 <"$work/jre.tar.gz"
"${adb[@]}" shell -T run-as "$package" sh -c "'cat > files/embedded-session.jar'" <"$bundle"
[[ $("${adb[@]}" shell run-as "$package" sha256sum files/java17/lib/server/libjvm.so | cut -d ' ' -f1) == "$vm_hash" ]]
[[ $("${adb[@]}" shell run-as "$package" sha256sum files/java17/lib/modules | cut -d ' ' -f1) == "$modules_hash" ]]
[[ $("${adb[@]}" shell run-as "$package" sha256sum files/embedded-session.jar | cut -d ' ' -f1) == "$(sha256sum "$bundle" | cut -d ' ' -f1)" ]]
rm -- "$work/jre.tar.gz"

since=$("${adb[@]}" shell date +%s | tr -d '\r').000
for run in 1 2; do
    "${adb[@]}" shell am start -W -n "$activity" >"$work/start-$run.log"
    for ((attempt = 0; attempt < 45; attempt++)); do
        "${adb[@]}" logcat -d -b all -T "$since" -v threadtime \
            BambooGame:I AndroidRuntime:E libc:F '*:S' >"$work/sessions.log"
        if [[ $(grep -c 'BAMBOO_SESSION_CLOSED pid=' "$work/sessions.log" || :) == "$run" ]]; then
            break
        fi
        sleep 1
    done
    [[ $attempt -lt 45 ]]
done
"${adb[@]}" shell pidof "$package" | tr -d '\r' >"$work/pid"
python3 - "$work" "$apk_hash" <<'PY'
import json
import re
import sys
from pathlib import Path

out = Path(sys.argv[1])
pid = (out / "pid").read_text().strip()
logs = (out / "sessions.log").read_text()
vms = re.findall(r"BAMBOO_SESSION_VM pid=(\d+) vm=(\S+) reused=([01])", logs)
java = re.findall(r"BAMBOO_SESSION_JAVA pid=(\d+) run=(\d+) surface=(\d+)", logs)
closed = re.findall(r"BAMBOO_SESSION_CLOSED pid=(\d+)", logs)
retired = re.findall(r"BAMBOO_SURFACE_RETIRED generation=(\d+)", logs)
exits = re.findall(r"\d+\s+\d+ [IE] BambooGame *: Game JVM exit (\d+)", logs)
assert len(vms) == len(java) == 2 and closed == [pid, pid], (vms, java, closed)
assert vms == [(pid, vms[0][1], "0"), (pid, vms[0][1], "1")], vms
assert [(entry[0], entry[1]) for entry in java] == [(pid, "1"), (pid, "2")], java
assert 0 < int(java[0][2]) < int(java[1][2]), java
assert retired == [entry[2] for entry in java], retired
assert exits == ["0", "0"], exits
result = {"status": "PASS", "apk_sha256": sys.argv[2], "pid": int(pid),
          "hotspot": vms[0][1], "window_generations": [int(row[2]) for row in java]}
(out / "results.json").write_text(json.dumps(result, indent=2) + "\n")
print(json.dumps(result))
PY
