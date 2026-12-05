"""Stage unmodified GNU JNI images reviewed by the pinned glibc-worker SDK."""

import argparse
from hashlib import sha256
from pathlib import Path
import struct
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZipFile


# See glibc-worker's jvm-jni/tests/borrowed and its codec artifact pins.
IMAGES = (
    (
        "lz4",
        "org/lz4/lz4-java/1.8.0/lz4-java-1.8.0.jar",
        "d74a3334fb35195009b338a951f918203d6bbca3d1d359033dc33edd1cadc9ef",
        "net/jpountz/util/linux/{arch}/liblz4-java.so",
        "25f2e16f54b0232d281fc882ba88c3fb6a4d4ae80c9df35d3c3e19457be8b7cc",
        "9008c9b9ae43485c1b6a2c87e3109b1b6ec99684f5f6b3b935026dc001fed77f",
    ),
    (
        "snappy",
        "org/xerial/snappy/snappy-java/1.1.10.12/snappy-java-1.1.10.12.jar",
        "1c03ce77b3f2e926c25a952612e372404d80bc88c6c8052bede964804fabd732",
        "org/xerial/snappy/native/Linux/{arch}/libsnappyjava.so",
        "d2540392eb2d856e425685a0314d0a6d641379ecd74d7d7f1475391d90fb1e54",
        "1b6b9db29b2603be5bb69bf76af473731499a92db3defab605ef98d4656583e4",
    ),
    # Zstd JNI 1.5.7-4 is bundled by Distant Horizons. Keep its original JNI ABI.
    (
        "zstd_1_5_7_4",
        "com/github/luben/zstd-jni/1.5.7-4/zstd-jni-1.5.7-4.jar",
        "e7f064bf1eab83fa785cf587f657f09649e3b0af6f27caa5382416953b5a35f8",
        "linux/{arch}/libzstd-jni-1.5.7-4.so",
        "845f211af0b13de2ce48693bd79a64d53d1fb0ec8424575f5083e04473ea96c0",
        "e7034df6d025cb028a33cd6b804fe913c3c63b9c606739639e150e4eb319cc7e",
    ),
    (
        "zstd",
        "com/github/luben/zstd-jni/1.5.7-6/zstd-jni-1.5.7-6.jar",
        "8d6feb1da335f3ab13c584c613e23c7b3c61b392e37956872057baf8f0ca1d6f",
        "linux/{arch}/libzstd-jni-1.5.7-6.so",
        "84b324c21523ca1dbb2e7d145d22d81848e1e015793ad2c6150ca9e7547f0486",
        "9d73d69f127a14b8bf6967838552ba5ebd0dce71f1ba3d9ceea30a64224979a0",
    ),
)


def read_archive(cache, path, digest):
    jar = cache / Path(path).name
    if jar.is_file() and sha256(jar.read_bytes()).hexdigest() == digest:
        return jar
    with TemporaryDirectory(dir=cache) as directory:
        download = Path(directory) / jar.name
        subprocess.run(
            ["curl", "-fsSL", "--retry", "2", "--connect-timeout", "15", "--max-time", "90",
             f"https://repo.maven.apache.org/maven2/{path}", "-o", download],
            check=True,
        )
        if sha256(download.read_bytes()).hexdigest() != digest:
            raise ValueError(f"Unexpected archive digest: {jar.name}")
        download.replace(jar)
    return jar


def stage(abi, cache, native, catalog):
    arm64 = abi == "arm64-v8a"
    machine = 183 if arm64 else 62
    rows = []
    for name, archive, jar_hash, resource, arm_hash, x64_hash in IMAGES:
        arch = "aarch64" if arm64 else ("x86_64" if name == "snappy" else "amd64")
        digest = arm_hash if arm64 else x64_hash
        with ZipFile(read_archive(cache, archive, jar_hash)) as jar:
            image = jar.read(resource.format(arch=arch))
        if (
            image[:7] != b"\x7fELF\x02\x01\x01"
            or struct.unpack_from("<HH", image, 16) != (3, machine)
            or sha256(image).hexdigest() != digest
        ):
            raise ValueError(f"Unexpected {abi} GNU JNI image: {name}")
        filename = f"libbamboo_guest_{name}.so"
        (native / filename).write_bytes(image)
        rows.append(f"{digest}\t{len(image)}\t{filename}\n")
    catalog.write_text("".join(rows), encoding="ascii")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("abi", choices=("arm64-v8a", "x86_64"))
    parser.add_argument("cache", type=Path)
    parser.add_argument("native", type=Path)
    parser.add_argument("catalog", type=Path)
    args = parser.parse_args()
    stage(args.abi, args.cache, args.native, args.catalog)
