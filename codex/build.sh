#!/usr/bin/env bash
# The codex add-on: OpenAI's Codex CLI (codex-rs, Rust) for the guest, cross-compiled as a
# wasm32 Linux program and packed as out/codex.cpio (an overlay: /usr/bin/codex).
#
# Stages (each skipped when its output is up to date):
#   src     codex-rs at CODEX_REV, exported from the clone, with patches/codex/*.patch applied;
#           its crates vendored (cargo vendor) with patches/crates/<crate>-<version>.patch
#   std     the guest's Rust std with patches/std/*.patch (fd duplication), in build/rust
#   cross   codex, cross-compiled for wasm32 (Linux, musl) with the guest's Rust toolchain
#   cpio    pack out/codex.cpio, and the crates' licenses
#
# Needs: ./build.sh userspace (musl sysroot, compiler-rt) and the guest's Rust toolchain
# (python/build-rust-toolchain.sh, which this runs; it skips when up to date), and the codex
# clone at ../org/codex (beside CollaboCore). The clone itself is never modified.
#
#   FORCE=src,std,cross,cpio  re-run the named stages
#   JOBS=N                    cargo's -j (default: the number of CPUs)
#   KEEP_GOING=1              cargo --keep-going (see every crate that fails at once)
#   TEST=1                    also run the add-on's own unit tests (codex-collabo) natively
set -euo pipefail

A="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$A/../.." && pwd)"
CODEX_SRC="${CODEX_SRC:-$ROOT/../org/codex}"
CODEX_REV=236be1ad9f6169269bbad436a0eca41d21948680
U="$ROOT/userspace"
R="$ROOT/.tools/rust-wasm"
TARGET=wasm32-unknown-linux-musl
NIGHTLY=nightly-2026-07-22   # as python/build-rust-toolchain.sh
B="$A/build"
OUT="$A/out"
S="$B/src/codex-rs"
V="$B/vendor"
FORCE=",${FORCE:-},"

[[ -f "$U/sysroot/lib/crt1.o" ]] || { echo "missing userspace/sysroot; run: ./build.sh userspace" >&2; exit 1; }
[[ -d "$CODEX_SRC/.git" ]] || { echo "missing the codex clone at $CODEX_SRC (git clone https://github.com/openai/codex)" >&2; exit 1; }
bash "$ROOT/python/build-rust-toolchain.sh"

export RUSTUP_HOME="$ROOT/.tools/rustup" CARGO_HOME="$ROOT/.tools/cargo"
export PATH="$CARGO_HOME/bin:$PATH"
CARGO=(cargo "+$NIGHTLY")
# Build scripts and proc macros are host programs, and this machine's C compiler is clang-19 (no `cc`).
HOST_TRIPLE="$(rustc +"$NIGHTLY" -vV | sed -n 's/^host: //p')"
HOST_ENV="$(echo "$HOST_TRIPLE" | tr a-z- A-Z_)"
export "CARGO_TARGET_${HOST_ENV}_LINKER=clang-19" "CC_${HOST_TRIPLE//-/_}=clang-19" "CXX_${HOST_TRIPLE//-/_}=clang++-19"
export "AR_${HOST_TRIPLE//-/_}=llvm-ar-19"

stage() {
  local name=$1 out=$2; shift 2
  if [[ "$FORCE" == *",$name,"* || ! -e "$out" ]]; then echo "==== stage $name"; return 0; fi
  local src
  for src in "$@"; do
    [[ -e "$src" && "$src" -nt "$out" ]] && { echo "==== stage $name ($(basename "$src") changed)"; return 0; }
  done
  echo "==== stage $name: up to date"; return 1
}
fail() { tail -40 "$1"; echo "FAILED: $2 (log: $1)" >&2; exit 1; }

mkdir -p "$B" "$OUT"

# ── src: the source tree and its vendored crates ────────────────────────────────────────────
# patches/codex/*.patch apply to the exported tree (paths codex-rs/...), patches/crates/*.patch
# inside build/vendor/<crate>-<version>: <crate>-<version>.patch narrows the crate's wasm cfgs
# (made by patches/narrow-wasm-cfg.py), <crate>-<version>@<what>.patch are changes by hand.
# Both trees are made afresh beside the old ones and synced into them by content, so a file that
# came out the same keeps its time and cargo rebuilds only what a change touched.
if stage src "$B/src/.stamp" "$A/build.sh" "$A/patches/codex" "$A/patches/crates" "$A/patches/codex"/*.patch \
     "$A/patches/crates"/*.patch $(find "$A/collabo" -type f -not -path '*/target/*' 2>/dev/null); then
  git -C "$CODEX_SRC" cat-file -e "$CODEX_REV^{commit}" 2>/dev/null \
    || { echo "the codex clone has no commit $CODEX_REV (git -C $CODEX_SRC fetch)" >&2; exit 1; }
  rm -rf "$B/src.new" "$B/vendor.new"; mkdir -p "$B/src.new" "$B/src" "$V"
  # -m: the commit's dates may be ahead of this machine's clock, which would confuse cargo.
  git -C "$CODEX_SRC" archive --format=tar "$CODEX_REV" codex-rs | tar -x -m -C "$B/src.new"
  # The add-on's own crate (the host bridge, the app's settings), as a workspace member.
  rsync -a --exclude target "$A/collabo/" "$B/src.new/codex-rs/collabo/"
  for patch in "$A/patches/codex"/*.patch; do
    [[ -e "$patch" ]] || continue
    patch -p1 --quiet --no-backup-if-mismatch -d "$B/src.new" < "$patch" || { echo "FAILED: $(basename "$patch")" >&2; exit 1; }
  done
  echo "  vendoring crates"
  # Not --locked: the patches drop dependencies (OpenSSL), which takes them out of the lock file.
  "${CARGO[@]}" vendor --versioned-dirs --manifest-path "$B/src.new/codex-rs/Cargo.toml" "$B/vendor.new" \
      > "$B/vendor-config.toml" 2> "$B/vendor.log" || fail "$B/vendor.log" "cargo vendor"
  for patch in "$A/patches/crates"/*.patch; do
    [[ -e "$patch" ]] || continue
    crate="$(basename "$patch" .patch)"; crate="${crate%%@*}"   # <crate>-<version>[@what].patch
    [[ -d "$B/vendor.new/$crate" ]] || { echo "FAILED: $(basename "$patch"): no vendored crate $crate" >&2; exit 1; }
    patch -p1 --quiet --no-backup-if-mismatch -d "$B/vendor.new/$crate" < "$patch" || { echo "FAILED: $(basename "$patch")" >&2; exit 1; }
    # cargo checks vendored files against their checksums; a patched crate keeps only the package's.
    python3 - "$B/vendor.new/$crate/.cargo-checksum.json" <<'PY'
import json, sys
path = sys.argv[1]
data = json.load(open(path))
data["files"] = {}
json.dump(data, open(path, "w"))
PY
  done
  rsync -rlc --delete "$B/vendor.new/" "$V/" && rm -rf "$B/vendor.new"
  # The vendored sources, and libc from tombl's fork (this platform's ILP32 musl ABI).
  {
    echo; sed -n '/^\[source/,$p' "$B/vendor-config.toml" | sed "s|$B/vendor.new|$V|"
    printf '\n[patch.crates-io]\nlibc = { path = "%s" }\n' "$R/libc"
  } >> "$B/src.new/codex-rs/.cargo/config.toml"
  # The lock file names crates.io's libc; resolve it to the fork (the same version).
  LIBC_VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$R/libc/Cargo.toml" | head -1)"
  (cd "$B/src.new/codex-rs" && "${CARGO[@]}" update --offline -p libc --precise "$LIBC_VERSION") >> "$B/vendor.log" 2>&1 \
    || fail "$B/vendor.log" "cargo update -p libc"
  rsync -rlc --delete --exclude .stamp "$B/src.new/" "$B/src/" && rm -rf "$B/src.new"
  touch "$B/src/.stamp"
fi

if [[ -n "${TEST:-}" ]]; then
  echo "== unit tests: codex-collabo ($HOST_TRIPLE)"
  (cd "$S" && "${CARGO[@]}" test --frozen -p codex-collabo --target-dir "$B/host") 2>&1 | tail -25
  [[ ${PIPESTATUS[0]} -eq 0 ]] || { echo "FAILED: codex-collabo's unit tests" >&2; exit 1; }
fi

# ── std: the guest's Rust standard library with patches/std/*.patch ────────────────────────────
# As python/build-rust-toolchain.sh builds it (from its patched copy of rust-src: distro's patches,
# the libc fork, the locked dependencies), plus what codex needs on top: std reads wasm32 as "no
# file descriptors to duplicate", which holds for a browser, not for this Linux. The shared
# toolchain is left as it is; this sysroot is the add-on's.
RS="$B/rust"
STD_STAMP="$RS/sysroot/lib/rustlib/$TARGET/lib/libstd.stamp"
if stage std "$STD_STAMP" "$A/patches/std"/*.patch "$R/sysroot/lib/rustlib/$TARGET/lib/libstd.stamp"; then
  TC="$(rustc +"$NIGHTLY" --print sysroot)"
  rm -rf "$RS"; mkdir -p "$RS/build/src" "$RS/build/.cargo"
  cp -r "$R/src" "$RS/src"
  for patch in "$A/patches/std"/*.patch; do
    patch -p1 --quiet --no-backup-if-mismatch -d "$RS/src" < "$patch" || { echo "FAILED: $(basename "$patch")" >&2; exit 1; }
  done
  touch "$RS/build/src/lib.rs"
  printf '[package]\nname = "sysroot-build"\nversion = "0.0.0"\nedition = "2021"\n' > "$RS/build/Cargo.toml"
  # build-std-features = []: std's default backtrace support needs mmap and an unwinder.
  printf '[unstable]\nbuild-std = ["std", "panic_abort"]\nbuild-std-features = []\n' > "$RS/build/.cargo/config.toml"
  echo "  building std (log: $B/std.log)"
  (
    cd "$RS/build"
    export RUST_WASM_NO_SYSROOT=1 RUSTC="$R/bin/rustc" __CARGO_TESTS_ONLY_SRC_ROOT="$RS/src/library"
    export RUSTFLAGS="-Cembed-bitcode=yes --remap-path-prefix=$RS/src=/usr/src/rust --remap-path-prefix=$CARGO_HOME=/usr/src/cargo"
    "${CARGO[@]}" build --release --target "$TARGET"
  ) > "$B/std.log" 2>&1 || fail "$B/std.log" "std for $TARGET"
  mkdir -p "$(dirname "$STD_STAMP")"
  ln -s "$TC/lib/rustlib/$HOST_TRIPLE" "$RS/sysroot/lib/rustlib/$HOST_TRIPLE"
  cp "$RS/build/target/$TARGET/release/deps/"*.rlib "$(dirname "$STD_STAMP")/"
  cp "$R/sysroot/lib/rustlib/$TARGET/lib/libunwind.a" "$(dirname "$STD_STAMP")/"
  cat > "$RS/rustc" <<SH
#!/bin/sh
export RUST_TARGET_PATH="$R/target"
exec "$TC/bin/rustc" -Zunstable-options --sysroot="$RS/sysroot" "\$@"
SH
  chmod +x "$RS/rustc"
  cp "$R/sysroot/lib/rustlib/$TARGET/lib/libstd.stamp" "$STD_STAMP"
  # cargo cannot tell a std of the same rustc apart: what was built against another goes.
  rm -rf "$B/target/$TARGET"
fi

# ── cross: codex for wasm32 ──────────────────────────────────────────────────────────────────
WASM="$B/target/$TARGET/release/codex.wasm"
[[ -f "$WASM" ]] || WASM="$B/target/$TARGET/release/codex"
if stage cross "$B/cross.stamp" "$B/src/.stamp" "$STD_STAMP"; then
  # rustc hands the linker --target=wasm32-unknown-linux-musl (the spec's name), which clang-19
  # behind wasm-cc does not know; wasm-cc sets its own --target=wasm32.
  cat > "$B/wasm-cc-rust" <<SH
#!/bin/sh
for a; do shift; case "\$a" in --target=*) ;; *) set -- "\$@" "\$a" ;; esac; done
exec "$U/bin/wasm-cc" "\$@"
SH
  chmod +x "$B/wasm-cc-rust"
  # C in the crates (zstd, sqlite, …) is compiled as every guest object is, by wasm-cc (the cc
  # crate also passes --target=$TARGET).
  export "CC_${TARGET//-/_}=$B/wasm-cc-rust" "AR_${TARGET//-/_}=llvm-ar-19" "RANLIB_${TARGET//-/_}=llvm-ranlib-19"
  export WASM_MUSL_SYSROOT="$U/sysroot"   # cc wants it for wasm32 Linux targets (--sysroot)
  # SQLite (the state database) as the guest's sqlite3 is built: no mmap(), so no WAL either.
  export LIBSQLITE3_FLAGS="-DSQLITE_OMIT_WAL=1 -DSQLITE_MAX_MMAP_SIZE=0"
  # The link goes through wasm-cc with the toolchain's own wasm-ld (the objects are newer LLVM
  # than clang-19's), and std is the one the std stage built.
  export WASM_LD="$R/bin/wasm-ld" RUSTC="$RS/rustc"
  # -A…: color-eyre's bail! ends in a semicolon, which this newer nightly refuses by default.
  export RUSTFLAGS="-Clinker=$B/wasm-cc-rust -Asemicolon_in_expressions_from_macros --remap-path-prefix=$S=/usr/src/codex --remap-path-prefix=$V=/usr/src/vendor --remap-path-prefix=$CARGO_HOME=/usr/src/cargo"
  # One codegen unit per crate would be smaller but slower to build; no LTO: this machine's
  # memory. Line tables are useless without a symbolizer in the guest.
  export CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
         CARGO_PROFILE_RELEASE_DEBUG=false CARGO_PROFILE_RELEASE_STRIP=true CARGO_PROFILE_RELEASE_OPT_LEVEL=s
  args=(build --release --frozen --target "$TARGET" --manifest-path "$S/Cargo.toml" --target-dir "$B/target"
        -p codex-cli --bin codex -j "${JOBS:-$(nproc)}")
  [[ -n "${KEEP_GOING:-}" ]] && args+=(--keep-going)
  echo "  cargo build (log: $B/cross.log)"
  # From the source tree: cargo reads .cargo/config.toml (the vendored sources) from the
  # working directory, not the manifest's.
  (cd "$S" && "${CARGO[@]}" "${args[@]}") > "$B/cross.log" 2>&1 || fail "$B/cross.log" "codex (cargo build)"
  WASM="$B/target/$TARGET/release/codex.wasm"
  [[ -f "$WASM" ]] || WASM="$B/target/$TARGET/release/codex"
  [[ -f "$WASM" ]] || { echo "cargo wrote no codex binary" >&2; exit 1; }
  touch "$B/cross.stamp"
fi

# ── cpio ─────────────────────────────────────────────────────────────────────────────────────
if stage cpio "$OUT/codex.cpio" "$B/cross.stamp" "$A/addon.json"; then
  python3 "$U/mkinitramfs.py" --overlay -o "$OUT/codex.cpio" --file usr/bin/codex="$WASM"
  # Beside it, as addons/build.sh does: the engine reads it for the API key and the headers.
  cp "$A/addon.json" "$OUT/codex.json"
  # The crates linked in, with their licenses; Rust's std is listed by scripts/build-engine.sh
  # with python.cpio's.
  mkdir -p "$OUT/licenses"
  cp "$CODEX_SRC/LICENSE" "$OUT/licenses/codex-LICENSE.txt"
  cp "$CODEX_SRC/NOTICE" "$OUT/licenses/codex-NOTICE.txt"
  (cd "$S" && "${CARGO[@]}" metadata --format-version 1 --frozen --filter-platform "$TARGET" 2>/dev/null) \
    | python3 -c '
import json, sys
meta = json.load(sys.stdin)
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
packages = {p["id"]: p for p in meta["packages"]}
root = next(i for i, p in packages.items() if p["name"] == "codex-cli")
seen, stack = set(), [root]
while stack:
    i = stack.pop()
    if i in seen: continue
    seen.add(i)
    stack += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] in (None, "normal") for k in d["dep_kinds"])]
for p in sorted((packages[i] for i in seen), key=lambda p: (p["name"], p["version"])):
    if p["source"]:  # the workspace crates are codex itself (LICENSE)
        print(p["name"], p["version"] + ":", p.get("license") or "see crate", p.get("repository") or "")
' > "$OUT/licenses/crates.txt"
fi
ls -l "$OUT/codex.cpio" | awk '{print "  " $NF, $5}'
