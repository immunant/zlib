"""Measure production Rust coverage from unit tests and C differential clients."""

import json
import os
from pathlib import Path
import subprocess
import tempfile

import check
from audit import audit
from stage import ROOT, RUST, host, tool

TOOLCHAIN = "+nightly-2025-11-19"  # branch counters and LLVM 21
COV = ROOT / "build/coverage"
FLAGS = "-C instrument-coverage -Zcoverage-options=branch"


def run(*args, **kwargs):
    subprocess.run(args, check=True, cwd=RUST, **kwargs)


def collect():
    COV.mkdir(parents=True, exist_ok=True)
    folder = Path(tempfile.mkdtemp(dir=COV))
    raw = str(folder / "%m-%p.profraw")
    target = host()
    env = dict(os.environ, RUSTFLAGS=FLAGS, LLVM_PROFILE_FILE=raw)
    args = ["--locked", "--target-dir", COV / "target", "--target", target]
    run("cargo", TOOLCHAIN, "build", "--release", *args, env=env)
    # The static archive needs the matching compiler's profile runtime.
    libdir = Path(tool("rustc", TOOLCHAIN, "--print", "target-libdir"))
    (profiler,) = libdir.glob("libprofiler_builtins-*.rlib")
    library = folder / "libz.so.1"
    run(
        "gcc",
        "-shared",
        "-Wl,-soname,libz.so.1,-z,defs,--gc-sections",
        "-Wl,-u,zlibVersion,-u,__llvm_profile_runtime",
        f"-Wl,--version-script={check.OUT / 'exports.map'}",
        "-fPIC",
        RUST / "ffi/printf.c",
        COV / "target" / target / "release/libz.a",
        profiler,
        "-o",
        library,
    )
    os.environ["LLVM_PROFILE_FILE"] = raw
    check.TEST.mkdir(parents=True, exist_ok=True)
    for client in check.CLIENTS:
        check.replay(client, folder)
    # Test-only modules are kept in separate files, outside production counts.
    tests = subprocess.check_output(
        [
            "cargo",
            TOOLCHAIN,
            "test",
            "--workspace",
            "--lib",
            "--message-format=json",
            *args,
        ],
        env=env,
        cwd=RUST,
        text=True,
    )
    objects = []
    for line in tests.splitlines():
        if line.startswith("{") and (exe := json.loads(line).get("executable")):
            objects.extend(["-object", exe])
    profile = folder / "coverage.profdata"
    run(
        "llvm-profdata-21", "merge", "-sparse", *folder.glob("*.profraw"), "-o", profile
    )
    args = [
        library,
        *objects,
        f"-instr-profile={profile}",
        r"-ignore-filename-regex=/tests\.rs$|/registry/src/",
    ]
    run("llvm-cov-21", "report", *args)
    with (folder / "lines.txt").open("w") as output:
        run("llvm-cov-21", "show", *args, "-show-branches=count", stdout=output)
    with (folder / "coverage.json").open("w") as output:
        run("llvm-cov-21", "export", *args, stdout=output)
    print(folder)
    audit(folder)


if __name__ == "__main__":
    collect()
