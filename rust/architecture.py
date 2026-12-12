"""Check the core boundary and inventory production Rust source."""
import re
import subprocess
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def check():
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--offline"], cwd=ROOT))
    packages = {p["name"]: p for p in metadata["packages"]}
    nodes = {n["id"]: n["dependencies"] for n in metadata["resolve"]["nodes"]}
    todo = [packages["zlib-core"]["id"]]
    seen = set()
    while todo:
        key = todo.pop()
        if key in seen:
            continue
        seen.add(key)
        todo.extend(nodes[key])
    for name, package in packages.items():
        if (name == "libc" or name.startswith("zlib-ffi")) and package["id"] in seen:
            raise ValueError(f"Forbidden core dependency {name}")
    if "#![forbid(unsafe_code)]" not in (ROOT / "core/src/lib.rs").read_text().splitlines():
        raise ValueError("Missing unsafe code prohibition")
    forbidden = re.compile(r'\*\s*(?:const|mut)\b|\bextern\s*(?:"|\{)|\b(?:libc|z_stream|gzFile_s|gz_header|GzHeader|Stream)\b')
    for crate in ("core", "ffi"):
        lines = blocks = 0
        for path in sorted((ROOT / crate / "src").rglob("*.rs")):
            source = path.read_text()
            if path.name != "tests.rs":
                lines += len(source.splitlines())
                blocks += source.count("unsafe {")
            if crate == "core" and (hit := forbidden.search(re.sub(r"//.*", "", source))):
                raise ValueError(f"{path} contains {hit.group()}")
        print(f"{crate} {lines} lines, {blocks} unsafe blocks")


if __name__ == "__main__":
    check()
