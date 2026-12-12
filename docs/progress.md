# zlib rewrite status

The C reference is `ahomescu/agent_prompt_v1` pinned at
`8a9077c7d85fc1cecea70f857829a66f3111c57f` (1.3.2.1-motley).
[Linux x86-64 acceptance](../rust/ACCEPTANCE.md) passed the measurable
[requirements](prompt.md). See the limitations below. Other targets
remain unverified. No further acceptance runs are pending.

The [Rust workspace](../rust/README.md) implements the codecs, checksums,
streaming, one-shot calls, callback decoding and gzip files. The safe core
forbids unsafe code. The FFI layer owns the C boundary and a small C shim
handles variadic calls. Native staging covers Linux, macOS and Windows.
Only Linux x86-64 was built and tested. Use the staged
[libz.so.1](../build/rust/x86_64-unknown-linux-gnu/release/libz.so.1)
or run `python3 rust/stage.py` to rebuild.

* All 17 Rust tests, Clippy, 13 Python tests and [original tests](../build/final-c.log)
  passed. [64 differential seeds](../build/final-fuzz.log) matched.
  All 93 reference exports matched symbol versions. The original shared
  clients ran against both libraries without relinking.
* [Commit](../build/matrix/final-commit.log), [milestone](../build/matrix/final-milestone.log)
  and [full matrix](../build/matrix/final-full.log) passed. The full run
  compared 39,600 compressed pairs and passed 475,200 decompressions.
* [Coverage](../build/coverage/tmpqsz_wxou/lines.txt) reached 97.80% of
  core lines, 95.22% of branches and all 95 Linux public functions.
  All nine known regression groups and [167 applicable unsafe blocks](../build/coverage/tmpqsz_wxou/unsafe.txt)
  ran. Only panic abort and Windows gzopen_w were excluded.
* [328 workloads](../bench/candidate/summary.json) averaged 0.74656× C
  runtime, with peak RSS at most 1.05694×. The 132 default cases averaged
  0.70724×. Individual cases took up to 1.64152×. Both private benchmarks
  passed. The [harness](../bench/README.md) uses 32 pairs to balance order
  after two successful C-only noise controls.

The reference disables gzprintf and gzvprintf. Both are tested against
equivalent explicit writes. Direct differential timing and return-code
comparison are unavailable for these symbols. Rust zero-fills seek gaps
where the reference exposes uninitialized memory. A stalled direct write
snapshots pending input for a later flush, which can require extra storage.
Both behaviors have regression tests. For future changes start with the
[reproduction commands](../rust/ACCEPTANCE.md#reproduction).
