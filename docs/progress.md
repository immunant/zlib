# zlib rewrite status

Linux x86-64 acceptance is complete. Other platforms remain unverified.
The C reference is 1.3.2.1-motley at
`8a9077c7d85fc1cecea70f857829a66f3111c57f` on
`ahomescu/agent_prompt_v1`. The pre-refactor Rust baseline is 590f4f66.
The [acceptance report](../rust/ACCEPTANCE.md) gives reproduction
commands, library identities, exceptions and performance comparisons.

The internal no_std core forbids unsafe code. It owns codec lifecycles,
allocation and rollback plans, deflate and inflate processing, callback
scheduling, one-shot sessions and gzip file policy. Safe tests exercise
bounded buffers, failed allocations, callbacks and simulated files.
The [boundary audit](../rust/ARCHITECTURE.md) covers C layout and
pointer access, native resources, result publication and the variadic
shim. The public C API is the only supported interface. Gzip retains
zero-filled seek gaps and snapshots pending data after stalled writes.

The release from b57bbcca passed 28 Rust tests, 17 Python tests,
formatting, Clippy, architecture checks, original clients, ABI checks,
64 differential seeds and both sampled matrices. All 39,600 compressed
pairs matched and all 475,200 decompressions passed. Core coverage
reached 97.15% of lines and 91.38% of branches. All 95 applicable APIs,
182 applicable unsafe blocks and nine regression groups ran. The pinned
binary lacks the two formatted gzip symbols. Equivalent writes cover
these functions without direct reference timings.

Across [328 workloads](../bench/candidate/summary.json) runtime was
0.72126× C and maximum RSS 1.08731× C. Pairing bounded Adler column
sums recovered a measured slowdown. The final build took 3.30% less
time overall in a direct comparison with the earlier Rust library.
Inflate initialization remained about 2% slower. All allocator peaks
matched C. Table and block benchmarks also passed.

Local evidence is in build/paired-*.log, build/acceptance-commit.log,
build/boundary-milestone-bench.log and build/coverage/tmp89d0w2ko.
No required Linux checks or implementation tasks remain. For future
changes, rerun the commit checks and affected benchmarks before commit.
