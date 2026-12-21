#!/bin/sh
# Builds every example, including the ones behind the `document` feature.
#
#   scripts/build-examples.sh
#
# The examples that lay a document out need the `document` feature, which is
# off by default: the published crate resolves Blitz from crates.io, and the
# quirks-mode rules are a patch to Blitz that crates.io does not carry (see
# crates/sparklemotion/Cargo.toml). Cargo skips an example whose required
# features are off, and it leaves the binary it built earlier in place, so a
# program built from an older tree keeps running and looks like the one the
# current tree would build.
#
# This script builds the examples the way they are meant to be built: from the
# workspace, where the conformance crate turns the `document` feature on, and
# with every feature, so nothing is skipped. It removes the example binaries
# first, so a missing binary means it was not built rather than that it is out
# of date. It is a shell script because it has to work the same way as the
# other scripts in this directory.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

for profile in release debug; do
    dir="target/$profile/examples"
    if [ -d "$dir" ]; then
        echo "build-examples: removing the old binaries in $dir"
        rm -f "$dir"/*
    fi
done

echo "build-examples: building every example"
cargo build --release --workspace --all-features --examples

echo
echo "build-examples: the examples are in target/release/examples:"
ls -1 target/release/examples | grep -v '\.d$'
