# Reproducing the Linux x86-64 benchmark

Run these commands from the repository root with GCC, GNU make, binutils,
Git, Python 3.11+ and NumPy installed. Initialize the Canterbury submodule
first. Keep CPU 10 and its SMT sibling idle during measurements.

```sh
python3 bench/run.py
python3 bench/run.py --candidate build/rust/x86_64-unknown-linux-gnu/release/libz.so.1
```

The first command runs the optimized reference against itself. Either command
builds it if needed. To rebuild explicitly, run `sh bench/reference.sh`.
This extracts the commit in [reference.rev](reference.rev) (the resolved
`ahomescu/agent_prompt_v1`), compiles the original library and runs its
static, shared, 64-bit and infcover tests before pointing
`build/reference/current` at the new build. See its `build.log` and `abi.txt`.

Use `--ops adler32 crc32` or another subset of `deflate inflate gzwrite
gzread adler32 crc32` for incremental testing. Missing symbols fail the run.
The worker loads one absolute path and checks the device and inode supplying
each symbol. A staged candidate's adjacent `build-info.json` should record
compiler versions, flags and the library's `sha256`. Run the harness tests
with `python3 -B -m unittest discover -s bench`.

## Workloads and measurements

Each of the 11 verified Canterbury files supplies 12 independent cases.
Use 32 KiB input and output chunks. Time zlib streams from initialization
through cleanup at levels 0, 1, 6 and 9, window bits 15, memory level 8,
default strategy and no intermediate flush. Both decompressors read the
same reference output. Measure Adler-32 and CRC-32 over the whole file in
chunks. Exercise gzip level 6 with gzdopen, gzbuffer, gzread or gzwrite
and gzclose on a Linux memory-backed file. This includes descriptor and
buffer management while avoiding storage variability. Verify the last
output of every batch byte for byte outside the timer.

Use a fresh worker per implementation and case on one logical CPU. Each
worker runs three warm-ups and 32 timed batches using CLOCK_MONOTONIC_RAW,
alternating pair order. Calibration showed that 31 pairs left one extra
warm-cache measurement on one side, so use 16 complete AB/BA blocks.
Both workers use the same frozen batch counts in
[settings.json](settings.json). Only use `--calibrate` to establish a new
C-only baseline. It estimates counts targeting 10 ms per batch with a
minimum of one operation and only saves settings after validation.

For each workload, divide the candidate median batch time by the reference
median. Give every workload equal weight in the geometric mean. Estimate
its 95% confidence interval by resampling AB/BA blocks within each
workload 10,000 times with replacement (seed 1) and taking the 2.5th and
97.5th percentiles. The full C-only interval must fit inside 0.99–1.01×.
The runtime limit for a candidate is strictly below 1.02×.

Measure worker peak resident memory from Linux VmHWM in KiB after timing,
including harness buffers. Each candidate/reference ratio must be below
1.10×. Separately run each streaming codec with custom allocators to
measure peak live requested bytes and check for leaks. Checksums and the
gzip file API have no allocator callback parameter.

Each run prints its directory under `build/`. Keep `metadata.json`,
`raw.jsonl` and `summary.json` together. Arrays in the raw data give
the reference first, then the comparison worker. Elapsed times are batch
nanoseconds. Divide by the batch count for per-operation times.

The supplemental `--ops inflate-init` benchmark measures a complete
inflateInit2, inflateReset, inflateEnd sequence without consuming input.
Use 320,000 sequences per batch for each window setting from 8 through
15, plus -15, 31 and 47. Run it separately from the 132 corpus workloads
so the baseline keeps the same weighting. It uses the same paired timing,
RSS and allocation checks as the streaming benchmarks.

Use the supplemental `--ops inflate-dict` to exercise window management.
Each batch runs 6,000 raw inflate initializations, installing a corpus file
as the dictionary, copying the stream, extracting history from the copy
and ending both streams. Compare the extracted bytes with C for each file.

After `python3 rust/stage.py`, run `python3 -B bench/tables.py` for a
private Huffman table comparison on Linux x86-64. Separate executables
link the pinned inftrees.o and the staged build's Rust core respectively.
The test bridge stays outside the shared library. Compare status, width
and every used entry for 3,861 fixed, dynamic and malformed cases before
timing 12 passes per batch with the usual paired settings. Each builder
uses caller-provided storage. See the printed directory for input, output,
metadata and result.json. This microbenchmark does not measure decoding.

The supplemental `--ops inflate-sync` appends a full-flush marker to
each corpus file and scans 32 KiB chunks until the first marker. Compare
the consumed byte count at recovery. The batch count is 8 MiB divided
by the original file length, rounded up. Files with embedded markers
can finish earlier.

Use `--ops inflate-back` for the raw callback decoder. The pinned C
compressor prepares separate raw streams at levels 0, 1, 6 and 9. The
worker provides 32 KiB input chunks and a caller-owned 32 KiB window,
collects every output callback and compares the result with the corpus
file. Each workload reuses the batch count of the corresponding inflate
case. The caller's window contributes to RSS but is outside zalloc.

The supplemental `--ops uncompress` cycles through uncompress, uncompress2,
uncompress_z and uncompress2_z with an exact-size destination. Use the same
pinned zlib streams as inflate, rounding each batch up to a multiple of four
to give every API the same weight. All four use internal allocation with
no caller-supplied allocator.

The supplemental `--ops deflate-init` exercises the encoder lifecycle
at memory levels 1 through 9, cycling through raw, zlib and gzip wrappers.
The worker checks bounds, pending bits, tuning, header registration and
both reset operations, then ends the stream. Batch counts in run.py come
from C calibration on this machine, targeting 10 ms per memory level.

The supplemental `--ops deflate-dict` initializes a zlib encoder at
level 6, sets the corpus file as a dictionary, copies the encoder,
retrieves the dictionary from the copy and releases both streams.
Compare the resulting bytes and measure 80 sequences in each batch.

After staging, run `python3 -B bench/blocks.py` to compare the Rust block
encoder with the pinned trees.o on Linux x86-64. Test 513 deterministic
token streams including skewed frequencies, empty blocks, fixed strategy,
literal-only stored blocks and length/distance pairs. Compare pending
bytes, residual bits, final bit count and data type before timing 12 passes
per batch using the same protocol as tables.py. Both encoders use
preallocated storage. This test excludes match search and stream framing.

The supplemental `--ops deflate-params` primes a raw stream with 11 bits,
then processes four quarters of each file at levels 1, 6 (filtered), 0
and 6. The worker supplies up to 32 KiB of input per call and enough
output space for each parameter change. It checks the complete output
and uses each file's level 6 deflate batch count.

Use `--ops compress` to benchmark the one-shot compressor at levels
0, 1, 6 and 9. Each batch cycles through compress2 and compress2_z,
plus compress and compress_z at level 6. Round the corresponding deflate
batch count up to a complete cycle. These APIs use internal allocation.
