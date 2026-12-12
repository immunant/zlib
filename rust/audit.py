"""Check Linux coverage gates after the instrumented C clients have passed."""

import json
from pathlib import Path
import re

import check
from stage import RUST


def audit(folder):
    report = json.loads((folder / "coverage.json").read_text())["data"][0]
    calls = {fn["name"] for fn in report["functions"] if fn["count"]}
    # formatted.c also asserts both C shim entry points are called.
    missing = (check.IMPLEMENTED | {"rust_format_begin", "rust_format_end"}) - calls
    if missing:
        raise ValueError(f"Untested public entry points or shim hooks {missing}")
    print(f"Exercised {len(check.IMPLEMENTED)} Rust exports and both C shim exports")
    summaries = [
        f["summary"]
        for f in report["files"]
        if Path(f["filename"]).is_relative_to(RUST / "core/src")
    ]
    for metric, target in (("lines", 95), ("branches", 90)):
        n = sum(s[metric]["count"] for s in summaries)
        hits = sum(s[metric]["covered"] for s in summaries)
        print(f"Core {metric} {hits}/{n} ({100 * hits / n:.2f}%)")
        if 100 * hits < target * n:
            raise ValueError(f"Core {metric} below {target}%")

    # rustfmt gives each block a distinct line. LLVM sometimes assigns
    # the counter to the first statement instead of the opening brace.
    counts = {}
    for line in (folder / "lines.txt").read_text().splitlines():
        if line.endswith(".rs:"):
            path = Path(line[:-1])
        elif match := re.match(r"^ *(\d+)\| *([\d.]+[kMGT]?)\|", line):
            counts[path, int(match[1])] = match[2]

    entries = []
    missed = []
    covered = 0
    for path in sorted((RUST / "ffi/src").rglob("*.rs")):
        if path.name == "tests.rs":
            continue
        lines = path.read_text().splitlines()
        for i, line in enumerate(lines, 1):
            if "unsafe {" not in line:
                continue
            j = i
            while (
                (path, j) not in counts and j < len(lines) and "}" not in lines[j - 1]
            ):
                j += 1
            count = counts.get((path, j), "-")
            label = f"{path.relative_to(RUST)}:{i}"
            if count not in ("0", "-"):
                covered += 1
            elif "abort()" in line:
                label += " (panic handler)"
            elif "mode, true)" in line and "gzopen_w" in lines[i - 3]:
                label += " (Windows only)"
            else:
                missed.append(label)
            entries.append(f"{label} {count}")
    (folder / "unsafe.txt").write_text("\n".join(entries) + "\n")
    print(f"Unsafe blocks executed {covered}/{len(entries)} before exclusions")
    if missed:
        raise ValueError(f"Uncovered unsafe blocks {missed}")
