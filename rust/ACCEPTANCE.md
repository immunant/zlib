# Linux x86-64 acceptance

The reference is zlib 1.3.2.1-motley at
`8a9077c7d85fc1cecea70f857829a66f3111c57f`. The staged Linux library
has SHA-256 `eb7acd0d2cd1c0d1bbced12e4a8c675b127673aacf7b6dbee56c3077e21c9960`.
All other targets remain unverified. See [native packaging](README.md#native-packaging)
for the portability review and [progress](../docs/progress.md) for local logs.

## Reproduction

Use the [pinned reference build and benchmark settings](../bench/README.md).
Run the commands below from the repository root with the Canterbury
submodule present. The release link uses Rust's static archive, the
variadic C shim and the platform C runtime. No C zlib objects or system
zlib dependencies enter the candidate.

```sh
sh bench/reference.sh
cargo fmt --manifest-path rust/Cargo.toml --all --check
cargo clippy --manifest-path rust/Cargo.toml --workspace --all-targets -- -D warnings
cargo test --manifest-path rust/Cargo.toml --workspace
python3 -B -m unittest discover -s bench
python3 -B rust/test_stage.py
python3 -B zlib-cross-matrix/test_matrix.py
python3 rust/stage.py
python3 -B rust/check.py --seeds 64
python3 -B rust/coverage.py
make -C zlib-cross-matrix commit
make -C zlib-cross-matrix milestone
make -C zlib-cross-matrix full JOBS=20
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

## Coverage and safety

| Measurement | Result |
| --- | --- |
| Applicable public functions exercised | 95/95 |
| Core line coverage | 1,778/1,818 (97.80%) |
| Core branch coverage | 558/586 (95.22%) |
| Applicable production unsafe blocks entered | 167/167 |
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
* [ffi/src/gzip.rs line 561](ffi/src/gzip.rs#L561) forwards a Windows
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

## Final results

All 17 Rust tests, seven benchmark tests, four matrix tests and two
packaging tests passed. The original tests, Clippy and formatting
checks passed. All 64 seeds matched, including 5,017 inflate fixtures
per seed. The commit and milestone samples passed. The unsampled run
compressed all 11 files at 3,600 configurations each with both libraries.
All 39,600 pairs matched byte for byte. Each of the four producer and
consumer combinations passed 118,800 decompressions with three buffer
configurations per stream, for 475,200 successful decompressions.

The table gives Rust divided by C. The first row is a subset of the second.

| Workload | Runtime | Highest peak RSS ratio |
| --- | ---: | ---: |
| 132 default workloads | 0.70724× | 1.04509× |
| [All 328 workloads](../bench/candidate/summary.json) | 0.74656× | 1.05693× |
| [Huffman tables](../bench/candidate/tables/result.json) | 0.92460× | 1.05785× |
| [Block encoder](../bench/candidate/blocks/result.json) | 0.75482× | 1.03021× |

The 95% interval for the 328-workload mean was 0.74649–0.74670×.
Of those cases, 83 took longer in Rust. The highest runtime ratio was
1.64152× for xargs.1 with inflateBack at level 0. All 196 workloads
with allocation callbacks had equal allocator peaks. The
[raw measurements](../bench/candidate/raw.jsonl) and
[build and input metadata](../bench/candidate/metadata.json) preserve
the paired measurements, frozen settings and exact library identities.
