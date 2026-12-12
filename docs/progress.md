# zlib rewrite status

C reference `ahomescu/agent_prompt_v1` pinned at
`8a9077c7d85fc1cecea70f857829a66f3111c57f` (1.3.2.1-motley).
Follow [prompt](prompt.md). Test on Linux x86-64 only. Other targets
require portability review and remain unverified.

The [benchmark harness](../bench/README.md) uses 32 paired measurements
to balance the observed run-order effect. Two C-only controls met the noise
target ([baseline](../bench/baseline/), [repeat](../build/bench-2s0xw3aw/summary.json)).
The [matrix](../zlib-cross-matrix/README.md) checks actual library identity
and compressed bytes and supports partial codecs.

The [Rust workspace](../rust/README.md) stages a partial Linux shared
library. Version, flags, errors, Adler-32 and CRC-32 are complete. Rust
uses five interleaved 32-bit CRC words for performance. Preserve the
33-bit Adler combination result for noncanonical seeds on LP64.

Checksum milestone passed.
* Six Rust tests and Clippy passed. 15/93 function exports verified against
  the ABI and exercised by an unchanged reference-linked client. All
  24,874 trace lines matched, including 4,096 deterministic fuzz cases.
* [Coverage](../build/coverage/tmpvfe23ijb/lines.txt) reached 154/154 core
  lines, 36/36 core branches and all five unsafe blocks. FFI misses are
  unused size encodings and an input larger than isize::MAX.
* [Benchmarks](../build/bench-11ui8rha/summary.json) covered 22 workloads.
  Runtime was 0.49748× (Adler 0.26057×, CRC 0.94978×), peak RSS at most
  1.02551×. These are partial results.
* [Original C tests](../build/matrix/c-tests.log) including infcover passed.
  [20](../build/matrix/checksums-commit.log) and
  [200](../build/matrix/checksums-milestone.log) configuration controls
  passed with 60 and 2,200 byte comparisons, respectively. Both were C-only.

Inflate lifecycle support brings the verified ABI to 28/93 exports.
C assertions confirmed z_stream and gz_header size, alignment and field
offsets. Seven Rust tests, Clippy, six benchmark tests, original C tests
and the C-only 20-config control passed. All 1,901 lifecycle trace lines
matched, including allocation failure and cleanup for invalid settings.
[Init/reset/end](../build/bench-za1g_0yx/summary.json) measured 0.99078×
runtime and at most 1.06206× peak RSS across 11 window settings.
[Current coverage](../build/coverage/tmpqxmoe4k2/lines.txt) reached 202/204
core lines and 48/48 core branches. The resize free in
rust/ffi/src/inflate.rs (configure) cannot run until a window exists.

Next add inflate dictionary, history and copy support. Test each allocation
failure and cover window release on resize. Inflate decoding, deflate,
one-shot APIs, gzip, malformed-stream comparisons, full coverage, performance
and final acceptance remain pending. No known blockers.
