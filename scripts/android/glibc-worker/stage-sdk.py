"""Install the borrowed ARM64 android-jni bundle as one unit."""

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys


def stage(sdk, native, resources):
    properties = dict(
        line.split("=", 1) for line in (sdk / "build.properties").read_text().splitlines())
    domain = json.loads((sdk / "domain-runtime.json").read_text())

    if (properties["abi"] != "arm64-v8a" or properties["projects"] != "android-jni"
            or domain["runtime"]["abi"] != "arm64-v8a"
            or domain["default_backend"] != "borrowed-carrier"):
        raise ValueError("Expected the ARM64 android-jni borrowed carrier SDK")

    symbols = subprocess.check_output(
        ["readelf", "--dyn-syms", "--wide", sdk / "libglibc_bridge.so"], text=True)
    exports = {line.split()[-1] for line in symbols.splitlines()
               if " GLOBAL " in line and " UND " not in line}
    required = {
        "gw_loader_query", "gw_host_runtime_start", "gw_host_runtime_shutdown",
        "gw_host_runtime_detach_v1", "gw_jni_get_guest_stubs_v5", "gw_jni_set_carrier_router_v1",
    }

    if missing := required - exports:
        raise ValueError(f"SDK missing BambooJDK carrier exports: {sorted(missing)}")

    catalog = sdk / "glibc-libs.tsv"
    aliases = {}

    for row in catalog.read_text(encoding="ascii").splitlines():
        soname, image, digest = row.split("\t")
        if (not soname or soname in aliases or not re.fullmatch(r"libguest_[a-z0-9_]+\.so", image)
                or domain["sha256"].get(image) != digest):
            raise ValueError(f"Invalid GNU SDK catalog row for {soname}")
        aliases[soname] = image

    if (aliases != domain["glibc_aliases"] or aliases.get("libstdc++.so.6") != "libguest_stdcpp.so"
            or aliases.get("ld-linux-aarch64.so.1") != "libguest_loader.so"):
        raise ValueError("Missing or mismatched GNU runtime aliases")

    # Guest images remain byte-identical through the final APK strip pass.
    for image in [*aliases.values(), "libguest_service.so", "libguest_dispatch.so"]:
        with (sdk / image).open("rb") as library:
            if hashlib.file_digest(library, "sha256").hexdigest() != domain["sha256"][image]:
                raise ValueError(f"Mismatched GNU image: {image}")
        shutil.copyfile(sdk / image, native / image)

    shutil.copyfile(sdk / "libglibc_bridge.so", native / "libglibc_bridge.so")
    shutil.copyfile(catalog, resources / catalog.name)

    # The launcher can check version requirements without mapping the SDK libraries.
    with (resources / "versions.tsv").open("w", encoding="ascii") as table:
        for name, image in sorted(aliases.items()):
            output = subprocess.check_output(
                ["readelf", "--version-info", "--wide", sdk / image],
                text=True, env={**os.environ, "LC_ALL": "C"})
            versions = re.findall(r"Rev:.*?Index:.*?Name: (\S+)", output)
            print(name, *versions, sep="\t", file=table)


if __name__ == "__main__":
    stage(*map(Path, sys.argv[1:]))
