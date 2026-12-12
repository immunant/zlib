"""Verify exported Linux ABI and replay a reference-linked C client."""

import argparse
import os
import io
from functools import cache
import random
import re
import struct
import subprocess
import tempfile
from stage import ROOT, RUST, host, tool

REF = ROOT / "build/reference/current"
OUT = ROOT / "build/rust" / host() / "release"
TEST = ROOT / "build/rust-tests"
IMPLEMENTED = {
    "gzopen",
    "gzopen64",
    "gzdopen",
    "gzbuffer",
    "gzrewind",
    "gzseek",
    "gzseek64",
    "gztell",
    "gztell64",
    "gzoffset",
    "gzoffset64",
    "gzeof",
    "gzerror",
    "gzclearerr",
    "gzclose",
    "gzclose_r",
    "gzclose_w",
    "gzread",
    "gzfread",
    "gzgetc",
    "gzgetc_",
    "gzgets",
    "gzungetc",
    "gzdirect",
    "gzwrite",
    "gzfwrite",
    "gzputc",
    "gzputs",
    "gzflush",
    "gzsetparams",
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
    "inflateSync",
    "inflateBackInit_",
    "inflateBack",
    "inflateBackEnd",
    "inflateCodesUsed",
    "inflateGetHeader",
    "inflateSetDictionary",
    "inflateGetDictionary",
    "inflateCopy",
    "uncompress",
    "uncompress2",
    "uncompress_z",
    "uncompress2_z",
    "inflate",
    "deflate",
    "deflateParams",
    "deflatePrime",
    "deflateInit_",
    "deflateCopy",
    "deflateSetDictionary",
    "deflateGetDictionary",
    "deflateInit2_",
    "deflateResetKeep",
    "deflateReset",
    "deflateEnd",
    "deflateSetHeader",
    "deflateTune",
    "deflatePending",
    "deflateUsed",
    "deflateBound_z",
    "deflateBound",
    "compress",
    "compress2",
    "compress_z",
    "compress2_z",
    "compressBound_z",
    "compressBound",
}


def symbols(directory):
    table = tool("nm", "-D", "--defined-only", directory / "libz.so.1")
    return {tuple(line.split()[1:]) for line in table.splitlines()}


def abi():
    reference = symbols(REF)
    candidate = symbols(OUT)
    # The pinned header declares these but gzwrite.c disables them.
    expected = reference | {("T", "gzprintf"), ("T", "gzvprintf@@ZLIB_1.2.7.1")}
    if candidate != expected:
        raise ValueError(
            f"missing {expected-candidate}, unexpected {candidate-expected}"
        )
    functions = {name.partition("@")[0] for kind, name in candidate if kind == "T"}
    if functions != IMPLEMENTED | {"gzprintf", "gzvprintf"}:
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
    print(
        f"Matched SONAME and symbol versions for {total} reference functions plus gzprintf and gzvprintf"
    )


def original_clients():
    """Repeat testshared with the actual binaries built by the reference Makefile."""
    results = []
    for directory in (REF, OUT):
        env = dict(os.environ, LD_LIBRARY_PATH=str(directory))
        for client in ("minigzipsh", "examplesh"):
            loaded = subprocess.check_output(
                [REF / client], env=dict(env, LD_TRACE_LOADED_OBJECTS="1"), text=True
            )
            if f"libz.so.1 => {directory / 'libz.so.1'} (" not in loaded:
                raise ValueError(f"Unexpected loader resolution for {client}: {loaded}")
        source = b"hello world\n"
        packed = subprocess.check_output([REF / "minigzipsh"], env=env, input=source)
        unpacked = subprocess.check_output(
            [REF / "minigzipsh", "-d"], env=env, input=packed
        )
        if unpacked != source:
            raise ValueError("Failed minigzip round trip")
        with tempfile.TemporaryDirectory() as folder:
            example = subprocess.check_output([REF / "examplesh"], env=env, cwd=folder)
        results.append((packed, example))
    if results[0] != results[1]:
        raise ValueError("Original shared client output differs")
    print("Original minigzipsh and examplesh matched without relinking")


def compile_client(name):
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
    return client


@cache
def inflate_cases(seed):
    env = dict(
        os.environ, LD_LIBRARY_PATH=str(REF), TEST_LIBRARY=str(REF / "libz.so.1")
    )
    streams = io.BytesIO(subprocess.check_output([compile_client("streams")], env=env))
    rng = random.Random(seed)
    cases = bytearray()
    count = 0

    def add(bits, data, chunk=65536, room=65536, flush=0, fail=0, validate=1):
        nonlocal count
        count += 1
        cases.extend(
            struct.pack("<7i", bits, len(data), chunk, room, flush, fail, validate)
        )
        cases.extend(data)

    while line := streams.readline():
        bits, length = map(int, line.split())
        data = streams.read(length)
        add(bits, data, room=16400)
        add(bits, data, room=0)
        if bits == 31:
            add(32, data)
        # Exercise a header ending at the end of the supplied input.
        if bits > 0:
            add(bits, data, chunk=2 if bits == 15 else 10)
        for chunk, room in [(1, 257), (3, 7), (6, 258), (137, 510), (65536, 65536)]:
            add(bits, data, chunk, room)
        if bits < 0:
            # In particular, a six-byte pull midway through a length code
            # must finish it before publishing any new fast-path cursors.
            for step in range(4, 12):
                add(bits, data, step, 258)
        for flush in (1, 2, 3, 4, 5, 6):
            add(bits, data, 131, 259, flush)
        for fail in (1, 2):
            add(bits, data, 65536, 310, fail=fail)
        if bits > 0:
            add(47, data)
            add(bits, data[:-1] + bytes([data[-1] ^ 255]), validate=0)
        for cut in (0, 1, 2, 4, 7, length // 2, length - 5, length - 1):
            add(bits, data[:cut])
        for index in [0, 1, 2, 3, length - 8, length - 4, length - 1] + [
            rng.randrange(length) for _ in range(32)
        ]:
            bad = bytearray(data)
            bad[index] ^= 1 << rng.randrange(8)
            add(bits, bad)

    # Replay public-API vectors from the exact reference checkout.
    source = (REF / "test/infcover.c").read_text()
    for match in re.finditer(
        r'(inf|try)\(((?:"[0-9a-fA-F ]+"\s*)+),\s*"[^"]+",\s*(-?\d+)(?:,\s*(-?\d+),\s*(\d+))?',
        source,
    ):
        kind, raw, step, bits, room = match.groups()
        data = bytes(int(byte, 16) for byte in raw.replace('"', "").split())
        if kind == "try":
            bits = 47 if int(step) < 0 else -15
        elif not bits:
            continue
        add(int(bits), data)
        add(int(bits), data, 1, 17)
        if kind == "inf":
            add(int(bits), data, int(step) or 65536, int(room) or 65536)
    for _ in range(4096):
        add(rng.choice([-15, -8, 15, 47]), rng.randbytes(rng.randrange(1, 80)))
    (TEST / "inflate.cases").write_bytes(cases)
    print(f"inflate: {count} fixtures")
    return cases


def replay(name, candidate=OUT, seed=1):
    client = compile_client(name)
    cases = inflate_cases(seed) if name in ("inflate", "back", "uncompress") else None
    logs = []
    for variant, directory in (("reference", REF), ("rust", candidate)):
        env = dict(
            os.environ,
            LD_LIBRARY_PATH=str(directory),
            TEST_LIBRARY=str(directory / "libz.so.1"),
            ZLIB_TEST_VARIANT=variant,
            ZLIB_TEST_SEED=str(seed),
        )
        logs.append(TEST / f"{name}.{variant}")
        with logs[-1].open("wb") as f:
            subprocess.run(
                [client], env=env, input=cases, stdout=f, check=True, timeout=60
            )
    subprocess.run(["cmp", *logs], check=True)
    if cases is not None or name in (
        "deflate_history",
        "deflate_stream",
        "deflate_params",
        "compress",
        "gzip_write",
        "gzip_read",
        "formatted",
    ):
        print(f"{name}: {logs[0].stat().st_size} identical bytes of trace and output")
    else:
        print(f"{name}: {len(logs[0].read_bytes().splitlines())} identical trace lines")


CLIENTS = (
    "gzip_write",
    "gzip_read",
    "formatted",
    "example",
    "checksums",
    "lifecycle",
    "inflate",
    "sync",
    "back",
    "uncompress",
    "encoder",
    "deflate_history",
    "deflate_stream",
    "deflate_params",
    "compress",
)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seeds", type=int, default=1)
    opts = parser.parse_args()
    if opts.seeds < 1:
        parser.error("--seeds must be positive")
    TEST.mkdir(parents=True, exist_ok=True)
    import architecture
    architecture.check()
    abi()
    original_clients()
    for client in CLIENTS:
        replay(client)
    for seed in range(2, opts.seeds + 1):
        print(f"Differential seed {seed}", flush=True)
        inflate_cases.cache_clear()
        for client in (
            "deflate_stream",
            "deflate_params",
            "compress",
            "inflate",
            "back",
            "uncompress",
        ):
            replay(client, seed=seed)
