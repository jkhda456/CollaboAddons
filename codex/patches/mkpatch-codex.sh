#!/usr/bin/env bash
# Write the changes made to files of the exported source (build/src/codex-rs/...) as
# patches/codex/<name>.patch, against the clone at build.sh's CODEX_REV.
#
#   patches/mkpatch-codex.sh NNNN-what codex-rs/http-client/Cargo.toml codex-rs/http-client/src/x.rs ...
#
# Each file belongs to one patch: a later patch touching it again would repeat the earlier one's
# changes. New files (absent at CODEX_REV) are written as additions.
set -euo pipefail
P="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
A="$(dirname "$P")"
ROOT="$(cd "$A/../.." && pwd)"
CODEX_SRC="${CODEX_SRC:-$ROOT/../org/codex}"
REV="$(sed -n 's/^CODEX_REV=//p' "$A/build.sh")"
name="$1"; shift
out="$P/codex/$name.patch"
: > "$out"
for file in "$@"; do
  file="${file#./}"
  [[ -e "$A/build/src/$file" ]] || { echo "no build/src/$file" >&2; exit 1; }
  if git -C "$CODEX_SRC" cat-file -e "$REV:$file" 2>/dev/null; then
    git -C "$CODEX_SRC" show "$REV:$file" > "$A/build/.pristine"
    diff -u --label "a/$file" --label "b/$file" "$A/build/.pristine" "$A/build/src/$file" >> "$out" || true
  else
    diff -u --label /dev/null --label "b/$file" /dev/null "$A/build/src/$file" >> "$out" || true
  fi
done
rm -f "$A/build/.pristine"
[[ -s "$out" ]] || { rm -f "$out"; echo "$name: no changes"; exit 0; }
echo "$name: $(grep -c '^[-+][^-+]' "$out") changed lines -> patches/codex/$name.patch"
