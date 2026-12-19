"""Build the self-distributed ARM64 manifest without modifying the QA manifest."""
from pathlib import Path
import re
import sys
import tomllib
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[2]
NS = "http://schemas.android.com/apk/res/android"
A = f"{{{NS}}}"
ET.register_namespace("android", NS)


def version_code(version):
    if not re.fullmatch(r"(0|[1-9][0-9]{0,3})(?:\.(0|[1-9][0-9]{0,2})){2}", version):
        raise ValueError("expected a stable version with minor and patch below 1000")

    major, minor, patch = map(int, version.split("."))
    code = 100 + major * 1_000_000 + minor * 1000 + patch

    if code > 2_100_000_000:
        raise ValueError("Android version code out of range")

    return code


def release_manifest(tag):
    version = tomllib.loads((ROOT / "core/Cargo.toml").read_text())["package"]["version"]
    ui_version = tomllib.loads((ROOT / "ui/Cargo.toml").read_text())["package"]["version"]

    if tag != f"v{version}" or version != ui_version:
        raise ValueError("tag must match both core and UI versions")

    manifest = ET.parse(ROOT / "android/AndroidManifest.xml")
    root = manifest.getroot()
    root.set(A + "versionCode", str(version_code(version)))
    root.set(A + "versionName", version)
    app = root.find("application")
    app.set(A + "debuggable", "false")
    ET.SubElement(app, "profileable", {A + "shell": "true"})
    root.insert(list(root).index(app), ET.Element("uses-permission", {
        A + "name": "android.permission.REQUEST_INSTALL_PACKAGES",
    }))
    ET.SubElement(app, "receiver", {A + "name": ".UpdateInstaller", A + "exported": "false"})

    return manifest


if __name__ == "__main__":
    release_manifest(sys.argv[1]).write(sys.argv[2], encoding="utf-8", xml_declaration=True)
