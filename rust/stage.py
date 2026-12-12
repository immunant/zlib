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


def link_command(target, out, archive):
    shim = str(RUST / "ffi/printf.c")
    exports = ROOT / "win32/zlib.def"
    if "-windows-" in target:
        library = out / "zlib1.dll"
        if target.endswith("msvc"):
            # The default zlib1.dll uses the C calling convention, including
            # on 32-bit Windows. Use the dynamic CRT for shared descriptors.
            link = [
                "cl",
                "/nologo",
                "/LD",
                "/MD",
                "/O2",
                "/std:c11",
                f"/Fo{out / 'printf.obj'}",
                shim,
                str(archive),
                "legacy_stdio_definitions.lib",
                "/link",
                f"/DEF:{exports}",
                f"/OUT:{library}",
                f"/IMPLIB:{out / 'zdll.lib'}",
            ]
        else:
            link = [
                "gcc",
                "-shared",
                "-O2",
                shim,
                str(exports),
                str(archive),
                f"-Wl,--out-implib,{out / 'libz.dll.a'}",
                "-o",
                str(library),
            ]
        return library, None, link

    if target.endswith("apple-darwin"):
        # Mirror configure's default prefix, VER1 and VER3. Reuse the
        # public export list without the Windows-only wide opener.
        names = [
            "_" + name.strip()
            for name in exports.read_text().splitlines()
            if name.startswith(" ") and name.strip() != "gzopen_w"
        ]
        symbols = out / "exports.txt"
        symbols.write_text("\n".join(names) + "\n")
        library = out / "libz.1.dylib"
        link = [
            "cc",
            "-dynamiclib",
            "-install_name",
            "/usr/local/lib/libz.1.dylib",
            "-compatibility_version",
            "1",
            "-current_version",
            "1.3.2",
            "-exported_symbols_list",
            str(symbols),
            "-Wl,-dead_strip",
            "-O2",
            shim,
            str(archive),
            "-o",
            str(library),
        ]
        return library, out / "libz.dylib", link

    if "-linux-" not in target:
        raise ValueError(f"Unsupported native target {target}")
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
        shim,
        str(archive),
        "-o",
        str(library),
    ]
    return library, out / "libz.so", link


def stage():
    target = host()
    out = ROOT / "build/rust" / target / "release"
    out.mkdir(parents=True, exist_ok=True)
    build = ["cargo", "build", "--locked", "--release", "--target", target]
    subprocess.run(build, cwd=RUST, check=True)
    name = "z.lib" if target.endswith("msvc") else "libz.a"
    archive = RUST / "target" / target / "release" / name
    library, linker_name, link = link_command(target, out, archive)
    subprocess.run(link, check=True)
    if linker_name is not None:
        if not linker_name.is_symlink():
            linker_name.symlink_to(library.name)
        if not linker_name.samefile(library):
            raise RuntimeError(f"Stale linker name {linker_name}")
    if link[0] == "cl":
        linker = subprocess.run(["cl"], text=True, capture_output=True).stderr.strip()
    else:
        linker = tool(link[0], "--version")
    info = dict(
        sha256=hashlib.sha256(library.read_bytes()).hexdigest(),
        build=build,
        link=link,
        rustc=tool("rustc", "-vV"),
        cargo=tool("cargo", "-V"),
        linker=linker,
        workspace=(RUST / "Cargo.toml").read_text(),
    )
    (out / "build-info.json").write_text(json.dumps(info, indent=2) + "\n")
    print(library)


if __name__ == "__main__":
    stage()
