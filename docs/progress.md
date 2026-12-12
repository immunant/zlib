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
inflate (raw, zlib and gzip), including history, dictionaries, copies, sync recovery and inflateBack.
Preserve the 33-bit Adler combination result for noncanonical LP64 seeds.
The decoder uses fixed-size tables, borrowed storage and a 48-bit lookahead
for complete matches. Release builds omit the Rust backtrace runtime for RSS.

Current partial results on Linux x86-64
* Fourteen Rust tests, Clippy, seven benchmark tests and [original C tests](../build/defhist-c.log)
  including infcover passed. The [ABI and differential checks](../build/defhist-check.log)
  verified 56/93 function exports, z_stream and gz_header layouts, 24,874
  checksum and 2,647 lifecycle trace lines. All 5,017 inflate cases matched
  including partial input, invalid streams, in-place output, allocator failures,
  gzip headers and the data_type regression at an exact header boundary.
* The [20-config](../build/matrix/defhist-commit.log) and
  [200-config](../build/matrix/back-milestone.log) samples passed
  180 and 6,600 Rust decompressions. Only C can produce streams so compressed
  byte comparisons are pending.
* [Coverage](../build/coverage/tmpm55pxb7b/lines.txt) reached 1142/1157 core
  lines and 349/366 core branches. Only the panic handler's unsafe abort
  in ffi/src/lib.rs was unexecuted. No API path should panic.
* [Callback decoding](../build/bench-02zm8b49/summary.json) across 44
  workloads measured 0.95252× runtime and at most 0.99020× peak RSS.
  Several small or stored cases are slower, up to 1.4851×. Callback
  correctness matched C across 2,544 cases including failed writes, window
  wrapping and a regression on six-byte reads in the middle of a code.
* [Other implemented workloads](../build/bench-1xzj1ymb/summary.json)
  measured 0.61344× runtime and at most 1.00000× peak RSS across 99 cases.
  Streaming inflate alone reached 0.63135× runtime after batching bit
  refills and specializing short matches. All 1,934 sync trace lines
  matched C including retained bits and split markers in all wrappers.

The four uncompress APIs matched 5,548,218 bytes of trace and output
including truncation, unused input, null and short destinations, and
capacities above UINT_MAX. [44 one-shot workloads](../build/bench-njrazh2v/summary.json)
measured 0.60000× runtime and at most 0.98941× peak RSS.

Deflate initialization, reset, tuning, header registration, pending and
used bits, bounds and cleanup matched 18,657 trace lines including all
five allocation failures. [Nine memory levels](../build/bench-p06ugyjr/summary.json)
measured 0.83192× runtime and at most 0.98410× peak RSS.

Deflate dictionary loading, hash chains and copies matched 2,242,806
bytes including window slides and allocation failures. The [dictionary
benchmark](../build/bench-x3sw2_lg/summary.json) measured 0.76020×
runtime and at most 1.02000× peak RSS.

Next generate Huffman codes and emit stored, fixed and dynamic blocks.
Compression, gzip file I/O, full matrix, extended fuzzing, performance and
final acceptance remain pending until the missing APIs are available.
No known blockers.
