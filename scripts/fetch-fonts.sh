#!/bin/sh
# Copies Inter-Regular.ttf into crates/sparklemotion/examples/assets/ from the
# cosmic-text crate in the local cargo registry. Fonts are gitignored by repo
# policy, so a fresh clone runs this once. Safe to run again.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
dest_dir="$root/crates/sparklemotion/examples/assets"
dest="$dest_dir/Inter-Regular.ttf"

if [ ! -f "$dest_dir/Inter-LICENSE" ]; then
    echo "fetch-fonts: $dest_dir/Inter-LICENSE is missing; the SIL OFL licence must stay with the font" >&2
    exit 1
fi

if [ -s "$dest" ]; then
    echo "fetch-fonts: already present at $dest"
    exit 0
fi

registry="${CARGO_HOME:-$HOME/.cargo}/registry/src"

find_source() {
    for dir in "$registry"/*/cosmic-text-*/; do
        [ -d "$dir" ] || continue
        found=$(find "$dir" -name 'Inter-Regular.ttf' -type f 2>/dev/null | head -n 1)
        if [ -n "$found" ]; then
            printf '%s\n' "$found"
            return 0
        fi
    done
    return 1
}

if ! src=$(find_source); then
    echo "fetch-fonts: cosmic-text not in the cargo registry; running cargo fetch" >&2
    (cd "$root" && cargo fetch) >&2 || true
    if ! src=$(find_source); then
        echo "fetch-fonts: no Inter-Regular.ttf found under $registry/*/cosmic-text-*/" >&2
        echo "fetch-fonts: run 'cargo fetch' in $root, or download Inter from https://rsms.me/inter/ and place Inter-Regular.ttf at $dest" >&2
        exit 1
    fi
fi

mkdir -p "$dest_dir"
cp "$src" "$dest"
echo "fetch-fonts: copied $src"
echo "fetch-fonts: wrote $dest"
