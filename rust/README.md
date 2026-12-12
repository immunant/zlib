# Rust port of zlib

This is an altered implementation of the zlib library. See the original
[license](../LICENSE). The safe algorithms live in `core`. C contracts,
ABI conversions and raw pointer access live in `ffi`. The current library
is partial. Check [progress](../docs/progress.md) before using it.

## Linux x86-64

After building the [reference](../bench/README.md), run from the project root

```sh
cargo test --manifest-path rust/Cargo.toml --workspace
python3 rust/stage.py
python3 rust/check.py
```

Staging uses the release profile to create one Rust LTO archive, then
links it with GNU ld and zlib's version script. This preserves both the
unversioned and versioned APIs. The staged library, linker symlink and
build metadata are in `build/rust/x86_64-unknown-linux-gnu/release/`.

The ABI check compares the staged exports against the implemented subset
of the pinned C library. It compiles a client once with the reference
headers and library and runs that binary against both builds. The client
checks the actual library behind each function pointer and logs results
under `build/rust-tests/`. Keep these traces identical for every API.

For measured line and branch coverage, run `python3 rust/coverage.py`
after staging. This Linux tool uses the installed nightly-2025-11-19
toolchain and llvm-profdata-21 / llvm-cov-21. It combines C client calls
against a separately instrumented library with Rust unit tests. Production
coverage excludes test source files. Inspect the reported directory's
`lines.txt` for each unsafe block and `coverage.json` for exact counts.

Until a codec is available use `make -C zlib-cross-matrix commit MODE=c-only`
for the matrix control. Run the [benchmark](../bench/README.md) with
`--ops adler32 crc32 inflate-init inflate-dict` to compare all currently implemented workloads.
