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
* Fifteen Rust tests, Clippy, seven benchmark tests and [original C tests](../build/stream-c.log)
  including infcover passed. The [ABI and differential checks](../build/stream-check.log)
  verified 57/93 function exports, z_stream and gz_header layouts, 24,874
  checksum and 2,647 lifecycle trace lines. All 5,017 inflate cases matched
  including partial input, invalid streams, in-place output, allocator failures,
  gzip headers and the data_type regression at an exact header boundary.
* The [20-config](../build/matrix/stream-commit.log) and
  [200-config](../build/matrix/stream-milestone.log) samples matched 60
  and 2,200 compressed streams byte for byte. All 720 and 26,400
  decompressions passed across the four producer and consumer pairs.
* [Coverage](../build/coverage/tmpow7b3a8h/lines.txt) reached 1717/1757 core
  lines and 555/586 core branches. Only the panic handler's unsafe abort
  in ffi/src/lib.rs was unexecuted. No API path should panic.
* [Callback decoding](../build/bench-02zm8b49/summary.json) across 44
  workloads measured 0.95252× runtime and at most 0.99020× peak RSS.
* [Other implemented workloads](../build/bench-1xzj1ymb/summary.json)
  measured 0.61344× runtime and at most 1.00000× peak RSS across 99 cases.

The four uncompress APIs matched 5,548,218 bytes of trace and output
including truncation, unused input, null and short destinations, and
capacities above UINT_MAX. [44 one-shot workloads](../build/bench-njrazh2v/summary.json)
measured 0.60000× runtime and at most 0.98941× peak RSS.

Deflate lifecycle, dictionaries, copies and allocation failures match
the pinned reference. The block encoder uses ten-bit heap indices for
large alphabets. Fixed code generation accounts for 18 uncovered lines
because it runs at compile time.

Streaming compression matched 19,534,657 bytes of output and call traces,
including one-byte writes, flushes, copies and split gzip headers.
Initializing the pending buffer prefix on demand reduced the slowest
runtime ratio from 1.6300× to 1.1140×. The [44 compression workloads](../build/bench-j8f95bjk/summary.json)
measured 0.87268× runtime and at most 1.04203× peak RSS.

Next implement deflatePrime and deflateParams, then one-shot compression.
Gzip file I/O, the full matrix, extended fuzzing, full benchmarks and
final acceptance are pending while APIs remain incomplete. No known blockers.
