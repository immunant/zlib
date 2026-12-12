# zlib rewrite status

C reference `ahomescu/agent_prompt_v1` pinned at
`8a9077c7d85fc1cecea70f857829a66f3111c57f` (1.3.2.1-motley).
Follow [prompt](prompt.md). Test on Linux x86-64 only. Other targets
require portability review and remain unverified.

The [benchmark harness](../bench/README.md) uses 32 paired measurements
to balance the observed run-order effect. Two C-only controls met the noise
target ([baseline](../bench/baseline/), [repeat](../build/bench-2s0xw3aw/summary.json)).
The [matrix](../zlib-cross-matrix/README.md) verifies actual library identity.

The [Rust workspace](../rust/README.md) implements checksums, streaming
and one-shot compression and decompression, callback decoding and gzip
files. Core algorithms forbid unsafe Rust. Only the variadic interface
requires a C shim. The pinned library omits gzprintf and gzvprintf even
though the header declares both. Compare against explicit writes since
direct differential testing and timing of these two symbols are unavailable.
Rust zero-fills seek gaps where C leaks uninitialized bytes and discards
unaccepted caller buffers on stalled writes. See the Rust README.

Linux x86-64 packaging checks
* Seventeen Rust tests, Clippy, seven benchmark tests and [C tests](../build/acceptance-c.log)
  including infcover passed. The [ABI and differential checks](../build/acceptance-fuzz.log)
  exercised all 93 reference exports and both formatted functions. The
  original shared example and minigzip binaries ran without relinking.
  64 seeds covered streaming, one-shot calls and malformed input.
  Allocation failures, copies and cleanup matched the reference.
* The [20-config](../build/matrix/acceptance-commit.log) and
  [200-config](../build/matrix/gzip-milestone.log) samples matched 60
  and 2,200 compressed streams byte for byte. All 720 and 26,400
  decompressions passed across the four producer and consumer pairs.
* [Coverage](../build/coverage/tmpj1ppdgak/lines.txt) reached 1778/1818 core
  lines and 558/586 core branches. [All 166 applicable unsafe blocks](../build/coverage/tmpj1ppdgak/unsafe.txt)
  ran. Only the unreachable panic abort and Windows gzopen_w were excluded.
* [328 workloads](../build/bench-f_hlwnev/summary.json) averaged 0.74978× C
  runtime and at most 1.05233× RSS. The 132 default cases averaged
  0.71150×. Individual ratios reached 1.82054× for xargs.1 inflateBack
  at level zero. [Tables](../build/gzip-tables.log) measured 0.92790×
  runtime and 1.05510× RSS, [blocks](../build/gzip-blocks.log) 0.75426×
  and 1.03850×.

Native staging now selects ELF, Mach-O or Windows DLL link settings.
Two Linux command-generation tests verified the planned names, versions
and exports. The Linux library digest stayed identical to the benchmark
build (34112908e00cd3c8 prefix). All other platforms remain unverified.

The unsampled matrix is running. A new stalled direct write regression
showed that C retries the unconsumed suffix during flush. Next retain
a private snapshot in Rust, verify the regression, then rerun acceptance
and benchmarks against that build. No external blockers.
