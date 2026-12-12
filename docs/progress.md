# zlib rewrite status

C reference `ahomescu/agent_prompt_v1` pinned at
`8a9077c7d85fc1cecea70f857829a66f3111c57f` (1.3.2.1-motley).
Follow [prompt](prompt.md). Test on Linux x86-64 only. Other targets
require portability review and remain unverified.

The [benchmark harness](../bench/README.md) uses 32 paired measurements
to balance the observed run-order effect. Two C-only controls met the noise
target ([baseline](../bench/baseline/), [repeat](../build/bench-2s0xw3aw/summary.json)).
The [matrix](../zlib-cross-matrix/README.md) verifies actual library identity.
Use the default MODE=both for both producers and consumers.

The [Rust workspace](../rust/README.md) stages a partial Linux shared
library. Implemented version, flags, errors, Adler-32, CRC-32 and streaming
deflate and inflate (raw, zlib and gzip), including history, dictionaries, copies, sync recovery and inflateBack.
Preserve the 33-bit Adler combination result for noncanonical LP64 seeds.
The decoder uses fixed-size tables, borrowed storage and a 48-bit lookahead
for complete matches. Release builds omit the Rust backtrace runtime for RSS.

Current partial results on Linux x86-64
* Seventeen Rust tests, Clippy, seven benchmark tests and [original C tests](../build/writer-c.log)
  including infcover passed. The [ABI and differential checks](../build/writer-check.log)
  verified 86/93 function exports, z_stream and gz_header layouts, 24,874
  checksum and 2,647 lifecycle trace lines. All 5,017 inflate cases matched
  including partial input, invalid streams, in-place output, allocator failures,
  gzip headers and the data_type regression at an exact header boundary.
* The [20-config](../build/matrix/writer-commit.log) and
  [200-config](../build/matrix/compress-milestone.log) samples matched 60
  and 2,200 compressed streams byte for byte. All 720 and 26,400
  decompressions passed across the four producer and consumer pairs.
* [Coverage](../build/coverage/tmpv21fuyv6/lines.txt) reached 1778/1818 core
  lines and 557/586 core branches. Only the panic handler's unsafe abort
  in ffi/src/lib.rs was unexecuted. No API path should panic.
* [306 implemented workloads](../build/bench-s9mr1snv/summary.json) averaged
  0.74684× C runtime and at most 1.06505× peak RSS. One-shot compression
  averaged 0.88604× and streaming compression 0.87732×. Individual cases
  can be slower, up to 1.5760× for grammar.lsp callback decoding at level 0.
* [Eight differential seeds](../build/compress-fuzz.log) passed. The four
  compress APIs matched 18,415,484 bytes of trace and output for seed 1,
  including exact and short destinations and lengths above UINT_MAX.
  The four uncompress APIs matched 5,548,218 bytes. The pinned example
  runs against both builds with NO_GZCOMPRESS until gzip files work.

Gzip opens, seeks and writes matched 678,565 bytes of traces and output.
The [110 affected cases](../build/bench-2p_h635d/summary.json) averaged
0.87430× runtime (gzwrite 0.95849×), maximum RSS 1.04957× after caching
two-byte match tails. Parameter tests include oversized nice lengths.
Rust zero-fills seek gaps even when C leaks uninitialized bytes before
the first gzputc or close. See the Rust README for safety differences.

Next integrate the gzip read draft in build/gzprep. The pinned gzwrite.c
disables gzprintf and gzvprintf despite their zlib.h declarations. Test
these separately against explicit writes. Reader benchmarks, full matrix,
extended fuzzing, platform packaging and final acceptance await completion
of the file APIs. No known blockers.
