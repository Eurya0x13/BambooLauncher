"""Stage unmodified GNU JNI images reviewed for the borrowed carrier ABI."""

import argparse
from hashlib import sha256
from pathlib import Path
import struct
import subprocess
from zipfile import ZipFile


# Keep codec versions and image digests aligned with the upstream borrowed JNI tests.
IMAGES = (
    (
        "lz4",
        "org/lz4/lz4-java/1.8.0/lz4-java-1.8.0.jar",
        "d74a3334fb35195009b338a951f918203d6bbca3d1d359033dc33edd1cadc9ef",
        "net/jpountz/util/linux/aarch64/liblz4-java.so",
        "25f2e16f54b0232d281fc882ba88c3fb6a4d4ae80c9df35d3c3e19457be8b7cc",
    ),
    (
        "snappy",
        "org/xerial/snappy/snappy-java/1.1.10.12/snappy-java-1.1.10.12.jar",
        "1c03ce77b3f2e926c25a952612e372404d80bc88c6c8052bede964804fabd732",
        "org/xerial/snappy/native/Linux/aarch64/libsnappyjava.so",
        "d2540392eb2d856e425685a0314d0a6d641379ecd74d7d7f1475391d90fb1e54",
    ),
    # Zstd JNI 1.5.7-4 is bundled by Distant Horizons. Keep its original JNI ABI.
    (
        "zstd_1_5_7_4",
        "com/github/luben/zstd-jni/1.5.7-4/zstd-jni-1.5.7-4.jar",
        "e7f064bf1eab83fa785cf587f657f09649e3b0af6f27caa5382416953b5a35f8",
        "linux/aarch64/libzstd-jni-1.5.7-4.so",
        "845f211af0b13de2ce48693bd79a64d53d1fb0ec8424575f5083e04473ea96c0",
    ),
    (
        "zstd",
        "com/github/luben/zstd-jni/1.5.7-6/zstd-jni-1.5.7-6.jar",
        "8d6feb1da335f3ab13c584c613e23c7b3c61b392e37956872057baf8f0ca1d6f",
        "linux/aarch64/libzstd-jni-1.5.7-6.so",
        "84b324c21523ca1dbb2e7d145d22d81848e1e015793ad2c6150ca9e7547f0486",
    ),
)


def read_archive(cache, path, digest):
    jar = cache / Path(path).name
    fetch = Path(__file__).resolve().parents[1] / "fetch-maven.sh"
    subprocess.run(["bash", fetch, path, jar, digest], check=True)
    return jar


def stage(cache, native, catalog):
    rows = []
    for name, archive, jar_hash, resource, digest in IMAGES:
        with ZipFile(read_archive(cache, archive, jar_hash)) as jar:
            image = jar.read(resource)
        if (
            image[:7] != b"\x7fELF\x02\x01\x01"
            or struct.unpack_from("<HH", image, 16) != (3, 183)
            or sha256(image).hexdigest() != digest
        ):
            raise ValueError(f"Unexpected ARM64 GNU JNI image: {name}")
        filename = f"libbamboo_guest_{name}.so"
        (native / filename).write_bytes(image)
        rows.append(f"{digest}\t{len(image)}\t{filename}\n")
    catalog.write_text("".join(rows), encoding="ascii")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    parser.add_argument("native", type=Path)
    parser.add_argument("catalog", type=Path)
    args = parser.parse_args()
    stage(args.cache, args.native, args.catalog)
