#!/bin/sh
# Build the pinned source archive independently of the working tree.
set -eu
cd "$(dirname "$0")/.."
revision=$(cat bench/reference.rev)
out=build/reference
mkdir -p "$out"
work=$(mktemp -d "$out/build.XXXXXXXX")
echo "Building reference in $work (see build.log)"
git archive --format=tar -o "$work/source.tar" "$revision"
tar -xf "$work/source.tar" -C "$work"
unlink "$work/source.tar"
(
    cd "$work"
    export CC=gcc CFLAGS=-O3
    ./configure --shared
    make -j4
    make test test64 infcover
    ./infcover
    printf '%s\n' "$revision" > REVISION
    gcc --version > compiler.txt
    readelf -dW -sW -V libz.so.1 > abi.txt
    sha256sum libz.so.1 > library.sha256
) > "$work/build.log" 2>&1
ln -sfnT "$(basename "$work")" "$out/current"
printf 'Reference and test log: %s/build.log\n' "$work"
