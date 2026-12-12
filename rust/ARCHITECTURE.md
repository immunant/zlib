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
