# Linux x86-64 acceptance

The reference is zlib 1.3.2.1-motley at
`8a9077c7d85fc1cecea70f857829a66f3111c57f`. The staged Linux library
has SHA-256 `ac626b4f114ed0cb978958ad6b22c1e3bf5f1735081064794b00eddb9f4b37c0`.
All other targets remain unverified. See [native packaging](README.md#native-packaging)
for the portability review and [progress](../docs/progress.md) for local logs.

## Reproduction

Use the [pinned reference build and benchmark settings](../bench/README.md).
Run the commands below from the repository root with the Canterbury
submodule present. The release link uses Rust's static archive, the
variadic C shim and the platform C runtime. The only ELF NEEDED entry
is libc.so.6. The SONAME is libz.so.1.

```sh
sh bench/reference.sh
cargo fmt --manifest-path rust/Cargo.toml --all --check
cargo clippy --manifest-path rust/Cargo.toml --workspace --all-targets -- -D warnings
cargo test --manifest-path rust/Cargo.toml --workspace
python3 -B -m unittest discover -s bench
python3 -B rust/test_stage.py
python3 -B rust/test_architecture.py
python3 -B rust/architecture.py
python3 -B zlib-cross-matrix/test_matrix.py
python3 rust/stage.py
python3 -B rust/check.py --seeds 64
python3 -B rust/coverage.py
make -C zlib-cross-matrix commit
make -C zlib-cross-matrix milestone
make -C zlib-cross-matrix full JOBS=8
```

Run the [full benchmark command](README.md#linux-x86-64) after other
tests finish, followed by `python3 -B bench/tables.py` and
`python3 -B bench/blocks.py`.

## What the checks measure

* The ELF check compares SONAME, linker name and every reference symbol
  and version. The original shared example and minigzip binaries run
  against both libraries. The clients use C reference headers, and C11
  assertions check size, alignment and each field offset of z_stream,
  gz_header and the public gzFile_s prefix.
* The differential clients compare binary traces including output bytes,
  return codes, error text, counters, pending bits, checksum state and
  callback activity. Allocation tests fail successive allocations and
  check frees against a live allocation ledger. The inflate generator
  includes public infcover vectors, invalid headers, corrupt checksums,
  truncations and random inputs. See [the private-state exception](README.md#linux-x86-64).
* The runtime gate applies to the geometric mean of median elapsed time
  ratios. The peak RSS gate applies to every individual workload. The
  two C-only controls passed the noise target with 32 alternating pairs.
  The 32nd pair balances the measurement order. Allocator peaks are
  recorded separately from process RSS.

## Architecture

The [boundary audit](ARCHITECTURE.md) records each native responsibility
and the checks on the dependency graph, source and internal calls. Core
grew from 2,630 to 4,916 production lines with zero unsafe blocks.
FFI went from 3,949 to 3,055 lines. Narrower memory and callback
adapters raised the explicit unsafe block count from 169 to 184.
The only explicit loop in FFI bounds checksum slices. The core controls
all codec loops, including callback, one-shot and gzip operations.
The independently testable Rust interfaces remain internal.

## Coverage and safety

| Measurement | Result |
| --- | --- |
| Applicable public functions exercised | 95/95 |
| Core line coverage | 3,370/3,469 (97.15%) |
| Core branch coverage | 1,230/1,346 (91.38%) |
| Applicable production unsafe blocks entered | 182/182 |
| Known regression groups exercised | 9/9 |

All 93 functions in the reference binary were exercised. The two
additional header declarations are tested with formatted output and
equivalent explicit writes. The pinned binary has neither symbol, so
it cannot supply a direct return-code or timing comparison for these
functions. See [formatted output](README.md#formatted-output).

The algorithm crate forbids unsafe Rust. The FFI crate uses unsafe
blocks to read and update C-owned data, borrow raw buffers, initialize
and release storage, invoke callbacks and call the CRT. Tests cover
entry into each applicable block. These counts alone cannot establish
soundness. Two production blocks were excluded.

* [ffi/src/lib.rs line 16](ffi/src/lib.rs#L16) calls abort on panic.
  Exercising this fallback requires an internal bug or deliberately
  panicking in the library. No supported API path should reach it.
* [ffi/src/gzip.rs line 434](ffi/src/gzip.rs#L434) forwards a Windows
  wide path from gzopen_w. Linux builds omit it.

The known regression groups and their checks are listed below.

| Case | Check |
| --- | --- |
| Noncanonical Adler combinations retaining bit 32 | core/src/adler/tests.rs and checksums.c |
| data_type when input ends at the wrapper header | check.py and inflate.c |
| Six-byte callback refill during a length code | check.py and back.c |
| Internal tree node indices above 511 | ffi/src/tests.rs and blocks.c |
| Lazy search inheriting a zero match length | deflate_params.c |
| Match tuning above 258 | deflate_params.c |
| Seek before initial gzputc or close | ffi/src/gzip/write/tests.rs |
| Retrying formatted writes after a full pipe | formatted.c |
| Retrying direct writes with small and large pending buffers | gzip_write.c |

The pinned implementation can expose uninitialized seek gaps. Rust
writes zeros for that case. A stalled direct write snapshots pending
bytes to avoid borrowing across calls. This can require extra memory
on the error path. See [gzip file behavior](README.md#linux-x86-64).

## Subsystem verification

Each codec, one-shot and file milestone passed the 20-configuration
sample on three files and the 200-configuration sample on all 11 files.
The latter gives 2,200 byte comparisons and 26,400 decompressions per
milestone. Each commit was measured on the affected operations before
commit. The remaining operations were measured subsequently by staging
each Git archive and checking that the release SHA-256 matched its
earlier measurement. The combined rows below cover 328 distinct cases
each, all using the same pinned C build identity and frozen settings.

| Commit | Subsystem | Cases before commit | Runtime | Maximum RSS |
| --- | --- | ---: | ---: | ---: |
| 7d415de6 | Deflate | 110 | 0.75346× | 1.04371× |
| cb61d48e | Inflate | 143 | 0.74756× | 1.06019× |
| 07e92380 | One-shot | 88 | 0.74927× | 1.08354× |
| 7da516da | Gzip | 22 | 0.75091× | 1.07201× |

## Final results

All 28 Rust tests, seven benchmark tests, four matrix tests, four
architecture tests and two packaging tests passed. The original tests,
Clippy and formatting checks passed. All 64 seeds matched, including
5,017 inflate fixtures per seed. The commit and milestone samples passed. The unsampled run
compressed all 11 files at 3,600 configurations each with both libraries.
All 39,600 pairs matched byte for byte. Each of the four producer and
consumer combinations passed 118,800 decompressions with three buffer
configurations per stream, for 475,200 successful decompressions.

The table gives Rust divided by C. The first row is a subset of the second.

| Workload | Runtime | Highest peak RSS ratio |
| --- | ---: | ---: |
| 132 default workloads | 0.66936× | 1.04467× |
| [All 328 workloads](../bench/candidate/summary.json) | 0.72126× | 1.08731× |
| [Huffman tables](../bench/candidate/tables/result.json) | 0.92003× | 1.06428× |
| [Block encoder](../bench/candidate/blocks/result.json) | 0.75518× | 1.03171× |

The 95% interval for the 328-workload mean was 0.72119–0.72140×.
Of those cases, 89 took longer in Rust. The highest runtime ratio was
1.62048× for grammar.lsp with inflateBack at level 0. Peak RSS was
closest to the limit for cp.html with deflate dictionaries
(2,428 KiB C and 2,640 KiB Rust).
Both requested a peak of 536,224 bytes from the custom allocator.
All 196 workloads with allocation callbacks had equal allocator peaks.

The [raw measurements](../bench/candidate/raw.jsonl) and
[metadata](../bench/candidate/metadata.json) preserve the paired times,
settings and library identities. The checkout field records HEAD at
measurement time, before committing the Adler change as b57bbcca.
The independently staged matrix and fuzz build matched the repository
release byte for byte. The hash at the top identifies both copies.

## Comparison with the previous Rust library

At 590f4f66 the runtime ratio was 0.74656× C and maximum RSS was
1.05693× C. After the boundary cleanup at 9886509b, runtime reached
0.75218× C. A paired run against the earlier Rust library showed
Adler-32 taking 4.56% longer and level-zero inflate 3.19% longer.
The 950-byte compiled Adler update function was identical in both
builds, so the timing difference alone did not identify a source change.

Reducing Adler chunks to 2,048 bytes allows two column sums to share
a 16-bit addition before widening. The maximum sum is 65,280. Tests
check unequal column weights and maximal inputs around the new and old
reduction boundaries. The final runtime ratio relative to C improved
3.39% over 590f4f66.

A separate [paired Rust comparison](../bench/candidate/previous-rust/summary.json)
measured 0.96701× the previous Rust runtime across all 328 cases. The
[recorded libraries](../bench/candidate/previous-rust/metadata.json)
are in measurement order. For this diagnostic the first worker loaded
a rebuild of 590f4f66 with the original release hash, using the same
batches, worker and CPU as the C comparison. The C build fields describe
the reference headers and toolchain. The [timings](../bench/candidate/previous-rust/raw.jsonl)
give 0.71301× for Adler-32 and 0.79345× for level-zero inflate.

The direct run showed slower initialization and callback cases. A
[repeat of 86 cases](../bench/candidate/previous-rust/repeat/raw.jsonl)
kept the same binaries and settings. Deflate initialization at memory
level 4 moved from 1.24955× to 0.9984×. Level-zero inflateBack on
asyoulik.txt moved from 1.22708× to 0.9859×. These outliers did not
reproduce. Across all inflateBack cases the ratios were 1.01346× and
1.00297×. Inflate initialization remained slower at 1.01994× and
1.01867×, with unchanged allocation peaks. Parameter changes and
gzip writes were within 0.7% of the earlier Rust times in both runs.
The acceptance numbers above use the entire original run.
