"""Paired, process-isolated Linux x86-64 zlib benchmarks."""

import argparse
import hashlib
from importlib.metadata import version
import json
import math
import os
from pathlib import Path
import platform
import statistics
import subprocess
import tempfile
from contextlib import ExitStack

ROOT = Path(__file__).resolve().parents[1]
BENCH = ROOT / "bench"
BUILD = ROOT / "build"
REF = BUILD / "reference/current"
CORPUS = ROOT / "zlib-cross-matrix/canterbury-corpus/canterbury"
SETTINGS = BENCH / "settings.json"
OPS = ("deflate", "inflate", "gzwrite", "gzread", "adler32", "crc32")
DEFAULTS = dict(cpu=10, warmup=3, pairs=32, target_ns=10_000_000, batches={})
WORKER_FLAGS = ["-O3", "-Wall", "-Wextra", "-Werror"]


def digest(path, algorithm="sha256"):
    with path.open("rb") as f:
        return hashlib.file_digest(f, algorithm).hexdigest()


def dump(path, data):
    path.write_text(json.dumps(data, indent=2, sort_keys=True) + "\n")


def inputs():
    manifest = Path("zlib-cross-matrix/canterbury-corpus/canterbury/SHA1SUM")
    submodule = manifest.parents[1]
    revision = (REF / "REVISION").read_text().strip()
    pinned = subprocess.check_output(
        ["git", "ls-tree", revision, submodule], cwd=ROOT, text=True
    ).split()[2]
    listing = subprocess.check_output(
        ["git", "show", f"{pinned}:canterbury/SHA1SUM"], cwd=ROOT / submodule
    )
    if listing != (ROOT / manifest).read_bytes():
        raise ValueError("Canterbury manifest differs from pinned submodule")
    files = {}
    for line in listing.decode().splitlines():
        expected, name = line.split()
        path = CORPUS / name
        if digest(path, "sha1") != expected:
            raise ValueError(f"Bad corpus input {name}")
        files[path] = digest(path)
    if len(files) != 11:
        raise ValueError("Expected 11 distinct corpus inputs")
    return files


def reference():
    revision = (BENCH / "reference.rev").read_text().strip()
    if (
        not (REF / "REVISION").exists()
        or (REF / "REVISION").read_text().strip() != revision
    ):
        subprocess.run(["sh", BENCH / "reference.sh"], check=True)
    lib = (REF / "libz.so.1").resolve(strict=True)
    if digest(lib) != (REF / "library.sha256").read_text().split()[0]:
        raise ValueError(
            "Reference library changed. Rebuild with sh bench/reference.sh"
        )
    return lib


def cases(worker, ref, files, ops, scratch):
    if "deflate-init" in ops:
        for memory in range(1, 10):
            args = [
                "deflate-init",
                str(memory),
                "-",
                scratch / f"deflate-init.{memory}",
            ]
            subprocess.run([worker, ref, *args, "prepare"], check=True)
            yield f"deflate-init/{memory}", args
    if "inflate-init" in ops:
        for bits in (*range(8, 16), -15, 31, 47):
            args = ["inflate-init", str(bits), "-", scratch / f"inflate-init.{bits}"]
            subprocess.run([worker, ref, *args, "prepare"], check=True)
            yield f"inflate-init/{bits}", args
    for path in files:
        for encode, decode, levels in [
            ("deflate", "inflate", (0, 1, 6, 9)),
            ("compress", None, (0, 1, 6, 9)),
            ("deflate-raw", "inflate-back", (0, 1, 6, 9)),
            ("gzwrite", "gzread", (6,)),
            ("adler32", None, (0,)),
            ("crc32", None, (0,)),
            ("inflate-dict", None, (0,)),
            ("deflate-dict", None, (0,)),
            ("deflate-params", None, (6,)),
            ("inflate-sync", None, (0,)),
        ]:
            one_shot = encode == "deflate" and "uncompress" in ops
            if encode not in ops and decode not in ops and not one_shot:
                continue
            for level in levels:
                encoded = scratch / f"{path.name}.{encode}.{level}"
                args = [encode, str(level), path, encoded]
                subprocess.run([worker, ref, *args, "prepare"], check=True)
                if encode in ops:
                    yield f"{path.name}/{encode}/{level}", args
                if one_shot:
                    yield f"{path.name}/uncompress/{level}", [
                        "uncompress",
                        str(level),
                        encoded,
                        path,
                    ]
                if decode in ops:
                    yield f"{path.name}/{decode}/{level}", [
                        decode,
                        str(level),
                        encoded,
                        path,
                    ]


def start(command):
    return subprocess.Popen(
        command, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE
    )


def request(worker, count):
    worker.stdin.write(f"{count}\n")
    worker.stdin.flush()
    result = worker.stdout.readline()
    if not result:
        raise RuntimeError(f"worker failed ({worker.wait()}): {worker.args}")
    return result


def calibrate(command, target):
    with start(command) as worker:
        count = 1
        while (elapsed := int(request(worker, count))) < target // 2:
            count *= min(64, math.ceil(target / max(elapsed, 1)))
        ns = statistics.median(int(request(worker, count)) for _ in range(3))
        request(worker, 0)
    if worker.returncode:
        raise RuntimeError("Calibration failed")
    return max(1, round(target * count / ns))


def measure(worker, libs, args, count, settings):
    times = [[], []]
    with ExitStack() as stack:
        procs = [stack.enter_context(start([worker, lib, *args])) for lib in libs]
        for pair in range(-settings["warmup"], settings["pairs"]):
            for index in ((1, 0) if pair % 2 else (0, 1)):
                ns = int(request(procs[index], count))
                if pair >= 0:
                    times[index].append(ns)
        memory = [list(map(int, request(proc, 0).split())) for proc in procs]
    if any(p.returncode for p in procs):
        raise RuntimeError("Worker failed during shutdown")
    rss, allocated = zip(*memory)
    medians = list(map(statistics.median, times))
    return dict(
        batch=count,
        elapsed_ns=times,
        medians_ns=medians,
        rss_kib=rss,
        allocator_peak_bytes=(
            allocated
            if args[0]
            in (
                "deflate",
                "inflate",
                "deflate-init",
                "deflate-dict",
                "deflate-params",
                "inflate-init",
                "inflate-dict",
                "inflate-sync",
                "inflate-back",
            )
            else None
        ),
        runtime=medians[1] / medians[0],
        memory=rss[1] / rss[0],
        input=digest(args[2]) if args[2] != "-" else None,
        expected=digest(args[3]),
    )


def summarize(results):
    # Resample pairs within each fixed workload, preserving the two builds' pairing.
    import numpy as np

    rng = np.random.default_rng(1)
    logs = np.zeros(10000)
    for case in results.values():
        t = np.asarray(case["elapsed_ns"])
        # Sample AB/BA blocks so a warm cache cannot favor either side.
        if t.shape[1] % 2:
            raise ValueError("Expected a balanced number of AB/BA pairs")
        blocks = rng.integers(t.shape[1] // 2, size=(len(logs), t.shape[1] // 2))
        idx = np.concatenate((2 * blocks, 2 * blocks + 1), axis=1)
        a, b = np.median(t[:, idx], axis=2)
        logs += np.log(b / a)
    interval = np.exp(np.quantile(logs / len(results), [0.025, 0.975]))
    return dict(
        runtime=statistics.geometric_mean(r["runtime"] for r in results.values()),
        ci95=interval.tolist(),
        peak_memory_max=max(r["memory"] for r in results.values()),
        cases=len(results),
    )


def metadata(libs, files, settings, ops, info):
    def command(*cmd):
        return subprocess.check_output(cmd, cwd=ROOT, text=True).strip()

    cpu = Path(f"/sys/devices/system/cpu/cpu{settings['cpu']}")
    return dict(
        revision=(REF / "REVISION").read_text().strip(),
        checkout=command("git", "rev-parse", "HEAD"),
        libraries=[dict(path=str(lib), sha256=digest(lib)) for lib in libs],
        corpus={path.name: sha for path, sha in files.items()},
        operations=ops,
        settings=settings,
        worker_flags=WORKER_FLAGS,
        compiler=command("gcc", "--version"),
        python=platform.python_version(),
        numpy=version("numpy"),
        reference_compiler=(REF / "compiler.txt").read_text(),
        reference_flags=[
            s
            for s in (REF / "Makefile").read_text().splitlines()
            if s.startswith(("CFLAGS=", "SFLAGS=", "LDSHARED="))
        ],
        candidate_build=info,
        machine=platform.uname()._asdict(),
        cpu=command("lscpu"),
        governor=(
            (cpu / "cpufreq/scaling_governor").read_text().strip()
            if (cpu / "cpufreq/scaling_governor").exists()
            else None
        ),
        sources={s: digest(BENCH / s) for s in ("run.py", "worker.c", "reference.sh")},
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path)
    parser.add_argument(
        "--ops",
        nargs="+",
        choices=(
            *OPS,
            "compress",
            "uncompress",
            "deflate-init",
            "deflate-dict",
            "deflate-params",
            "inflate-init",
            "inflate-dict",
            "inflate-sync",
            "inflate-back",
        ),
        default=list(OPS),
    )
    parser.add_argument(
        "--calibrate", action="store_true", help="derive new C-only batch settings"
    )
    opts = parser.parse_args()
    if opts.calibrate and (opts.candidate or opts.ops != list(OPS)):
        parser.error("Calibration needs all C-only workloads")
    settings = DEFAULTS if opts.calibrate else json.loads(SETTINGS.read_text())
    ref = reference()
    files = inputs()
    candidate = opts.candidate.resolve(strict=True) if opts.candidate else ref
    info = None
    if opts.candidate:
        if candidate.samefile(ref) or digest(candidate) == digest(ref):
            parser.error("use C-only mode for a copy of the reference")
        if candidate.is_relative_to("/usr/lib") or candidate.is_relative_to("/lib"):
            parser.error("use the staged Rust library, not the system library")
        manifest = candidate.parent / "build-info.json"
        if manifest.exists():
            info = json.loads(manifest.read_text())
            if info["sha256"] != digest(candidate):
                parser.error("candidate does not match its build manifest")
    libs = [ref, candidate]
    folder = Path(tempfile.mkdtemp(prefix="bench-", dir=BUILD))
    print(folder, flush=True)
    worker = folder / "worker"
    subprocess.run(
        ["gcc", *WORKER_FLAGS, "-I", REF, BENCH / "worker.c", "-ldl", "-o", worker],
        check=True,
    )
    os.sched_setaffinity(0, {settings["cpu"]})
    meta = metadata(libs, files, settings, opts.ops, info)
    dump(folder / "metadata.json", meta)
    results = {}
    with tempfile.TemporaryDirectory(dir=folder) as scratch, (
        folder / "raw.jsonl"
    ).open("w") as raw:
        for name, args in cases(worker, ref, files, opts.ops, Path(scratch)):
            if opts.calibrate:
                settings["batches"][name] = calibrate(
                    [worker, ref, *args], settings["target_ns"]
                )
            if args[0] == "deflate-init":
                # C-only calibration for memory levels 1 through 9.
                counts = (44782, 47278, 2565, 2241, 1886, 1596, 1110, 753, 871)
                batch = counts[int(args[1]) - 1]
            elif args[0] == "inflate-init":
                batch = 320_000
            elif args[0] == "deflate-dict":
                batch = 80
            elif args[0] == "deflate-params":
                batch = settings["batches"][
                    name.replace("/deflate-params/", "/deflate/")
                ]
            elif args[0] == "inflate-dict":
                batch = 6000
            elif args[0] == "compress":
                variants = 4 if args[1] == "6" else 2
                count = settings["batches"][name.replace("/compress/", "/deflate/")]
                batch = variants * math.ceil(count / variants)
            elif args[0] == "uncompress":
                # Each complete cycle exercises all four entry points.
                count = settings["batches"][name.replace("/uncompress/", "/inflate/")]
                batch = 4 * math.ceil(count / 4)
            elif args[0] == "inflate-back":
                batch = settings["batches"][name.replace("/inflate-back/", "/inflate/")]
            elif args[0] == "inflate-sync":
                batch = math.ceil(8388608 / args[2].stat().st_size)
            else:
                batch = settings["batches"][name]
            result = measure(worker, libs, args, batch, settings)
            print(json.dumps(dict(name=name, **result)), file=raw, flush=True)
            results[name] = result
            print(
                f"{name:32} runtime {result['runtime']:.4f}x  RSS {result['memory']:.4f}x",
                flush=True,
            )
    if any(
        digest(lib) != record["sha256"] for lib, record in zip(libs, meta["libraries"])
    ):
        raise ValueError("Library changed during benchmarking")
    dump(folder / "metadata.json", meta)
    summary = summarize(results)
    summary["kind"] = "candidate" if opts.candidate else "C-only control"
    summary["partial"] = not set(OPS).issubset(opts.ops)
    dump(folder / "summary.json", summary)
    print(json.dumps(summary, indent=2))
    if opts.candidate:
        if summary["runtime"] >= 1.02 or summary["peak_memory_max"] >= 1.10:
            raise SystemExit("Candidate exceeds performance limit")
    elif not 0.99 <= summary["ci95"][0] <= summary["ci95"][1] <= 1.01:
        raise SystemExit("Baseline too noisy")
    elif opts.calibrate:
        dump(SETTINGS, settings)


if __name__ == "__main__":
    main()
