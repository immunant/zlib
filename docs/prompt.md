# Goal
Rewrite the core zlib library in safe Rust and deliver a drop-in replacement
that preserves the original library's C ABI.

# Scope and compatibility
* Implement all public APIs declared in `zlib.h` for each target platform.
  Preserve exported symbols, calling conventions, and public data layouts so
  existing C clients can use the replacement without recompilation.
* Run all tests, benchmarks, and final acceptance checks on the current
  Linux x86-64 machine only. No additional machines or runners are required.
* Preserve compatibility with Linux, macOS, and Windows across the x86 and
  ARM families. Review every commit for portability and reject changes that
  would break other targets. Report those targets as unverified.
* Use target-specific C types, layouts, and calling conventions. Account for
  pointer width, endianness, and alignment. Isolate OS-specific code with
  conditional compilation. Provide portable fallbacks for CPU-specific
  optimizations. Preserve Windows APIs and large-file variants.
* Exclude `contrib/`, examples, tests, and platform-specific build
  infrastructure from translation. Preserve compatibility with clients in
  `contrib/` that use the public zlib API.

# Project layout and deliverables
* Put the Cargo workspace in `rust/` with its manifest at `rust/Cargo.toml`.
  Stage release libraries in `build/rust/<target-triple>/release/`.
* Match the C reference's library names and loader metadata for each target.
  On Linux, provide `libz.so.1` and the `libz.so` linker name and match the
  ELF symbol versions and SONAME. On macOS, provide `libz.1.dylib` and
  `libz.dylib` and match the install name and compatibility versions. On
  Windows, provide `zlib1.dll` with `libz.dll.a` for MinGW or `zdll.lib` for MSVC.
* Update `zlib-cross-matrix/Makefile` and its documentation to use the new
  layout, explicit reference headers, and library paths. Verify that a client
  built against the C reference loads and runs with the staged Rust library
  without relinking.

# Before translation
* Build the original C library from Git revision
  `ahomescu/agent_prompt_v1` (`1.3.2.1-motley`) in isolation
  under `build/reference/`. Keep the original source tree intact. Use this
  fixed revision for all correctness tests and benchmarks.
* Create, version-control, and validate the benchmark harness before porting
  any code. Document `python3 bench/run.py` for the C-against-C baseline and
  `python3 bench/run.py --candidate <library>` for the same comparison against
  a specified Rust library. Verify outputs and loaded library identities.
* Use the 11 files in `zlib-cross-matrix/canterbury-corpus/canterbury/SHA1SUM`
  for benchmarks and full-corpus matrix runs. Verify the hashes and exclude
  the manifest itself. Benchmark each file independently using 32 KiB buffers.
  Compress at levels 0, 1, 6, and 9 with default strategy and memory level 8.
  Benchmark decompression of the same reference streams in both builds.
  Include checksum and gzip I/O workloads.
* Pin both runs to the same CPU core. Use three warm-ups followed by
  31 paired measurements per workload, alternating which build runs first.
  Batch operations for stable timing. Calculate the geometric mean of the
  per-workload ratios of median elapsed times.
* Measure peak resident memory in isolated worker processes. Record allocator
  high-water marks separately.
* Run the C reference against itself repeatedly. Require the 95% confidence
  interval for the overall runtime ratio to lie entirely within 0.99–1.01×
  before translation. Reduce noise and increase batch duration or repetitions
  as needed to distinguish 1.00× from 1.02×. Record and reuse the validated
  settings for both builds.
* Save raw measurements, summaries, input hashes, library identities, build
  flags, toolchain versions, and machine details for reproducibility.

# Progress tracking
* Create `docs/progress.md` before translation. Read it at the start of each
  session and refresh it at every milestone and before ending a session.
* Keep it a snapshot of current work. Aim for 500 words or fewer and verify
  after each update that `wc -c < docs/progress.md` reports at most 4096 bytes.
* Keep the pinned C revision, a brief summary of completed work, remaining
  tasks, current decisions and rationale, blockers, and the next concrete step.
  Summarize the latest test, coverage, and benchmark results. Identify
  incomplete functionality, unavailable workloads, and pending checks.
  Explain why they have not run.
* Rewrite entries in place. Remove resolved blockers and superseded details.
  Use Git history for past snapshots. Link to commands, logs, and detailed
  reports elsewhere and consult them only when relevant to the current task.

# Requirements
* Intermediate commits may contain unsafe Rust, including generated code.
  All code must be sound in every commit. Each use of `unsafe` must have a
  `// SAFETY:` comment explaining its safety requirements and how they are
  met, starting in the commit that introduces it.
* In the final implementation, retain unsafe Rust only where strictly required
  for FFI or otherwise unavoidable. Document why each remaining use is
  necessary. To prohibit unsafe code throughout a crate, add
  `#![forbid(unsafe_code)]` at the crate root.
* For the same platform, build configuration, inputs, and sequence of API
  calls, Rust must produce byte-for-byte identical compressed output and match
  all observable behavior of the C reference on every call. This includes
  return values, error messages, bytes consumed and produced, public stream
  state, checksums, callback arguments and ordering, and file I/O effects.
* Compare compressed bytes directly for each tested configuration. Use
  differential tests to compare API behavior after each call, including
  streaming and flush operations.
* Include deterministic allocation-failure tests. Use custom `zalloc` and
  `zfree` callbacks to fail each allocation in turn during compression and
  decompression. Compare return codes, stream state, and cleanup with the C
  reference. Verify that no allocations leak or are freed twice.
* Include malformed-input tests for raw DEFLATE, zlib, and gzip streams.
  Cover truncation, invalid DEFLATE blocks, corrupt wrapper headers, and
  incorrect checksums where applicable. Compare return codes, error messages,
  bytes consumed, partial output, and stream state with the C reference
  after each call.
* Require full test parity with the C reference. Run the repository's tests,
  including `zlib-cross-matrix` on the Canterbury corpus. Build both matrix
  drivers with the reference headers. Link the reference driver explicitly
  to the original C build and the target driver to the Rust build. Verify
  the identity of each loaded library at runtime and reject system zlib.
* Make small commits and test and benchmark each one. Report runtime and
  peak memory as ratios (Rust ÷ fixed C reference), where 1.00× means parity.
* The overall runtime ratio must stay below **1.02×** across all commits.
  For each compression and decompression benchmark, compare median elapsed
  times over repeated runs of optimized builds on the same machine with
  identical inputs and settings. Resolve performance regressions before
  committing.
* The peak memory ratio must stay below **1.10×** for each benchmark.
  Use the same measurement method and benchmark conditions for both builds.
* Implement zlib's core algorithms and functionality in the Rust rewrite,
  including compression, decompression, checksums, and gzip stream handling.
  Do not delegate any of this work to existing implementations, directly or
  through dependencies. A minimal C shim is permitted only if needed for
  variadic ABI interoperability in formatted gzip output. Keep the gzip
  implementation in Rust.
* For supporting tasks, you may use the standard library and highly popular
  community Rust crates (e.g. from https://blessed.rs).
* You may use tools like c2rust or write the Rust code yourself from scratch.
* Keep going until you produce a fully functional and equivalent
  implementation.
* Separate the implementation into a safe core crate and a thin FFI crate.
  The core must enforce `#![forbid(unsafe_code)]`. Use of `no_std` is optional.
  Keep the core independent of C structures, raw pointers, libc and exported
  C functions. Make every subsystem directly testable from safe Rust.
* Put every algorithm, state machine, validation rule, buffering policy and
  operational decision in core. This includes allocation sizes, sequencing
  and cleanup, callbacks, progress, retries, flushes and errors. Use the
  safe codecs directly for one-shot calls and gzip files.
* Limit FFI to ABI conversion, pointer validation, memory access, external
  resource operations, callback invocation and publishing results to C.
  Document why every remaining boundary operation belongs there.
* If the C API provides overrides for OS functionality (custom memory
  allocations or file operations) or any other form of dependency injection, it
  must operate exactly like the C equivalent. Preserve allocation arguments,
  callback order, ownership, and cleanup. Use fixed-size state and borrowed
  storage where necessary to match the reference's memory behavior.

# Incomplete implementations
* During translation, run all correctness, safety, ABI, and performance
  checks applicable to the functionality implemented so far. Exercise each
  available Rust operation against the fixed C reference.
* Only the test harness may use the reference driver to supply missing
  operations. Keep the Rust library independent of C zlib at every commit.
  For example, once Rust inflate is available, decompress C-produced streams
  in Rust even if Rust deflate is still missing.
* Until a Rust codec is available, report matrix runs as C-only controls.
  Then run every available producer and consumer combination at the sampling
  level required by the current test tier. Compare compressed bytes directly
  as soon as Rust compression is available. Once both codecs are available,
  require both implementations to decompress both outputs.
* Apply the runtime and memory thresholds to implemented workloads. Label
  C-only controls separately. Exclude C-only work from Rust performance and
  coverage results. Report partial results as such.
* These allowances end at final acceptance. Every applicable API and
  workload must then run against the complete Rust library.

# Test coverage
Each tier includes the checks from the preceding tier. Update the matrix
runner to retain both compressed outputs, compare them byte for byte, and
cross-decompress them. Fail on any compressed byte difference, even when
both streams decompress correctly. Preserve failing inputs, configurations,
and outputs for regression tests.

## Every commit
* Run all Rust unit and integration tests and applicable original zlib tests.
* Run differential tests for changed behavior, including relevant allocation
  failures and malformed inputs. Add a regression test for every bug fixed.
* Run 20 deterministic cross-matrix configurations on `alice29.txt`,
  `fields.c`, and `ptt5` (`--sample-configs 20 --seed 1`).
* Benchmark runtime and peak memory usage for the affected functionality.

## Every milestone
Treat completion of a subsystem such as checksums, inflate, deflate, or gzip
I/O as a milestone.

* Run the original zlib test suite, including applicable cases from
  `test/infcover.c`. Adapt cases that depend on private C internals to
  exercise the corresponding Rust behavior.
* Run 200 deterministic cross-matrix configurations on the entire Canterbury
  corpus (`--sample-configs 200 --seed 1`).
* Run all applicable allocation-failure and malformed-input tests, the full
  applicable benchmark suite, and differential fuzzing.
* Check ABI compatibility against the C reference, including exported
  symbols, calling conventions, public type sizes, alignments, field offsets,
  and loader metadata.

## Final acceptance
* Verify architectural separation by responsibility. Check dependencies
  and forbidden constructs, audit every FFI branch and loop, and report
  production lines and unsafe blocks before and after the refactor.
* Run the full test suite on Linux x86-64. Run all 3,600 compression
  configurations per implementation on each of the 11 Canterbury files
  without sampling. Compare compressed bytes and cross-decompress both
  outputs with every decompressor buffer configuration.
* Differentially test every public API in `zlib.h` applicable to Linux
  x86-64 and run extended differential fuzzing against the C reference.
* Verify all safety, ABI, runtime, and peak memory requirements.
* Report measured coverage against the following targets.

| Metric | Target |
| --- | ---: |
| Applicable public API functions exercised | 100% |
| Rust core line coverage | ≥95% |
| Rust core branch coverage | ≥90% |
| Applicable unsafe blocks exercised | 100% |
| Known regression cases tested | 100% |

Document and justify any coverage exceptions for unreachable or
platform-specific code. Identify each untested unsafe block individually
and explain why it could not be exercised.
