#!/usr/bin/env python3
import shutil
import subprocess
import sys
import time
from pathlib import Path

root = Path(sys.argv[1])
results = Path(sys.argv[2])
manifest = root / "benchmark" / "Cargo.toml"

for binary in ("axum-direct", "axum-correlation", "actix-direct", "actix-correlation", "nakara-core-http", "nakara-actix-http"):
    target = results / f"clean-target-{binary}"
    shutil.rmtree(target, ignore_errors=True)
    started = time.monotonic()
    completed = subprocess.run(
        ["cargo", "build", "--release", "--manifest-path", str(manifest),
         "-p", "nakara-http-overhead-benchmark", "--bin", binary],
        cwd=root,
        env={**__import__("os").environ, "CARGO_TARGET_DIR": str(target)},
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    (results / f"{binary}-clean-build.log").write_text(completed.stdout)
    completed.check_returncode()
    (results / f"{binary}-clean-build-seconds.txt").write_text(
        f"{time.monotonic() - started:.3f}\n"
    )
    shutil.rmtree(target)
