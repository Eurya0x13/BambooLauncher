"""Verify BambooJDK carrier artifacts before publishing the APK runtime catalog."""

import hashlib
import json
from pathlib import Path
import shutil
import sys
import tarfile
import tempfile


MAJORS = (8, 17, 21, 25)
REQUIRED = (
    "guest_loader", "guest_runtime", "guest_hotspot_loader", "guest_carrier_router",
    "guest_owner", "guest_process_init", "guest_detach", "guest_exit", "guest_stubs",
    "guest_inline_v5", "guest_slot_router", "guest_peer_router", "guest_array_cache",
)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def runtime_files(major, profile):
    if profile["abi"] != "arm64-v8a" or profile["major"] != major:
        raise ValueError(f"Wrong BambooJDK target for Java {major}")
    for capability in REQUIRED:
        if profile.get(capability) != 1:
            raise ValueError(f"BambooJDK {major} requires {capability}=1")
    lib = Path("lib/aarch64" if major == 8 else "lib")
    return {
        lib / "libjava.so": "libjava",
        lib / "server/libjvm.so": "libjvm",
        Path("lib/rt.jar" if major == 8 else "lib/modules"): "classes",
    }


def verify(archive, major, profile):
    files = runtime_files(major, profile)
    seen = set()
    with tarfile.open(archive, "r|xz") as source:
        for member in source:
            key = files.get(Path(member.name))
            if not key:
                continue
            if key in seen or not member.isfile():
                raise ValueError(f"Invalid JRE entry {member.name}")
            seen.add(key)
            with source.extractfile(member) as stream:
                if hashlib.file_digest(stream, "sha256").hexdigest() != profile[key]:
                    raise ValueError(f"JRE digest mismatch: {member.name}")
    if seen != set(files.values()):
        raise ValueError(f"Incomplete JRE: {archive.name}")


def runtime_directory(source, major):
    # Releases collect all versions together. Only an explicit local template
    # selects separate build directories, each with its own SHA256SUMS.
    return Path(str(source).replace("{major}", str(major)))


def prepare(source, destination):
    with tempfile.TemporaryDirectory(dir=destination) as work:
        staging = Path(work)
        rows = []
        for major in MAJORS:
            folder = runtime_directory(source, major)
            sums = dict(line.split()[::-1] for line in (folder / "SHA256SUMS").read_text().splitlines())
            name = f"jre{major}-android-arm64"
            manifest = folder / f"{name}.guest.json"
            archive = staging / f"{name}.tar.xz"
            shutil.copyfile(folder / archive.name, archive)
            metadata = manifest.read_bytes()
            if (hashlib.sha256(metadata).hexdigest() != sums[manifest.name]
                    or digest(archive) != sums[archive.name]):
                raise ValueError(f"BambooJDK checksum mismatch: {name}")
            verify(archive, major, json.loads(metadata))
            rows.append(f"{sums[archive.name]}  {archive.name}\n")
        # Leave the previous cache untouched if any member of the set failed.
        catalog = staging / "runtimes.sha256"
        catalog.write_text("".join(rows), encoding="ascii")
        for archive in staging.glob("*.tar.xz"):
            archive.replace(destination / archive.name)
        catalog.replace(destination / catalog.name)


if __name__ == "__main__":
    if sys.argv[1] == "--check-embedded":
        home, manifest = map(Path, sys.argv[2:])
        profile = json.loads(manifest.read_bytes())
        for path, key in runtime_files(17, profile).items():
            checksum = digest(home / path)
            if checksum != profile[key]:
                raise ValueError(f"JRE digest mismatch: {path}")
            print(checksum, path)
    else:
        prepare(*map(Path, sys.argv[1:]))
