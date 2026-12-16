#!/usr/bin/env bash
# The go add-on: the Go toolchain itself in the guest — Go 1.27.5 (go, gofmt and the tools a build
# runs: compile, link, asm, cgo, cover, vet, fix, preprofile) as WebAssembly programs of the guest,
# packed as out/go.cpio (an overlay: /usr/lib/go, the distribution as Go's own release process makes
# it, with the standard library compiled for the guest in pkg/cache; /usr/bin/go and gofmt; a guide
# and skills). README.md has the details.
#
# The port: GOOS=wasip1 GOARCH=wasm, made to mean the guest (patches/go): the linker writes modules
# the guest runs (linux.syscall, a shared memory, passive data), and the runtime, syscall, os, net and
# os/exec make Linux's system calls (files and permissions, the working directory, processes through
# vfork, pipes, signals, sockets). A Go program built in the guest, or cross-compiled for it, is a
# guest program; the go command in the guest builds for the guest by default, and for any other
# platform with GOOS/GOARCH as anywhere.
#
# Sources: Go 1.27.5 as released — GO_SRC (default /mnt/utm/original/go-1.27.5), or the official
# go1.27.5.src.tar.gz (checksum-pinned, sources.lock) when GO_SRC is not there; `./build.sh
# verify-src` compares the two. The bootstrap is the official Go 1.27.5 for this machine (pinned
# the same way): it builds Go for this machine from the patched tree, which cross-compiles the
# guest's toolchain (make.bash -distpack, as Go's release builds do).
#
# Stages (each skipped when its output is up to date):
#   dl         download and check the pinned tarballs (build/dl)
#   bootstrap  the official Go 1.27.5 for this machine (build/bootstrap)
#   src        the Go tree with patches/go/*.patch (build/goroot, a git repository: the release,
#              then the patches; tools/export-patches.sh writes the patches back from it)
#   toolchain  make.bash -distpack for wasip1/wasm (build/goroot/pkg/distpack/go1.27.5.wasip1-wasm.tar.gz)
#   seed       the standard library compiled for the guest and its vet facts, as the guest's go
#              command keys them (build/seed: a build cache's entries)
#   cpio       pack out/go.cpio, out/go.json and the licenses
#
# Needs: network for the first run (the downloads), ~3 GB in build/. No other add-on, nothing of the
# guest's userspace but its mkinitramfs.py.
#
#   FORCE=dl,bootstrap,src,toolchain,seed,cpio   re-run the named stages (src: also over changes
#                                                in build/goroot that are not in the patches)
#   ./build.sh verify-src                        GO_SRC against the official source tarball
set -euo pipefail

A="${GO_ADDON_DIR:-$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)}"
ROOT="$(cd "$A/../.." && pwd)"
U="$ROOT/userspace"
B="$A/build"
OUT="$A/out"
GO_VERSION=1.27.5
GO_SRC="${GO_SRC:-/mnt/utm/original/go-$GO_VERSION}"
FORCE=",${FORCE:-},"
G="$B/goroot"
DIST="$G/pkg/distpack/go$GO_VERSION.wasip1-wasm.tar.gz"
SEED="$B/seed"
CPIO="$OUT/go.cpio"
# shellcheck source=sources.lock
source "$A/sources.lock"

case "$(uname -m)" in
  aarch64|arm64) HOSTARCH=arm64 ;;
  x86_64|amd64) HOSTARCH=amd64 ;;
  *) echo "unsupported machine: $(uname -m)" >&2; exit 1 ;;
esac
BOOT_TGZ="go$GO_VERSION.linux-$HOSTARCH.tar.gz"
SRC_TGZ="go$GO_VERSION.src.tar.gz"

# The go commands here see none of this machine's Go settings: their own cache (never shared with
# another go1.27.5, which would name its compiler the same), no go env -w file, no downloads.
export GOCACHE="$B/gocache" GOENV=off GOFLAGS= GOTOOLCHAIN=local GOPROXY=off GOWORK=off
unset GOROOT GOPATH GOOS GOARCH GOBIN CGO_ENABLED GOEXPERIMENT GODEBUG GO111MODULE

# ── helpers ───────────────────────────────────────────────────────────────────────────────────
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
download() { # NAME: fetched into build/dl as sources.lock pins it
  local name=$1 sum url
  read -r _ sum url < <(echo "$DOWNLOADS" | awk -v n="$name" '$1 == n')
  [[ -n "$sum" ]] || { echo "not in sources.lock: $name" >&2; exit 1; }
  mkdir -p "$B/dl"
  if [[ ! -f "$B/dl/$name" ]] || ! echo "$sum  $B/dl/$name" | sha256sum -c --quiet - 2>/dev/null; then
    echo "== downloading $name"
    curl -fL --retry 3 -o "$B/dl/$name.part" "$url"
    mv "$B/dl/$name.part" "$B/dl/$name"
  fi
  echo "$sum  $B/dl/$name" | sha256sum -c --quiet - || { echo "checksum mismatch: $name" >&2; exit 1; }
}

if [[ "${1:-}" == verify-src ]]; then
  download "$SRC_TGZ"
  t="$(mktemp -d)"; trap 'rm -rf "$t"' EXIT
  tar -C "$t" -xzf "$B/dl/$SRC_TGZ"
  if diff -r -q "$t/go" "$GO_SRC"; then echo "GO_SRC ($GO_SRC) is $SRC_TGZ"; else echo "GO_SRC differs" >&2; exit 1; fi
  exit 0
fi

mkdir -p "$B" "$OUT"

# ── dl ────────────────────────────────────────────────────────────────────────────────────────
if stage dl "$B/dl.stamp" "$A/sources.lock"; then
  download "$BOOT_TGZ"
  [[ -d "$GO_SRC" ]] || download "$SRC_TGZ"
  touch "$B/dl.stamp"
fi

# ── bootstrap: the official Go for this machine ──────────────────────────────────────────────
if stage bootstrap "$B/bootstrap/.stamp" "$B/dl.stamp"; then
  rm -rf "$B/bootstrap"; mkdir -p "$B/bootstrap"
  tar -C "$B/bootstrap" --strip-components=1 -xzf "$B/dl/$BOOT_TGZ"
  "$B/bootstrap/bin/go" version
  touch "$B/bootstrap/.stamp"
fi

# ── src: the tree with the patches ───────────────────────────────────────────────────────────
# build/goroot is a git repository: commit "pristine" is the release, commit "patched" the
# patches. Changes made there since (the port's work) are not thrown away by a new src stage
# unless FORCE names it: tools/export-patches.sh turns them into patches first.
changed_tree() {
  [[ -d "$G/.git" ]] || return 1
  [[ -n "$(git -C "$G" status --porcelain -- src go.env | grep -v -e ' src/.*/z[a-z]*\.go$' -e ' src/cmd/dist/dist$' || true)" ]]
}
if stage src "$B/src.stamp" "$B/dl.stamp" "$A"/patches/go/*.patch; then
  if changed_tree && [[ "$FORCE" != *",src,"* ]]; then
    echo "build/goroot has changes that are not in patches/go: run tools/export-patches.sh first," >&2
    echo "or FORCE=src to drop them" >&2
    exit 1
  fi
  rm -rf "$G"; mkdir -p "$G"
  if [[ -d "$GO_SRC" ]]; then
    echo "== copying $GO_SRC"
    cp -a "$GO_SRC/." "$G/"
  else
    tar -C "$G" --strip-components=1 -xzf "$B/dl/$SRC_TGZ"
  fi
  [[ "$(head -1 "$G/VERSION")" == "go$GO_VERSION" ]] || { echo "not go$GO_VERSION: $G/VERSION" >&2; exit 1; }
  (
    cd "$G"
    git init -q
    git config user.name build; git config user.email build@localhost
    printf '/bin/\n/pkg/\n' >> .git/info/exclude
    git add -A; git commit -q -m pristine
    for p in "$A"/patches/go/*.patch; do
      echo "== $(basename "$p")"
      git apply --whitespace=nowarn "$p"
    done
    git add -A; git commit -q -m patched
  )
  touch "$B/src.stamp"
fi

# ── toolchain: the distribution for the guest ────────────────────────────────────────────────
# make.bash builds Go for this machine from the tree (bin/go, pkg/tool/linux_*), then go, gofmt and
# the build tools for wasip1/wasm, and distpack packs them as a release is packed (bin/, the
# tools of pkg/tool/wasip1_wasm, src, lib, misc, ...; other tools are built when `go tool` asks).
if stage toolchain "$DIST" "$B/src.stamp" "$B/bootstrap/.stamp"; then
  rm -rf "$G/pkg/distpack"
  ( cd "$G/src" && GOROOT_BOOTSTRAP="$B/bootstrap" GOOS=wasip1 GOARCH=wasm ./make.bash -distpack ) \
    > "$B/toolchain.log" 2>&1 || fail "$B/toolchain.log" "make.bash -distpack"
  # only the binary distribution is needed
  rm -f "$G/pkg/distpack/go$GO_VERSION.src.tar.gz" "$G/pkg/distpack"/v0.0.1-*
  ls -la "$DIST"
fi

# ── seed: the standard library compiled for the guest ─────────────────────────────────────────
# A build cache made by this machine's go command (the same source: a release's tools name
# themselves by its version, and action IDs do not depend on the host) is the one the guest's go
# command would make: go build std, and the vet facts of every importable package as go vet and
# go test compute them (a package that imports them all, vetted and its test built). It ships as
# /usr/lib/go/pkg/cache, which a new cache in the guest starts from (patches/go/0005).
if stage seed "$SEED/.stamp" "$DIST"; then
  rm -rf "$SEED" "$B/seed-work"; mkdir -p "$B/seed-work/allstd"
  hostgo="$G/bin/go"
  (
    export GOCACHE="$SEED" GOOS=wasip1 GOARCH=wasm
    "$hostgo" build std
    cd "$B/seed-work/allstd"
    printf 'module allstd\n\ngo 1.27\n' > go.mod
    {
      echo 'package allstd'; echo; echo 'import ('
      "$hostgo" list std | grep -v -e internal -e '^vendor/' -e '^runtime/\(cgo\|race\|msan\|asan\)$' | sed 's/.*/\t_ "&"/'
      echo ')'
    } > allstd.go
    printf 'package allstd\n\nimport "testing"\n\nfunc TestNothing(t *testing.T) {}\n' > allstd_test.go
    "$hostgo" vet .
    "$hostgo" test -c -o /dev/null .
  ) > "$B/seed.log" 2>&1 || fail "$B/seed.log" "the standard library for the guest"
  rm -rf "$B/seed-work"
  rm -f "$SEED/README" "$SEED/trim.txt" "$SEED/testexpire.txt"
  du -sh "$SEED"
  touch "$SEED/.stamp"
fi

# ── cpio: the overlay ─────────────────────────────────────────────────────────────────────────
#   /usr/lib/go (GOROOT: the distribution, pkg/cache the seed), /usr/bin/go and gofmt (links),
#   /usr/share/doc/go/AGENTS.md (the guide), the skill for agent, Claude Code and Codex.
if stage cpio "$CPIO" "$A/build.sh" "$DIST" "$SEED/.stamp" "$A/addon.json" "$A"/share/doc/* "$A"/share/skill/* \
     "$U/mkinitramfs.py"; then
  ST="$B/stage"
  rm -rf "$ST"; mkdir -p "$ST/usr/lib" "$ST/usr/bin"
  tar -C "$ST/usr/lib" -xzf "$DIST"
  [[ -x "$ST/usr/lib/go/bin/go" ]] || { echo "no bin/go in $DIST" >&2; exit 1; }
  cp -a "$SEED" "$ST/usr/lib/go/pkg/cache"
  rm -f "$ST/usr/lib/go/pkg/cache/.stamp"
  ln -s ../lib/go/bin/go "$ST/usr/bin/go"
  ln -s ../lib/go/bin/gofmt "$ST/usr/bin/gofmt"
  chmod -R u+w,go+rX "$ST/usr"
  echo "== packing cpio"
  python3 "$U/mkinitramfs.py" --overlay -o "$CPIO.part" --tree "usr=$ST/usr" \
    --tree usr/share/doc/go="$A/share/doc" --tree root/.agent/skills/go="$A/share/skill" \
    --tree root/.claude/skills/go="$A/share/skill" --tree etc/codex/skills/go="$A/share/skill"
  mv "$CPIO.part" "$CPIO"
  rm -rf "$ST"

  # licenses: Go (BSD-3-Clause) and its patent grant; what the distribution vendors is under
  # src/vendor and src/cmd/vendor, each with its LICENSE, in the image
  L="$OUT/licenses"; rm -rf "$L"; mkdir -p "$L"
  cp "$G/LICENSE" "$L/go-LICENSE.txt"
  cp "$G/PATENTS" "$L/go-PATENTS.txt"
  ls -la "$CPIO"
fi
cmp -s "$A/addon.json" "$OUT/go.json" || cp "$A/addon.json" "$OUT/go.json"

# the build's own go cache only speeds up a rebuild, and grows by a GB or so with each
rm -rf "$B/gocache"
echo "== done"
