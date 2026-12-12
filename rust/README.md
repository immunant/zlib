# Rust port of zlib

This is an altered implementation of the zlib library. See the original
[license](../LICENSE). The safe algorithms live in `core`. C contracts,
ABI conversions and raw pointer access live in `ffi`. See the current
[progress report](../docs/progress.md) for results and limitations.

## Linux x86-64

After building the [reference](../bench/README.md), run from the project root

```sh
cargo test --manifest-path rust/Cargo.toml --workspace
python3 -B rust/test_architecture.py
python3 rust/stage.py
python3 rust/check.py
```

Staging uses the release profile to create one Rust LTO archive, then
links it with GNU ld and zlib's version script. This preserves both the
unversioned and versioned APIs. The staged library, linker symlink and
build metadata are in `build/rust/x86_64-unknown-linux-gnu/release/`.

The [architecture audit](ARCHITECTURE.md) runs as part of the ABI check.
The ABI check compares the staged exports against all exports of
the pinned C library. It compiles a client once with the reference
headers and library and runs that binary against both builds. The client
checks the actual library behind each function pointer and logs results
under `build/rust-tests/`. Keep these traces identical for every API.

For measured line and branch coverage, run `python3 rust/coverage.py`
after staging. This Linux tool uses the installed nightly-2025-11-19
toolchain and llvm-profdata-21 / llvm-cov-21. It combines C client calls
against a separately instrumented library with Rust unit tests. Production
coverage excludes test source files. Inspect the reported directory's
`lines.txt` and `coverage.json` for exact counts. The audit checks the
core thresholds and entry-point counts, then records every production
unsafe block in `unsafe.txt`. It uses the first counted line of each
block. The only expected exceptions are the panic handler and the
Windows-only wide path opener. An executed block need not have taken
every branch. Run `python3 rust/check.py --seeds 64` for extended
differential testing. The default is seed 1.

Run `make -C zlib-cross-matrix commit` to compare compressed streams
byte for byte and cross-decompress both outputs. Use `milestone` in place of `commit`
for the 200-configuration corpus sample and `full` for all 3,600.
The [benchmark](../bench/README.md)
can exercise every implemented workload with

```sh
python3 -B bench/run.py --candidate build/rust/x86_64-unknown-linux-gnu/release/libz.so.1 \
    --ops deflate inflate adler32 crc32 compress uncompress inflate-init \
    inflate-dict inflate-sync inflate-back deflate-init deflate-dict deflate-params \
    gzwrite gzread
```

Run `python3 rust/check.py --seeds 8` to repeat randomized compression and
decompression comparisons with seeds 1 through 8. The runner stops on
the first difference and leaves the failing seed's traces in place.
It also replays the original shared minigzip and example programs and
checks their loader resolution. The compress client
checks all four one-shot entry points, including exact and short buffers,
invalid levels and capacities above UINT_MAX.

The deflate_stream client compares per-call output, return codes, stream
fields, pending bytes, bit counts and allocator events for deterministic
inputs, including tiny writes, flush changes, midstream copies and custom
gzip headers. The level-zero path can write directly to caller storage.
Other levels share a buffer between symbols and pending output. The
initialized prefix grows on demand, so custom allocators may return
uninitialized memory.

The differential inflate client replays pinned C streams, input mutations,
truncations, random bytes and public test vectors from infcover.c. It also
checks allocation failures, partially decoded copies, flush boundaries,
in-place decoding and gzip header fields. Each record of
`build/rust-tests/inflate.cases` contains seven little-endian 32-bit
integers (window bits, input length, input chunk, output capacity, flush,
allocation to fail and validation flag) followed by the input bytes.
Compare `inflate.reference` and `inflate.rust` as binary files since
they include the actual output interleaved with each call's trace.
The back client reuses the raw cases, varying the callback window, read
sizes, initial input and failing writes. It records the public stream
cursors at every callback. The sync client checks restart after a damaged
block and every split of the full-flush marker.

The infcover test that changes a private C mode during a callback has
no valid Rust equivalent. The decoder stores a typed mode and lends it
exclusively during the call. The public tests exercise an uninitialized
stream, invalid initialization arguments and failed callbacks instead.

Release builds use no_std with abort-on-panic to avoid loading Rust's
backtrace machinery. The abort call in ffi/src/lib.rs is a last resort
for internal bugs. No C input should reach it. The instrumented coverage
build leaves this unsafe block unexecuted.

The gzip file layer uses the target CRT for file descriptors and errno.
A seek before the first gzputc or close exposed uninitialized gap bytes
in the pinned C implementation (gz_zero clears a zero-length buffer
before initialization). Rust always fills the gap with zeros as specified.
The regression compares with explicit zero writes. After a stalled
direct write the C implementation leaves its input cursor pointing into
caller memory. Rust snapshots the pending suffix for a subsequent flush.
The snapshot may temporarily require a larger buffer and can return a
memory error if allocation fails. The caller may reuse its own buffer
immediately without changing the pending data.

## Formatted output

The pinned `gzwrite.c` disables gzprintf and gzvprintf while the public
header still declares both. The release link includes `ffi/printf.c` for
the platform's variadic ABI and vsnprintf. Rust owns the destination and
implements capacity checks, buffering, error handling and compression.
The shim uses two private hooks. The Linux version script hides both.

The same reference-linked client uses weak symbols to detect the two
extra exports. It compares compressed and transparent output with known
formatted bytes sent through C gzwrite. It checks zero-length, oversized
and embedded NUL results, plus retries on a full nonblocking pipe.
There is no direct timing or return-code oracle for these functions
in the pinned binary. The gzip benchmarks exercise the shared I/O path.

## Native packaging

Run `python3 rust/stage.py` with the host Rust and C toolchains.
The output directory is `build/rust/<rustc-host>/release/`. The build
manifest records the native link command and library digest.

| System | Library and link name | Link settings |
| --- | --- | --- |
| Linux | libz.so.1 and libz.so | ELF SONAME libz.so.1 and the repository version script |
| macOS | libz.1.dylib and libz.dylib | Default configure install name /usr/local/lib/libz.1.dylib, compatibility 1, current 1.3.2 |
| MinGW | zlib1.dll and libz.dll.a | GCC and win32/zlib.def |
| MSVC | zlib1.dll and zdll.lib | Developer command prompt, dynamic CRT and win32/zlib.def |

The DLL uses the default C calling convention. Windows builds include
gzopen_w. macOS uses the public list without that Windows API. Linux
x86-64 is the only verified target. `python3 -B rust/test_stage.py`
checks the generated command arguments and export lists on Linux.
These tests do not verify other linkers or runtimes.

The public structures use repr(C), native C integer widths and native
pointers. Large-file entry points use signed 64-bit offsets. Ordinary
offsets follow the default target header. Linux glibc on 32-bit x86
and ARM uses a 32-bit off_t with separate large-file functions.
File access uses Unix or Windows CRT flags and the target's errno slot.
The core uses byte-order conversions and unaligned byte slices, with
no required SIMD features. Link applications against the staged shared
library so the exports and formatted-output shim are included.
