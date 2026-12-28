#!/bin/sh
# Checks that the crate as crates.io would see it compiles.
#
#   scripts/check-publishable.sh
#
# The published crate resolves Blitz from crates.io: a path dependency is not
# published, and the workspace's [patch.crates-io] does not travel with the
# crate. This repository patches Blitz for the quirks-mode rules, so a build
# inside the workspace proves nothing about the published crate, because it
# builds against the patched copy in third_party/. This script builds the
# crate from outside the workspace, where the patch does not apply, so Blitz
# comes from the registry and the build is the one a crates.io user gets.
#
# The features it builds are every feature the crate has except the two that
# need a patched dependency: quirks-mode needs the patched Blitz, and
# chrome-font-metrics needs the patched Parley engine. Both are off by default
# for exactly that reason (see crates/sparklemotion/Cargo.toml), so the published
# crate compiles and lays every document out by the CSS rules alone.
#
# It is a shell script because it has to work in the release workflow before
# anything is uploaded, and there the crate cannot be packaged yet: the macro
# crate it depends on is not on crates.io until the publish job uploads it.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
crate="$root/crates/sparklemotion"
work="${TMPDIR:-/tmp}/sparklemotion-publishable"

if [ ! -f "$crate/Cargo.toml" ]; then
    echo "check-publishable: $crate is missing; run this from a checkout of the repository" >&2
    exit 1
fi

# Every feature the crate has, except the ones that are off by default and the
# two that need a patched dependency.
features=$(sed -n '/^\[features\]/,/^\[/p' "$crate/Cargo.toml" \
    | sed -n 's/^\([a-z0-9-]*\) = \[.*/\1/p' \
    | grep -v -e '^default$' -e '^quirks-mode$' -e '^chrome-font-metrics$' \
    | sed 's/.*/"&"/' \
    | paste -sd, -)

if [ -z "$features" ]; then
    echo "check-publishable: no features to check" >&2
    exit 1
fi

rm -rf "$work"
mkdir -p "$work/src"
cat > "$work/Cargo.toml" <<EOF
[package]
name = "sparklemotion-publishable-check"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
sparklemotion = { path = "$crate", default-features = false, features = [$features] }

# The check crate does not call into the library, and the unused-dependency lint
# says so on every run.
[lints.cargo]
unused_dependencies = "allow"
EOF
echo 'fn main() {}' > "$work/src/main.rs"
# The lockfile of the repository, so the check builds the versions the
# repository pins rather than the newest ones the index offers.
cp "$root/Cargo.lock" "$work/Cargo.lock"

# Resolve, then read the source Blitz came from. The patch does not reach this
# build, but the check says so rather than assuming it.
(cd "$work" && cargo metadata --format-version 1 --quiet > /dev/null)
source=$(sed -n '/^name = "blitz-dom"$/,/^$/p' "$work/Cargo.lock" \
    | sed -n 's/^source = "\(.*\)"$/\1/p')
case "$source" in
    registry+*) ;;
    *)
        echo "check-publishable: blitz-dom resolved from '$source', not from crates.io" >&2
        exit 1
        ;;
esac

echo "check-publishable: building with features: $features"
(cd "$work" && cargo check --quiet)

echo "check-publishable: the crate compiles against crates.io's Blitz"
rm -rf "$work"
