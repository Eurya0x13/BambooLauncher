"""Check the borrowed carrier in a running Bamboo Launcher UI, using a disposable test APK."""

import argparse
import hashlib
import json
import re
import sys
import uuid
from pathlib import Path
from threading import Event, Thread

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--worker", required=True, type=Path)
parser.add_argument("--serial", required=True)
parser.add_argument("--apk", required=True, type=Path)
parser.add_argument("--output", required=True, type=Path)
args = parser.parse_args()
fixture = (
    args.worker
    / "core/tests/same-thread/host-tp-arm64/research/snappy/embedded"
)
sys.path.insert(0, str(fixture.resolve()))
from device import BAMBOO_ID, Device, verify_result

test_package = "dev.bamboo.qa.glibcrecovery"
target = "com.eurya0x13.bamboo.launcher"
device = Device("adb", args.serial, test_package)
launcher = Device("adb", args.serial, target)
if device.run("shell", "pidof", target, target + ":game", check=False):
    raise SystemExit(
        "The launcher or game is already running. Use an idle target."
    )
if device.run("shell", "pm", "path", test_package, check=False):
    raise SystemExit("The test package already exists.")

nonce = uuid.uuid4().hex
out = args.output / nonce
out.mkdir(parents=True)
sha = hashlib.sha256(args.apk.read_bytes()).hexdigest()
row = {
    "nonce": nonce,
    "mode": "bundled",
    "linux_resource": True,
    "artifact": BAMBOO_ID,
    "jit": "tiered",
    "carrier_recovery": True,
    "carrier_java": None,
    "carrier_fault": None,
    "carrier_signal": False,
    "carrier_wait": False,
    "carrier_compat": False,
    "test_apk_sha256": sha,
    "target_package": target,
    "target_apk_sha256": launcher.installed_sha(),
}


def foreground_if_frozen(done):
    # Some devices freeze the new target before Android enters the runner.
    while not done.wait(1):
        pid = launcher.run("shell", "pidof", target, check=False)
        if pid.isdecimal() and "freezer:/frozen" in launcher.run(
            "shell", "cat", f"/proc/{pid}/cgroup", check=False
        ):
            launcher.run(
                "shell",
                "am",
                "start",
                "-a",
                "android.intent.action.MAIN",
                "-c",
                "android.intent.category.LAUNCHER",
                "-n",
                target + "/.LauncherActivity",
            )
            return


installed = False
try:
    if (
        "Success"
        not in device.run(
            "install", "--streaming", "-t", str(args.apk), timeout=180
        ).splitlines()
    ):
        raise RuntimeError("Installation did not complete")

    installed = True
    if device.installed_sha() != sha:
        raise RuntimeError("Installed test APK differs from the input APK")

    since = device.run("shell", "date", "+%s") + ".000"
    raw = out / "instrumentation.txt"
    done = Event()
    foreground = Thread(target=foreground_if_frozen, args=(done,))

    foreground.start()

    try:
        row["observer"] = device.instrument(
            [
                "shell",
                "am",
                "instrument",
                "-w",
                "-r",
                "-e",
                "mode",
                "bundled",
                "-e",
                "nonce",
                nonce,
                "-e",
                "linux-resource",
                "true",
                "-e",
                "carrier-recovery",
                "true",
                test_package + "/dev.bamboo.test.recovery.BambooRecovery",
            ],
            raw,
            90,
        )
    finally:
        done.set()
        foreground.join()

    raw_text = raw.read_text()
    matches = re.findall(
        rf"^INSTRUMENTATION_STATUS: art_begin=ART_BEGIN "
        rf"nonce={nonce} mode=bundled pid=([1-9][0-9]*)$",
        raw_text,
        re.MULTILINE,
    )

    if len(matches) != 1:
        raise RuntimeError(
            "Expected one ART start reported by the launcher instrumentation"
        )

    row["pid"] = int(matches[0])
    logs = device.run(
        "logcat",
        "-d",
        "-b",
        "all",
        "-T",
        since,
        "--pid=" + str(row["pid"]),
        "-v",
        "threadtime,usec",
    )
    (out / "process.log").write_text(logs)
    row.update(
        verify_result(row, raw_text, logs, use_instrumentation_start=True)
    )
    marker = (f"INSTRUMENTATION_RESULT: launcher_ui=pid={row['pid']} tid={row['pid']} "
              f"activity={target}.LauncherActivity native_mapped=true")

    if raw_text.splitlines().count(marker) != 1:
        raise RuntimeError("Missing return to the actual launcher UI thread")

    if launcher.installed_sha() != row["target_apk_sha256"]:
        raise RuntimeError("Launcher APK changed during the run")

    row["launcher_ui_resumed"] = True
    row["status"] = "PASS"
except Exception as error:
    row.update(status="FAIL", error=str(error))
    raise
finally:
    try:
        if installed:
            if device.installed_sha() != sha:
                raise RuntimeError("Test APK changed before cleanup")
            row["cleanup"] = device.run("uninstall", test_package)
            if row["cleanup"] != "Success":
                raise RuntimeError("Test APK uninstall failed")
    finally:
        (out / "results.json").write_text(json.dumps(row, indent=2) + "\n")
        print(out)
