"""Differential checks and microbenchmark for the internal Huffman builder."""

import json
import os
import random
import struct
import subprocess
import tempfile

import run


def samples():
    rng = random.Random(1)

    def sample(kind, bits, lens):
        return struct.pack(
            "<III288H", kind, len(lens), bits, *lens, *([0] * (288 - len(lens)))
        )

    yield sample(3, 0, [])
    yield sample(1, 9, [8] * 144 + [9] * 112 + [7] * 24 + [8] * 8)
    yield sample(2, 5, [5] * 32)
    for kind, bits, symbols, depth in [(0, 7, 19, 7), (1, 9, 286, 15), (2, 6, 30, 15)]:
        for lens in [[], [1], [2], [1, 1, 1], [0, 0], [1, 2, 2]]:
            yield sample(kind, bits, lens)
        for i in range(1024):
            # Split random leaves to produce complete trees, then permute symbols.
            leaves = [0]
            for _ in range(rng.randrange(1, symbols)):
                index = rng.randrange(len(leaves))
                while leaves[index] == depth:
                    index = rng.randrange(len(leaves))
                leaves[index] += 1
                leaves.append(leaves[index])
            leaves.extend([0] * (symbols - len(leaves)))
            rng.shuffle(leaves)
            yield sample(kind, bits, leaves)
            if i % 4 == 0:
                leaves[rng.randrange(symbols)] = rng.randint(1, depth)
                yield sample(kind, bits, leaves)


def main():
    folder = run.Path(tempfile.mkdtemp(dir=run.BUILD, prefix="tables-"))
    print(folder, flush=True)
    source = run.ROOT / "rust/tests"
    flags = ["-Copt-level=3", "-Cpanic=abort", "-Clto"]
    core = run.ROOT / "rust/target/x86_64-unknown-linux-gnu/release/libzlib_core.rlib"
    archive = folder / "tables.a"
    subprocess.run(
        [
            "rustc",
            "--edition=2024",
            "--crate-type=staticlib",
            *flags,
            "--extern",
            f"zlib_core={core}",
            source / "tables.rs",
            "-o",
            archive,
        ],
        check=True,
    )
    executables = [folder / "reference", folder / "candidate"]
    data = folder / "samples"
    data.write_bytes(b"".join(samples()))
    for exe, link in zip(
        executables, [[run.REF / "inftrees.o"], ["-DRUST_TABLE", archive]]
    ):
        subprocess.run(
            [
                "gcc",
                *run.WORKER_FLAGS,
                "-I",
                run.REF,
                source / "tables.c",
                *link,
                "-o",
                exe,
            ],
            check=True,
        )
        subprocess.run(
            [exe, "tables", "0", data, exe.with_suffix(".bin"), "prepare"],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            check=True,
        )
    expected = folder / "reference.bin"
    subprocess.run(["cmp", expected, folder / "candidate.bin"], check=True)
    settings = json.loads(run.SETTINGS.read_text())
    os.sched_setaffinity(0, {settings["cpu"]})
    result = run.measure(
        "/usr/bin/env", executables, ["tables", "0", data, expected], 12, settings
    )
    info = dict(
        flags=flags,
        rustc=subprocess.check_output(["rustc", "-Vv"], text=True),
        core=run.digest(core),
        reference_object=run.digest(run.REF / "inftrees.o"),
    )
    meta = run.metadata(
        executables, {data: run.digest(data)}, settings, ["tables"], info
    )
    run.dump(folder / "metadata.json", meta)
    (folder / "result.json").write_text(json.dumps(result, indent=2))
    print(result["runtime"], result["memory"])
    if result["runtime"] >= 1.02 or result["memory"] >= 1.10:
        raise SystemExit("Table benchmark exceeds limit")


if __name__ == "__main__":
    main()
