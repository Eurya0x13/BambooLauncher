"""Refresh the reviewed ARM64 library lock. Not invoked during builds or game startup."""
import argparse
import hashlib
import io
import lzma
import os
from pathlib import Path
import re
import subprocess
import tarfile
import tempfile
import urllib.request

RELEASE_KEY = "41587F7DB8C774BCCF131416762F67A0B2C39DE4"
ARCHIVE_KEY = "04B54C3CDCA79751B16BC6B5225629DF75B188BD"
BASE = "https://deb.debian.org/debian/"
PACKAGES = {
    "libxxhash0", "zlib1g", "libzstd1", "liblz4-1", "libbz2-1.0", "liblzma5", "libffi8",
    "libpng16-16t64", "libjpeg62-turbo", "libogg0", "libvorbis0a",
    "libvorbisenc2", "libvorbisfile3", "libopus0", "libspeex1", "libmp3lame0",
}


def fetch(cache, path, digest=None):
    file = cache / Path(path).name
    if not file.exists() or (digest and hashlib.sha256(file.read_bytes()).hexdigest() != digest):
        with urllib.request.urlopen(BASE + path, timeout=30) as response:
            data = response.read()
        if digest and hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(path)
        file.write_bytes(data)

    return file


def index(cache, keys):
    release = fetch(cache, "dists/trixie/InRelease")
    with tempfile.TemporaryFile(dir=cache) as status:
        result = subprocess.check_output(
            ["gpgv", "--keyring", keys.resolve(), "--status-fd", str(status.fileno()),
             "--output", "-", release], text=True, pass_fds=(status.fileno(),))
        status.seek(0)
        signatures = {line.decode().split()[-1] for line in status
                      if line.startswith(b"[GNUPG:] VALIDSIG ")}

    if not {RELEASE_KEY, ARCHIVE_KEY}.issubset(signatures) or "\nCodename: trixie\n" not in result:
        raise ValueError("Missing Debian trixie release and archive signatures")

    path = "main/binary-arm64/Packages.xz"
    digest = re.search(r"^ ([a-f0-9]{64}) +[0-9]+ " + re.escape(path) + "$", result, re.M)[1]
    packages = fetch(cache, "dists/trixie/" + path, digest)

    with lzma.open(packages, "rt") as stream:
        fields = {}
        for line in stream:
            if line == "\n":
                if fields.get("Package") in PACKAGES and fields.get("Architecture") == "arm64":
                    yield fields
                fields = {}
            elif not line.startswith(" "):
                key, _, value = line.rstrip().partition(": ")
                fields[key] = value


def libraries(cache, pkg):
    archive = fetch(cache, pkg["Filename"], pkg["SHA256"])
    payload = subprocess.check_output(["ar", "p", archive, "data.tar.xz"])

    with tarfile.open(fileobj=io.BytesIO(payload), mode="r:xz") as files:
        for entry in files:
            if not entry.isfile() or not re.fullmatch(
                r"\./usr/lib/aarch64-linux-gnu/lib[\w.+-]+\.so[.\d]*", entry.name):
                continue

            data = files.extractfile(entry).read()
            image = cache / Path(entry.name).name
            image.write_bytes(data)
            info = subprocess.check_output(["readelf", "-hdW", image], text=True,
                                           env={**os.environ, "LC_ALL": "C"})

            if "AArch64" not in info:
                raise ValueError(entry.name)

            soname = re.search(r"\(SONAME\).*?\[(.+?)\]", info)[1]
            yield "\t".join([soname, hashlib.sha256(data).hexdigest(), entry.name,
                             pkg["Package"], pkg["Version"], pkg["Filename"], pkg["SHA256"],
                             pkg["Size"]])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("keyring", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[3]
    cache = root / "target/debian-arm64"

    cache.mkdir(parents=True, exist_ok=True)
    rows = {}
    found = set()

    for pkg in index(cache, args.keyring):
        for row in libraries(cache, pkg):
            key = row.split("\t")[0]
            if key in rows:
                raise ValueError(key)
            rows[key] = row
            found.add(pkg["Package"])

    if PACKAGES != found:
        raise ValueError(PACKAGES - found)

    lock = root / "crates/launch/src/minecraft/launch/guest/debian.tsv"
    lock.write_text("\n".join(sorted(rows.values())) + "\n")


if __name__ == "__main__":
    main()
