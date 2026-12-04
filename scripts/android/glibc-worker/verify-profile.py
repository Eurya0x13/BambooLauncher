#!/usr/bin/env python3
"""Verify the bundled Android JREs against the JNI adapter profiles."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import tarfile
import tomllib


ANDROID = Path(__file__).resolve().parents[3] / "android"
LOCK = ANDROID / "game/glibc-worker/jvm-profile.toml"


def verify_archive(archive, pin):
    with archive.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != pin["archive_sha256"]:
            raise ValueError(f"{archive} does not match its pinned SHA-256")

    lib_dir = pin.get("lib_dir", "lib")
    libraries = {
        f"{lib_dir}/libjava.so": pin["libjava_sha256"],
        f"{lib_dir}/server/libjvm.so": pin["libjvm_sha256"],
    }
    expected_release = {
        "JAVA_VERSION": pin["java_version"],
        "SOURCE": pin["java_source"],
        "OS_ARCH": pin["os_arch"],
    }
    if "java_runtime_version" in pin:
        expected_release["JAVA_RUNTIME_VERSION"] = pin["java_runtime_version"]
    seen = set()
    with tarfile.open(archive, "r|xz") as contents:
        for member in contents:
            name = member.name.removeprefix("./")
            if name != "release" and name not in libraries:
                continue
            if not member.isfile() or name in seen:
                raise ValueError(f"Invalid or repeated JRE entry {name}")
            seen.add(name)
            with contents.extractfile(member) as stream:
                if name == "release":
                    release = stream.read().decode("utf-8")
                    for key, value in expected_release.items():
                        if not re.search(rf'^{key}="{re.escape(value)}"$', release, re.MULTILINE):
                            raise ValueError(f"Bundled JRE release field {key} does not match its pin")
                elif hashlib.file_digest(stream, "sha256").hexdigest() != libraries[name]:
                    raise ValueError(f"Bundled JRE library {name} does not match its pin")
    if seen != {"release", *libraries}:
        raise ValueError("Bundled JRE lacks the required release or ELF files")


def verify(archive_dir, abi):
    profiles = [pin for pin in tomllib.loads(LOCK.read_text(encoding="ascii"))["profiles"]
                if pin["abi"] == abi]
    catalog = ANDROID / "third_party/android-openjdk/runtimes.sha256"
    archives = dict(line.split()[::-1] for line in catalog.read_text().splitlines() if line)
    versions = {pin["java_specification_version"] for pin in profiles}
    if versions != {"1.8", "17", "21", "25"} or len(profiles) != len(versions):
        raise ValueError(f"Expected one JVM profile for each supported Java version on {abi}")
    for pin in profiles:
        archive_name = pin["archive"]
        if archives.get(archive_name) != pin["archive_sha256"]:
            raise ValueError(f"{archive_name} differs between {LOCK.name} and {catalog.name}")
        try:
            verify_archive(archive_dir / archive_name, pin)
        except (ValueError, tarfile.TarError) as error:
            raise ValueError(f"{archive_name}: {error}") from error
    return profiles


def write_header(path, profiles):
    entries = []
    for pin in profiles:
        libjava = pin.get("lib_dir", "lib") + "/libjava.so"
        entries.append(
            "    {\n"
            f"        .java_specification_version = {json.dumps(pin['java_specification_version'])},\n"
            f"        .libjava = {json.dumps(libjava)},\n"
            "        .profile = {\n"
            "            .abi_version = GW_JVM_PROFILE_ABI_V2,\n"
            "            .struct_size = sizeof(struct gw_jvm_profile_v2),\n"
            f"            .family = {pin['family']},\n"
            f"            .name = {json.dumps(pin['profile'])},\n"
            f"            .libjava_sha256 = {json.dumps(pin['libjava_sha256'])},\n"
            f"            .libjvm_sha256 = {json.dumps(pin['libjvm_sha256'])},\n"
            "        },\n"
            "    },\n"
        )
    path.write_text(
        "/* Generated from the verified BambooLauncher JVM profiles. */\n"
        "static const struct runtime_profile runtime_profiles[] = {\n"
        + "".join(entries)
        + "};\n",
        encoding="ascii",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive_dir", type=Path, help="directory produced by prepare-runtimes.sh")
    parser.add_argument("--abi", choices=("arm64-v8a", "x86_64"), default="arm64-v8a")
    parser.add_argument("--header", type=Path, help="output header for the Bamboo glibc-worker host")
    args = parser.parse_args()
    try:
        profiles = verify(args.archive_dir, args.abi)
    except (OSError, ValueError, tarfile.TarError) as error:
        parser.exit(1, f"JVM profile verification failed: {error}\n")

    if args.header:
        write_header(args.header, profiles)
    for pin in profiles:
        print(f"Verified {pin['profile']} ({pin['java_version']}, family {pin['family']})")


if __name__ == "__main__":
    main()
