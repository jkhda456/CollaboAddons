#!/usr/bin/env bash
# maturin 1.16 for the guest: the build backend and command of the Python packages written in Rust
# (PyO3, cffi, uniffi bindings, and Rust programs as Python packages) — watchfiles, pydantic-core,
# rpds-py and the like ask for it in their pyproject.toml (`build-backend = "maturin"`), so pip
# needs it to build their sdists, and with it `maturin new`, `build`, `develop`, `sdist` and
# `publish` work in the guest. What it builds with is the guest's own Rust (the rust add-on's cargo
# and rustc); without them it says so (patches/0002).
#
# A Rust program, not an extension module: cross-compiled as the agent add-on's is, with the
# shared toolchain (python/build-rust-toolchain.sh: wasm32-unknown-linux-musl, its own std) and
# linked by wasm-cc, into maturin-<version>.data/scripts/maturin, where maturin's own wheels have
# it (pip, and install-tree.py, put it in the scripts directory: /usr/bin/maturin); its Python half,
# the PEP 517 backend (maturin/__init__.py), beside it.
#
#   patches/*.patch          maturin: Linux on wasm32 as a target (0001), no rustup there (0002)
#   patches/crates/<crate>-<version>@<what>.patch
#                            crates.io crates its Cargo.lock pins that take wasm32 for a browser or
#                            know no wasm32 Linux; each built from a patched copy (cargo --config patch);
#                            libc is the guest's (python/libc-wasm32) for every version (RUST_LIBC)
#   rt/                      what the guest's C library lacks: mmap and munmap as copies (memmap2:
#                            goblin, lddtree), fork failing (std names it)
#
# The features: what its own Linux wheels have, but what cannot work in the guest — `cli-completion`,
# `scaffolding` (new, init, generate-ci), `upload` with `rustls` (publish, upload), `sbom`; not
# `cross-compile` (zig and xwin: no such tools here), `auditwheel` (repairs ELF and Mach-O files; the
# guest's modules are WebAssembly) nor `password-storage` (no keyring service in the guest).
# Run by ../../build.sh (packages/README.md); result: build/maturin/site.
set -euo pipefail
source "$PYEXT/tools/lib.sh"
HERE="$PYEXT/packages/maturin"
SITE="$BP/site"
CR="$BP/crates"
U="$ROOT/userspace"
R="$ROOT/.tools/rust-wasm"
FEATURES=cli-completion,scaffolding,upload,sbom,rustls
mkdir -p "$BP"
rust_env

# ── the source, and the crates.io crates to patch ──────────────────────────────────────────────
# Each patched crate comes from the .crate cargo downloaded for the lock file (cargo fetch checks
# it against the lock file's checksum; so does this), unpacked into build/maturin/crates.
if stage maturin-src "$BP/src/.stamp" "$(lock maturin)" "$HERE/build.sh" \
     "$(patchset "$HERE/patches" "$BP/patches.sum")" "$(patchset "$HERE/patches/crates" "$BP/crates.sum")"; then
  rm -rf "$BP/src" "$CR"
  S="$(unpack maturin "$BP/src")"
  apply_patches "$S" "$HERE/patches"
  LOG="$BP/src.log"; : > "$LOG"
  (cd "$S" && log_run "$LOG" cargo +"$RUST_NIGHTLY" fetch --locked)
  mkdir -p "$CR"
  {
    echo "# the crates.io crates maturin builds from patched copies (packages/maturin/patches/crates)"
    echo "[patch.crates-io]"
  } > "$BP/patch-crates.toml"
  for p in "$HERE"/patches/crates/*.patch; do
    nv="$(basename "$p" .patch)"; nv="${nv%@*}"; n="${nv%-*}"; v="${nv##*-}"
    sum="$(awk -v n="$n" -v v="$v" '/^\[\[package\]\]/ { m = 0 } $0 == "name = \""n"\"" { nm = 1; next }
           nm && $0 == "version = \""v"\"" { m = 1 } { nm = 0 }
           m && /^checksum = / { split($0, x, "\""); print x[2]; exit }' "$S/Cargo.lock")"
    [[ -n "$sum" ]] || { echo "$(basename "$p"): maturin's Cargo.lock has no $n $v" >&2; exit 1; }
    crate="$(echo "$CARGO_HOME"/registry/cache/index.crates.io-*/"$nv.crate")"
    echo "$sum  $crate" | sha256sum -c --quiet - || { echo "checksum mismatch: $crate" >&2; exit 1; }
    tar -xzf "$crate" -C "$CR"
    patch -d "$CR/$nv" -p1 --forward --no-backup-if-mismatch --quiet < "$p" || { echo "patch failed: $p" >&2; exit 1; }
    printf '%s = { package = "%s", path = "%s" }\n' "${nv//[-.+]/_}" "$n" "$CR/$nv" >> "$BP/patch-crates.toml"
  done
  touch "$BP/src/.stamp"
  redo maturin
fi
S="$(echo "$BP"/src/maturin-*/)"; S="${S%/}"
VERSION="${S##*/maturin-}"

# ── the program, and the package ────────────────────────────────────────────────────────────────
STD_STAMP="$R/sysroot/lib/rustlib/$RUST_TARGET/lib/libstd.stamp"
if stage maturin "$SITE/.done" "$BP/src/.stamp" "$STD_STAMP" "$HERE/build.sh" "$HERE"/rt/*.c \
     "$U/bin/wasm-cc" "$PYEXT/tools/crates.py" "$PYEXT/tools/dist-info.py" "$ROOT/.tools/rust-wasm/libc/.collabo-libc"; then
  rm -rf "$SITE"
  LOG="$BP/build.log"; : > "$LOG"
  # the guest's libc in place of crates.io's (tools/lib.sh rust_env: RUST_LIBC)
  rust_libc_check "$S"
  rust_target_std "$BP/target" "$STD_STAMP"
  # rustc hands the linker --target=wasm32-unknown-linux-musl (the spec's name), which clang-19
  # behind wasm-cc does not know; wasm-cc sets its own
  cat > "$BP/wasm-cc-rust" <<SH
#!/bin/sh
for a; do shift; case "\$a" in --target=*) ;; *) set -- "\$@" "\$a" ;; esac; done
exec "$U/bin/wasm-cc" "\$@"
SH
  chmod +x "$BP/wasm-cc-rust"
  mkdir -p "$BP/rt"
  for c in "$HERE"/rt/*.c; do
    log_run "$LOG" "$U/bin/wasm-cc" -O2 -c "$c" -o "$BP/rt/$(basename "$c" .c).o"
  done
  rm -f "$BP/rt/libguest.a"
  llvm-ar-19 rcs "$BP/rt/libguest.a" "$BP"/rt/*.o
  (
    cd "$S"
    # C in the crates (zstd-sys, ring, psm) is compiled as every guest object is, by wasm-cc, which
    # the cc crate wants a sysroot for (wasm32 Linux)
    export "CC_${RUST_TARGET//-/_}=$BP/wasm-cc-rust" "AR_${RUST_TARGET//-/_}=llvm-ar-19" \
           "RANLIB_${RUST_TARGET//-/_}=llvm-ranlib-19" WASM_MUSL_SYSROOT="$U/sysroot"
    # the toolchain's own wasm-ld (the objects are newer LLVM than clang-19's) and std
    export WASM_LD="$R/bin/wasm-ld" RUSTC="$R/bin/rustc" CARGO_TARGET_DIR="$BP/target"
    export RUSTFLAGS="-Clinker=$BP/wasm-cc-rust -Clink-arg=$BP/rt/libguest.a --remap-path-prefix=$S=/usr/src/maturin --remap-path-prefix=$CR=/usr/src/cargo --remap-path-prefix=$CARGO_HOME=/usr/src/cargo"
    log_run "$LOG" cargo +"$RUST_NIGHTLY" build --release --target "$RUST_TARGET" -j"$JOBS" --bin maturin \
      --no-default-features --features "$FEATURES" --config "$BP/patch-crates.toml" --config "$RUST_LIBC"
  )
  BIN="$BP/target/$RUST_TARGET/release/maturin"
  [[ -f "$BIN" ]] || BIN="$BIN.wasm"
  [[ -f "$BIN" ]] || { echo "cargo wrote no maturin binary (log: $LOG)" >&2; exit 1; }
  # A program the guest runs imports the kernel's calls (linux.*) and its memory, nothing else: a
  # crate that took wasm32 for a browser would import wasm-bindgen's JavaScript (the sandbox then
  # refuses to start it)
  "$HOSTPY" -I - "$BIN" <<'PY'
import sys
data = open(sys.argv[1], "rb").read()
def leb(i):
    r = s = 0
    while True:
        b = data[i]; i += 1; r |= (b & 0x7f) << s; s += 7
        if b < 0x80: return r, i
def name(i):
    n, i = leb(i); return data[i:i + n].decode(), i + n
assert data[:4] == b"\0asm", "no WebAssembly program"
i, bad = 8, []
while i < len(data):
    section = data[i]; size, i = leb(i + 1); end = i + size
    if section == 2:
        count, j = leb(i)
        for _ in range(count):
            module, j = name(j); field, j = name(j); kind = data[j]; j += 1
            if kind == 0: _, j = leb(j)
            elif kind in (1, 2):
                if kind == 1: j += 1
                flags, j = leb(j); _, j = leb(j)
                if flags & 1: _, j = leb(j)
            elif kind == 3: j += 2
            else: _, j = leb(j + 1)
            if module != "linux" and (module, field) != ("env", "memory"):
                bad.append(f"{module}.{field}")
    i = end
if bad:
    sys.exit("maturin imports what the guest does not provide: " + ", ".join(bad))
PY
  mkdir -p "$SITE/maturin" "$SITE/maturin-$VERSION.data/scripts"
  cp "$S"/maturin/{__init__,__main__,bootstrap}.py "$SITE/maturin/"
  cp "$BIN" "$SITE/maturin-$VERSION.data/scripts/maturin"
  chmod 755 "$SITE/maturin-$VERSION.data/scripts/maturin"
  # the crates linked in, with their licenses (Rust's standard library's: ../../build.sh)
  (cd "$S" && RUSTC="$R/bin/rustc" cargo +"$RUST_NIGHTLY" metadata --format-version 1 --offline \
     --filter-platform "$RUST_TARGET" --no-default-features --features "$FEATURES" \
     --config "$BP/patch-crates.toml" --config "$RUST_LIBC" 2>>"$LOG") \
    | "$HOSTPY" "$PYEXT/tools/crates.py" maturin "maturin-$VERSION.data/scripts/maturin" --patched "$CR" > "$BP/crates.txt"
  grep -q "^  goblin " "$BP/crates.txt" || { echo "no crate list (cargo metadata: $LOG)" >&2; exit 1; }
  "$HOSTPY" "$PYEXT/tools/dist-info.py" "$S" "$SITE" --tag py3-none-linux_wasm --license "crates.txt=$BP/crates.txt"
  touch "$SITE/.done"
fi
