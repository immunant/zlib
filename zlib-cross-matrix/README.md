# zlib cross-matrix tests

From the project root, build the pinned C reference with `sh bench/reference.sh`
or use the existing [benchmark build](../bench/README.md). The Linux Makefile
builds the drivers under `build/matrix/`. Both use the pinned reference
headers. The reference links to `build/reference/current/libz.so.1`. Stage
the Rust library at `build/rust/x86_64-unknown-linux-gnu/release/libz.so.1`
before requesting Rust tests. Each invocation checks the loaded library
for every zlib function used, including dictionary operations.

```sh
# Before either codec exists
make -C zlib-cross-matrix commit MODE=c-only
# When only inflate is implemented (use MODE=deflate for compression only)
make -C zlib-cross-matrix commit MODE=inflate
# When both codecs are available
make -C zlib-cross-matrix commit
make -C zlib-cross-matrix milestone
make -C zlib-cross-matrix full
```

Use `JOBS=1` for sequential execution. By default 12 workers divide the
selected configurations after sampling. Each worker uses the same dictionary.

The commit tier uses 20 configurations with seed 1 on alice29.txt, fields.c
and ptt5. The milestone tier uses 200 configurations with seed 1 on all 11
Canterbury inputs. Full testing runs 3,600 configurations per file per
implementation. Both consumers decompress each stream with each of the
three buffer configurations. A compressed byte mismatch fails even if
every decompression succeeds. C-only runs repeat the reference as a control
and do not provide Rust results.

Failure directories in `build/matrix/failures/` contain the source, JSON
configuration, preset dictionary when used and available outputs. On byte
mismatch, compare `reference.bin` with `compressed`. Run the harness
regression tests with `python3 zlib-cross-matrix/test_matrix.py`.

For custom dimensions after building both drivers, run e.g.

```sh
python3 zlib-cross-matrix/cross-zlib-matrix.py \
  zlib-cross-matrix/canterbury-corpus/canterbury \
  --reference-driver build/matrix/zlib-reference \
  --target-driver build/matrix/zlib-rust-both \
  --levels 0,1,6,9 --strategies default,fixed --mem-levels 1,8,9 \
  --formats raw,zlib,gzip --sample-configs 500 --seed 42 \
  --keep-failures build/matrix/failures
```

A nonrecursive run on a directory with a SHA1SUM manifest verifies the
listed files and uses only those files. Use `--help` for more options.
