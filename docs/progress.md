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

Inflate lifecycle, dictionary and copy support bring the verified ABI
to 31/93 exports. C assertions confirmed z_stream and gz_header layouts.
All 2,647 lifecycle trace lines matched including ring wrap, stream copies,
resize and allocation failures. Ten Rust tests, Clippy, six benchmark
tests, [C tests](../build/tables-c.log) and the [C-only 20-config
control](../build/matrix/tables-commit.log) passed.
[Init/reset/end](../build/bench-za1g_0yx/summary.json) measured 0.99078×
runtime and at most 1.06206× peak RSS across 11 window settings.
[Dictionary and copy](../build/bench-5iz14jxp/summary.json) measured
1.00138× runtime and at most 1.07548× peak RSS across 11 files after
matching C copy order and skipping empty transfers.

Fixed and dynamic Huffman tables matched C in 3,861 private test cases
including malformed trees. Precomputing symbol operations brought the
[builder](../build/tables-juw2ol5x/result.json) to 0.93801× runtime and
1.04867× peak RSS. Run python3 -B bench/tables.py after staging.
[Current coverage](../build/coverage/tmpd3o3fixe/lines.txt) reached
362/364 core lines and 90/92 core branches. The unsafe Adler check in
ffi/src/inflate.rs inflateSetDictionary needs a decoded dictionary ID.

Next implement streaming inflate using the tables and history, then wrapper
validation. Deflate, one-shot APIs, gzip, malformed-stream comparisons,
full coverage, performance and final acceptance remain pending because
neither codec is available yet. No known blockers.
