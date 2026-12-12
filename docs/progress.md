# zlib rewrite status

C reference `ahomescu/agent_prompt_v1` is pinned at
`8a9077c7d85fc1cecea70f857829a66f3111c57f` (1.3.2.1-motley).
Only Linux x86-64 is tested. Other platforms remain unverified.

The [acceptance report](../rust/ACCEPTANCE.md) describes the pre-refactor
baseline at 590f4f66. Runtime was 0.74656× C, maximum RSS 1.05694×,
core coverage 97.80% lines and 95.22% branches. All applicable APIs,
unsafe blocks and known regressions ran. Preserve zero-filled gzip gaps
and stalled-write snapshots. The reference lacks formatted gzip exports.

The [boundary inventory](../rust/ARCHITECTURE.md) tracks the required
separation. Core remains no_std. Moved the public gzip cursor to FFI
and added architecture checks to the ABI suite. Rust, Clippy, Python,
original clients, differential seed 1 and the 20-configuration matrix
passed (build/refactor1.log). gzread measured 0.84656× runtime and
1.00881× maximum RSS (build/refactor1-bench.log).

Shared status and encoder buffer requests now live in core. The failure
test verifies all four attempts and reverse cleanup. Commit checks passed
(build/refactor2.log), deflate-init runtime 0.83839× and RSS 1.00178×.
Core drives deflate framing, flushes, pending output and compression.
A safe in-memory test finishes with one byte per call. Commit and
milestone matrices and two differential seeds passed. 110 workloads
averaged 0.85312× with RSS at most 1.04371× (build/refactor3*.log).

Safe inflate drives in-place decoding, history updates, sync and callback
scheduling. A simulated callback rejects the last partial window.
Commit and milestone matrices, ABI checks and three seeds passed.
143 benchmarks averaged 0.66763× runtime with maximum RSS 1.00996×
(build/refactor4*.log).

The shared safe one-shot loop handles chunking, finishing, errors and
lengths. Gzip and one-shot adapters bypass exported codec functions.
Commit and milestone matrices and three seeds passed. 88 one-shot cases
averaged 0.71927× runtime with maximum RSS 1.05540× (build/refactor5*.log).

Gzip uses safe state, offsets and device, memory and codec traits.
Simulated files cover failed allocations, stalled output, pushback,
seeking and transparent reads. Four seeds and both sampled matrices
passed (build/refactor6*.log). The 22 gzip cases averaged 0.89968×
runtime with RSS up to 1.04422×. Preliminary expanded coverage measured
97.01% lines and 91.38% branches.

The boundary audit covers all native adapters. Core owns setup,
rollback and codec control. Aliases share private adapters. The new
scanner tests pass. The revised build passed both sampled matrices,
27 Rust tests and 64 differential seeds. Coverage reached 97.14%
lines, 91.38% branches, 95/95 APIs and 182/182 applicable unsafe blocks.
The full matrix passed with 39,600 identical pairs and all 475,200
decompressions (build/boundary-*.log). The main release matched the
tested library byte for byte. All 328 workloads averaged 0.75218× C,
with peak RSS at most 1.04737×. Table and block tests also passed.
The runtime ratio rose 0.75% from baseline. Paired checks show a
slowdown in Adler-32 despite an identical compiled checksum body.
Paired-column Adler-32 now limits chunks to 2,048 bytes to fit
two columns into 16 bits. Its 28 Rust tests, 64 seeds and full matrix
passed. Lines reached 97.15% and branches 91.38%. All four archived
subsystem builds passed the remaining workloads. The revised 328-case
run measured 0.72126× C runtime and at most 1.08732× C RSS. Next
finish the direct Rust comparison and publish acceptance data.
