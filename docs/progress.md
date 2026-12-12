# zlib rewrite status

C reference `ahomescu/agent_prompt_v1` pinned at
`8a9077c7d85fc1cecea70f857829a66f3111c57f` (1.3.2.1-motley).
Follow [prompt](prompt.md). Test on Linux x86-64 only. Other targets
require portability review and remain unverified.

The [benchmark harness](../bench/README.md) uses 32 paired measurements
to balance the observed run-order effect. Two C-only controls met the noise
target ([baseline](../bench/baseline/), [repeat](../build/bench-2s0xw3aw/summary.json)).
The [matrix](../zlib-cross-matrix/README.md) verifies actual library identity.
Use MODE=inflate until Rust produces compressed data.

The [Rust workspace](../rust/README.md) stages a partial Linux shared
library. Implemented version, flags, errors, Adler-32, CRC-32 and streaming
inflate (raw, zlib and gzip), including history, dictionaries and copies.
Preserve the 33-bit Adler combination result for noncanonical LP64 seeds.
The decoder uses fixed-size tables, borrowed storage and a 48-bit lookahead
for complete matches. Release builds omit the Rust backtrace runtime for RSS.

Streaming inflate results on Linux x86-64
* Eleven Rust tests, Clippy, six benchmark tests and [original C tests](../build/sync-c.log)
  including infcover passed. The [ABI and differential checks](../build/sync-check.log)
  verified 33/93 function exports, z_stream and gz_header layouts, 24,874
  checksum and 2,647 lifecycle trace lines. All 1,913 inflate cases matched
  including partial input, invalid streams, in-place output, allocator failures,
  gzip headers and the data_type regression at an exact header boundary.
* The [20-config](../build/matrix/sync-commit.log) and
  [200-config](../build/matrix/inflate-stream-milestone.log) samples passed
  180 and 6,600 Rust decompressions. Only C can produce streams so compressed
  byte comparisons are pending.
* [Coverage](../build/coverage/tmp9e8vabki/lines.txt) reached 960/960 core
  lines and 301/304 core branches. Only the panic handler's unsafe abort
  in ffi/src/lib.rs was unexecuted. No API path should panic.
* [Inflate](../build/bench-0hwpn9u1/summary.json) across 44 workloads measured
  0.79993× runtime and at most 0.98644× peak RSS. Allocator peaks matched.
  Some small files remain slower (worst 1.53555× on xargs.1 level 1).
  [Checksums, init and dictionaries](../build/bench-scvuktxq/summary.json)
  measured 0.69579× runtime and at most 1.00152× peak RSS.

inflateSync matched all 1,934 trace lines, including retained bits, split
markers and recovery in all three wrappers. Unit tests exhaust short marker
patterns. The [search benchmark](../build/bench-qy9kicta/summary.json)
measured 0.31889× runtime and at most 0.98278× peak RSS across 11 files.

Next implement inflateBack with caller-owned window and input/output
callbacks, then the one-shot APIs. Deflate, gzip file I/O, full matrix,
extended fuzzing, performance and final acceptance remain pending until
the missing APIs are available. No known blockers.
