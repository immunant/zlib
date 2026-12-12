"""Build the optimized Rust archive and apply the native zlib shared-library ABI."""

import hashlib
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
RUST = ROOT / "rust"


def tool(*args):
    return subprocess.check_output(args, cwd=RUST, text=True).strip()


def host():
    return next(
        line.split()[1]
        for line in tool("rustc", "-vV").splitlines()
        if line.startswith("host:")
    )


def stage():
    target = host()
    out = ROOT / "build/rust" / target / "release"
    out.mkdir(parents=True, exist_ok=True)
    build = ["cargo", "build", "--locked", "--release", "--target", target]
    subprocess.run(build, cwd=RUST, check=True)
    archive = RUST / "target" / target / "release/libz.a"

    # rustc's anonymous cdylib export list overrides the named ELF versions.
    # Link the single LTO object through the same version script as the C build.
    # Keep Rust runtime symbols private so unused sections can be discarded.
    versions = out / "exports.map"
    versions.write_text((ROOT / "zlib.map").read_text().replace("_*;", "_*; rust_*;"))
    library = out / "libz.so.1"
    link = [
        "gcc",
        "-shared",
        "-Wl,-soname,libz.so.1,-z,defs,--gc-sections,--strip-debug",
        "-Wl,-u,zlibVersion",
        f"-Wl,--version-script={versions}",
        "-fPIC",
        str(RUST / "ffi/printf.c"),
        str(archive),
        "-o",
        str(library),
    ]
    subprocess.run(link, check=True)
    linker_name = out / "libz.so"
    if not linker_name.is_symlink():
        linker_name.symlink_to(library.name)
    if not linker_name.samefile(library):
        raise RuntimeError(f"Stale linker name: {linker_name}")
    info = dict(
        sha256=hashlib.sha256(library.read_bytes()).hexdigest(),
        build=build,
        link=link,
        rustc=tool("rustc", "-vV"),
        cargo=tool("cargo", "-V"),
        linker=tool("gcc", "--version"),
        workspace=(RUST / "Cargo.toml").read_text(),
    )
    (out / "build-info.json").write_text(json.dumps(info, indent=2) + "\n")
    print(library)


if __name__ == "__main__":
    stage()
