"""Check dependency direction, source boundaries and production Rust counts."""

import json
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parent
FORBIDDEN = re.compile(
    r"\*\s*(?:const|mut)\b|&\s*raw\s+(?:const|mut)\b"
    r"|\b(?:as_ptr|as_mut_ptr|addr_of|addr_of_mut|NonNull|ptr)\b"
    r'|\bextern\s*(?:"|\{|fn\b)'
    r"|\b(?:libc|zlib_ffi|z_stream(?:_s)?|z_streamp|gzFile(?:_s)?"
    r"|gz_header(?:_s)?|gz_headerp|GzHeader|Stream)\b"
)
EXPORT = re.compile(r'extern\s+"C"\s+fn\s+(\w+)\s*\(')


def dependencies(metadata):
    packages = {p["id"]: p["name"] for p in metadata["packages"]}
    nodes = {n["id"]: n["dependencies"] for n in metadata["resolve"]["nodes"]}
    core = next(k for k in metadata["workspace_members"] if packages[k] == "zlib-core")
    todo = [core]
    seen = set()
    while todo:
        key = todo.pop()
        if key in seen:
            continue
        seen.add(key)
        if packages[key] in ("libc", "zlib-ffi"):
            raise ValueError(f"Forbidden core dependency {packages[key]}")
        todo.extend(nodes[key])


def code(source):
    # Keep line numbers for diagnostics, including across block comments.
    return re.sub(
        r"//[^\n]*|/\*.*?\*/",
        lambda match: " " + "\n" * match[0].count("\n"),
        source,
        flags=re.S,
    )


def check_core(path, source):
    body = code(source)
    if path.name == "lib.rs" and "#![forbid(unsafe_code)]" not in body.splitlines():
        raise ValueError("Missing unsafe code prohibition")
    if hit := FORBIDDEN.search(body):
        line = body.count("\n", 0, hit.start()) + 1
        raise ValueError(f"{path}:{line} contains {hit.group()}")


def check_calls(path, source, exports):
    # Public aliases and internal sessions must share private Rust adapters.
    # Codec constructors share names with C symbols. Include module paths.
    body = re.sub(r"\bfn\s+\w+\s*\(", "(", code(source))
    for hit in re.finditer(r"(?<![.\w])((?:\w+\s*::\s*)*)(\w+)\s*\(", body):
        if re.search(r"\bCodec\s*::\s*$", hit[1]):
            continue
        if hit[2] in exports:
            line = body.count("\n", 0, hit.start()) + 1
            raise ValueError(f"{path}:{line} calls exported {hit[2]}")


def check():
    dependencies(
        json.loads(
            subprocess.check_output(
                ["cargo", "metadata", "--locked", "--format-version", "1", "--offline"],
                cwd=ROOT,
            )
        )
    )
    sources = {
        path: path.read_text()
        for crate in ("core", "ffi")
        for path in sorted((ROOT / crate / "src").rglob("*.rs"))
    }
    exports = {
        name
        for path, source in sources.items()
        if path.name != "tests.rs" and path.is_relative_to(ROOT / "ffi")
        for name in EXPORT.findall(code(source))
    }
    for crate in ("core", "ffi"):
        lines = blocks = 0
        for path, source in sources.items():
            if not path.is_relative_to(ROOT / crate):
                continue
            if crate == "core":
                check_core(path, source)
            if path.name == "tests.rs":
                continue
            check_calls(path, source, exports)
            lines += len(source.splitlines())
            blocks += len(re.findall(r"\bunsafe\s*\{", code(source)))
        print(f"{crate} {lines} lines, {blocks} unsafe blocks")


if __name__ == "__main__":
    check()
