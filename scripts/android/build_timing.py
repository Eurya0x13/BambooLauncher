"""Optional wall-clock spans. Parallel spans overlap, so do not add them up."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import time


def finish(name, start):
    if os.getenv("BAMBOO_BUILD_TIMING") == "1":
        with (Path(os.environ["BAMBOO_TIMING_DIR"]) / "stages.tsv").open("a") as out:
            print(name, start, time.time(), sep="\t", file=out)


def link_running(cargo):
    # Follow only the final cdylib's rustc children. Do not change RUSTFLAGS
    # or the configured linker, which would invalidate Cargo fingerprints.
    pending = [cargo]
    while pending:
        pid = pending.pop()
        try:
            proc = Path("/proc") / str(pid)
            name = (proc / "comm").read_text().strip()

            if name == "rustc" and b"\0bamboo_launcher\0" not in (proc / "cmdline").read_bytes():
                continue

            if name in ("ld.lld", "lld", "rust-lld"):
                args = (proc / "cmdline").read_bytes().split(b"\0")
                if any(b"libbamboo_launcher" in arg and arg.endswith(b".so") for arg in args):
                    return True

            for task in (proc / "task").iterdir():
                pending.extend((task / "children").read_text().split())
        except OSError:
            continue

    return False


def cargo_timing(command):
    process = subprocess.Popen(command)
    start = None

    while process.poll() is None:
        if link_running(process.pid):
            if start is None:
                start = time.time()
        elif start is not None:
            finish("cargo.link", start)
            start = None

        time.sleep(0.1 if start is None else 0.05)

    if start is not None:
        finish("cargo.link", start)

    report = Path(os.environ["CARGO_TARGET_DIR"]) / "cargo-timings/cargo-timing.html"
    if not process.returncode and report.is_file():
        shutil.copyfile(report, Path(os.environ["BAMBOO_TIMING_DIR"]) / "cargo.html")

    return process.returncode


if __name__ == "__main__":
    sys.exit(cargo_timing(sys.argv[1:]))
