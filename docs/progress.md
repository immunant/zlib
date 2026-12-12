# zlib rewrite status

C reference `ahomescu/agent_prompt_v1` pinned at
`8a9077c7d85fc1cecea70f857829a66f3111c57f` (1.3.2.1-motley).
Test on Linux x86-64 only. Other targets require portability review and
remain unverified.

Built the isolated C reference. Static, shared, 64-bit and infcover tests
passed ([log](../build/reference/current/build.log)). Five [benchmark
harness](../bench/README.md) tests passed. The [baseline](../bench/baseline/)
and [repeat](../build/bench-2s0xw3aw/summary.json) covered 132 workloads
each. Latest C vs C runtime was 0.99893× (95% CI 0.99878–0.99906×) and
worst peak RSS 1.02862×. Use 32 pairs to balance the observed run-order
effect. Both controls met the noise requirement.

[Matrix](../zlib-cross-matrix/README.md) checks loaded libraries and
compressed bytes and supports incomplete codecs. Four harness regression
tests passed. C-only controls passed the [20-config](../build/matrix/commit.log)
and [200-config](../build/matrix/milestone.log) tiers, including 2,200 byte
comparisons and 26,400 decompressions in the latter.

Next create the Cargo workspace, stage the first Linux library and
differentially verify ABI utilities and checksums. No Rust code yet.
All Rust coverage, ABI, differential tests and benchmarks are pending
until their APIs exist. No known blockers.
