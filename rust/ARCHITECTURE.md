# Rust boundary audit

Run `python3 rust/architecture.py` from the repository root. The check also
runs before the ABI clients. It inspects Cargo's dependency graph and
scans source for forbidden boundary constructs. Review is still needed
for aliases, macro expansion, and the purpose of individual branches.
Counts include comments and blank lines in src/**/*.rs except tests.rs.

At 590f4f66 core had 2,630 lines and zero unsafe blocks. FFI had 3,949
lines and 169 unsafe blocks. Core implemented checksum arithmetic, match
finding, tree coding, decoding, window history and mode parsing.

| Module | Required foreign operations | Policy to extract at baseline |
| --- | --- | --- |
| lib, stream | symbols, widths, static strings, partial initialization, pointer checks, allocator dispatch | status mapping and allocation plans |
| deflate, history | owner checks, callback storage, initialized prefixes, overlapping copies | lifecycle, dictionaries, bounds, tuning and allocation order |
| deflate/stream | input and output borrows, foreign header fields | pending bytes, wrapper, block selection and flushing |
| inflate | mode discriminant check, window borrows, header publication | reset, dictionaries, decode loop, synchronization and return codes |
| inflate/back | invoke callbacks and publish cursors | input and output scheduling |
| both one_shot modules | lengths and buffer addresses | chunking, codec control and completion |
| gzip, read, write | macro cursor, descriptors, path encoding, errno, memory access and variadic shim | file lifetime, buffering, seek, retry, member and formatting rules |

The public gzip cursor lives in FFI because gzgetc can mutate it between
calls. Core consumes a logical range. Keep target-width integer counters
for modular arithmetic and observable allocator sizes. Release remains
no_std with the existing abort handler and native link.

## After extraction

| Production Rust | Lines before | Lines after | Unsafe blocks before | Unsafe blocks after |
| --- | ---: | ---: | ---: | ---: |
| core | 2,630 | 4,911 | 0 | 0 |
| ffi | 3,949 | 3,055 | 169 | 184 |

The count excludes the C variadic shim. More individually scoped unsafe
blocks are needed where a single operation now spans separate callback
implementations or private adapters shared by multiple exports. The
criterion is which side makes a decision. For example, the encoder
determines every allocation request and the order of rollback. Only
the adapter knows the address of each region or calls zalloc and zfree.

Core forbids unsafe code, has no dependencies and retains no_std. It
uses target-width integers for counters and static CStr messages for
errors. Neither requires foreign stream layouts. The architecture check
walks the locked Cargo graph, checks the crate prohibition, scans core
including tests for pointers, foreign declarations and ABI types, and
checks production code for calls to exported Rust entry points. Run
`python3 -B rust/test_architecture.py` for negative tests. The scanner
is lexical. Aliased imports and generated code need manual review.

## Review of remaining native code

These groups cover the functions in ffi/src and the conditions that
must remain at the interface. Null checks, optional output slots and
translations of safe outcomes into each function's documented C return
type recur across groups. A failed check must return before forming a
reference or accessing an absent field.

* **lib.rs** exports static version and checksum data, encodes platform
  sizes, converts offsets and maps null checksum inputs to the API's
  initial values. The only explicit production Rust loop in FFI splits
  a size_t range into slices no longer than isize::MAX. Each slice goes
  to the core checksum implementation. The release panic handler calls
  the native abort function.
* **stream.rs** checks version and structure size, supplies default
  callbacks for absent slots, and accesses individual initialized fields
  of potentially incomplete streams. It invokes allocators, attaches
  records, publishes resets and exposes bounded dictionary slices.
  Core stream helpers own setup failure, reverse release, status text
  and progress types. Private codec adapters select the matching native
  storage by direction. One-shot sessions translate offsets into caller
  pointers and gzip sessions resolve a region plus offset.
* **deflate.rs** validates owner, status and allocator fields, installs
  callback addresses and publishes reset, header, tuning, pending,
  prime, bound and parameter results. Optional header strings are read
  only if present. It initializes newly borrowed overlay bytes and
  reacquires stream fields after a requested flush. Core Control and
  Driver decide configuration, lifecycle, buffer sizes, bit capacity,
  bounds, parameter changes, framing, flush order and compression.
* **deflate/history.rs and stream.rs** lend initialized history and
  hash storage, copy callback-owned regions including uninitialized
  padding, repair owners, read registered header fields on demand and
  advance caller pointers. Copies allow the overlap required by the
  API. Dictionary selection and pending output belong to core.
* **inflate.rs** checks owner and mode before borrowing state, wires
  reset and copy operations to the owning allocator and exposes the
  optional window when requested. Input and output borrows are limited
  to disjoint ranges for in-place operation. Header events select C
  destinations and publish bounded fields. Prime, validation, mark,
  dictionary, synchronization and decode calls translate arguments and
  publish only the counters and fields selected by the decoder.
* **inflate/back.rs** checks callback and buffer addresses, invokes
  foreign input and output functions and publishes remaining input.
  The safe callback driver requests refills and full or partial window
  writes, handles failures and decides when to stop.
* **Both one_shot.rs adapters** convert length widths, check caller
  addresses and write back lengths. Core one_shot drives the session,
  including chunk limits, finish, error handling and cleanup. Neither
  these calls nor gzip sessions call exported codec symbols.
* **gzip.rs** imports the macro-visible cursor and maps offsets back
  to live allocations. Opening translates parsed options into platform
  flags, handles descriptors and narrow or Windows wide paths, and
  attaches native resources. It converts offsets, publishes error
  strings, and releases the record when directed. Core owns mode
  parsing, opening order, seeks, end-of-file and close decisions.
* **gzip/native.rs** resolves addresses, checks native allocation and
  syscall results, maps thread-local errno, copies or initializes
  memory, and binds codecs to the embedded stream. Core file methods
  own buffer growth, transparent detection, member changes, retries,
  zero-filled gaps and snapshots of stalled writes.
* **gzip/read.rs and write.rs** translate caller ranges, byte and item
  counts and optional handles. Core implements reads, pushback, writes,
  flush, parameter changes and formatting limits. **ffi/printf.c**
  shares a private va_list adapter between the variadic exports. It
  calls vsnprintf only when Rust supplies writable storage and returns
  the native result to Rust for validation and buffering.

The internal interfaces have no public stability guarantee. Safe tests
exercise short output buffers, failed allocations, callback failures,
and simulated file operations without constructing C streams. Native
tests separately check layout, allocation traces and pointer publication.
