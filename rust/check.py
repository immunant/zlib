"""Verify exported Linux ABI and replay a reference-linked C client."""

import os
import subprocess
from stage import ROOT, RUST, host, tool

REF = ROOT / "build/reference/current"
OUT = ROOT / "build/rust" / host() / "release"
TEST = ROOT / "build/rust-tests"
IMPLEMENTED = {
    "zlibVersion",
    "zlibCompileFlags",
    "zError",
    "adler32",
    "adler32_z",
    "adler32_combine",
    "adler32_combine64",
    "get_crc_table",
    "crc32",
    "crc32_z",
    "crc32_combine",
    "crc32_combine64",
    "crc32_combine_gen",
    "crc32_combine_gen64",
    "crc32_combine_op",
    "inflateInit_",
    "inflateInit2_",
    "inflateReset",
    "inflateResetKeep",
    "inflateReset2",
    "inflateEnd",
    "inflateValidate",
    "inflateUndermine",
    "inflatePrime",
    "inflateMark",
    "inflateSyncPoint",
    "inflateCodesUsed",
    "inflateGetHeader",
    "inflateSetDictionary",
    "inflateGetDictionary",
    "inflateCopy",
}


def symbols(directory):
    table = tool("nm", "-D", "--defined-only", directory / "libz.so.1")
    return {tuple(line.split()[1:]) for line in table.splitlines()}


def abi():
    reference = symbols(REF)
    candidate = symbols(OUT)
    expected = {
        (kind, name)
        for kind, name in reference
        if kind == "A" or name.partition("@")[0] in IMPLEMENTED
    }
    if candidate != expected:
        raise ValueError(
            f"missing {expected-candidate}, unexpected {candidate-expected}"
        )
    functions = {name.partition("@")[0] for kind, name in candidate if kind == "T"}
    if functions != IMPLEMENTED:
        raise ValueError(f"missing API functions {IMPLEMENTED-functions}")
    for directory in (REF, OUT):
        dynamic = tool("readelf", "-dW", directory / "libz.so.1")
        if "(SONAME)" not in dynamic or "Library soname: [libz.so.1]" not in dynamic:
            raise ValueError(f"missing libz.so.1 SONAME in {directory}")
        if any(
            "(NEEDED)" in line and "[libz." in line for line in dynamic.splitlines()
        ):
            raise ValueError(f"unexpected zlib dependency in {directory}")
        if not (directory / "libz.so").samefile(directory / "libz.so.1"):
            raise ValueError(f"incorrect linker name in {directory}")
    total = sum(kind == "T" for kind, _ in reference)
    print(f"Matched SONAME and symbol versions for {len(functions)}/{total} functions")


def replay(name, candidate=OUT):
    client = TEST / name
    subprocess.run(
        [
            "gcc",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-O2",
            "-fPIC",
            "-pie",
            "-I",
            REF,
            "-I",
            ROOT / "zlib-cross-matrix",
            RUST / "tests" / f"{name}.c",
            REF / "libz.so.1",
            "-ldl",
            "-o",
            client,
        ],
        check=True,
    )
    logs = []
    for variant, directory in (("reference", REF), ("rust", candidate)):
        env = dict(
            os.environ,
            LD_LIBRARY_PATH=str(directory),
            TEST_LIBRARY=str(directory / "libz.so.1"),
        )
        logs.append(TEST / f"{name}.{variant}")
        with logs[-1].open("wb") as f:
            subprocess.run([client], env=env, stdout=f, check=True, timeout=60)
    subprocess.run(["cmp", *logs], check=True)
    print(f"{name}: {len(logs[0].read_bytes().splitlines())} identical trace lines")


CLIENTS = ("checksums", "lifecycle")


if __name__ == "__main__":
    TEST.mkdir(parents=True, exist_ok=True)
    abi()
    for client in CLIENTS:
        replay(client)
