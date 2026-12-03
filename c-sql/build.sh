#!/usr/bin/env bash
# The c-sql add-on: SQL databases on the command line for agents — usql (Go) built for the guest,
# and c-sql, which keeps usql's sessions connected between commands (a server in usql, a client in
# C), packed as out/c-sql.cpio (an overlay):
#
#   /usr/bin/usql                usql itself (its own command line, and `--c-sql-server`)
#   /usr/bin/c-sql               the client: open, run, list, info, cancel, close, drivers, status
#   /usr/share/doc/c-sql         the agents' guide (AGENTS.md)
#   /etc/codex/skills/sql-databases, /root/.agent/skills/sql-databases,
#   /root/.claude/skills/sql-databases      the guide as a skill (Codex, agent, Claude Code)
#
# Go has no port to the guest (wasm32 Linux, musl), so usql goes there in three steps:
#   1. Go builds it for wasip1 (GOOS=wasip1 GOARCH=wasm) with a patched standard library that
#      has real sockets (patches/go) over the runtime's "collabo" imports;
#   2. tools/godata.py takes the 100 MB of Go's data segments out as one zlib stream (data.c),
#      and w2c2 translates the rest to C;
#   3. userspace/bin/wasm-cc compiles that C, with runtime/ (WASI preview 1 on Linux, sockets,
#      the memory, SQLite for the sqlite3 driver), into an ordinary guest program.
#
# Stages (each skipped when its output is up to date):
#   fetch   what sources.lock names, into build/dl, checked by sha256
#   go      build/go: the Go toolchain with patches/go
#   w2c2    build/w2c2: w2c2 with patches/w2c2, built for this machine
#   libs    build/libs: zlib and SQLite for the guest
#   src     build/src: usql (USQL_SRC, default /mnt/utm/original/usql) with patches/usql and
#           go/usql, and the modules patches/mod/MODULES names, patched, as replacements;
#           go/go-sqlite3 replaces github.com/mattn/go-sqlite3 (cgo)
#   wasm    build/usql.wasm (the module cache in build/gomod, filled the first time)
#   c       build/c: the data stream and the C files
#   obj     build/obj: the C compiled (JOBS at a time; each C file is deleted once compiled)
#   link    build/usql and build/c-sql, guest programs
#   cpio    out/c-sql.cpio, out/c-sql.json, out/licenses
#
# Needs: ./build.sh userspace (musl sysroot, compiler-rt; wasm-cc), clang-19 for w2c2, network
# access for the first fetch and the Go modules. Disk: about 3 GB while it builds (the module
# cache 1.4 GB, the C 0.9 GB at most); the Go build cache is emptied after the wasm stage.
#
#   FORCE=fetch,go,w2c2,libs,src,wasm,c,obj,link,cpio   re-run the named stages
#   JOBS=N        C files compiled at a time (default 3; a few need 2.5 GB of memory each)
#   OPT=-O2       the optimization of the translated C (-O1 builds in a third of the time)
#   USQL_SRC=DIR  the usql source;  USQL_VERSION=V  what `usql --version` says
#   KEEP_GOCACHE=1  keep build/gocache (1-2 GB) for the next wasm stage
set -euo pipefail

A="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$A/../.." && pwd)"
U="$ROOT/userspace"
B="$A/build"
OUT="$A/out"
NAME=c-sql
FORCE=",${FORCE:-},"
JOBS="${JOBS:-3}"
OPT="${OPT:--O2}"
USQL_SRC="${USQL_SRC:-/mnt/utm/original/usql}"
USQL_VERSION="${USQL_VERSION:-0.21.6+main}"
# the drivers that need cgo (or modernc's libc, which has no wasip1); sqlite3 comes back through
# go/go-sqlite3
GO_TAGS="no_duckdb no_odbc no_moderncsqlite timetzdata"
CC="$U/bin/wasm-cc"
LINK_FLAGS=(-Wl,--import-memory -Wl,--max-memory=4294967296 -Wl,--shared-memory -Wl,--export-table
            -Wl,-z,stack-size=8388608)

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
fetch() {
  local name="$1" url sum file
  read -r _ url sum < <(grep -E "^$name " "$A/sources.lock") || { echo "fetch: $name is not in sources.lock" >&2; return 1; }
  file="$B/dl/$name-$(basename "$url")"
  mkdir -p "$B/dl"
  if [[ ! -f "$file" ]]; then
    echo "  fetch $(basename "$url")" >&2
    curl -fsSL --retry 3 -o "$file.part" "$url" && mv "$file.part" "$file"
  fi
  echo "$sum  $file" | sha256sum -c --quiet - >&2 || { echo "checksum mismatch: $file (deleted)" >&2; rm -f "$file"; return 1; }
  echo "$file"
}
newest() { find "$@" -type f -printf '%T@ %p\n' 2>/dev/null | sort -n | tail -1 | cut -d' ' -f2-; }

[[ -f "$U/sysroot/lib/crt1.o" ]] || { echo "missing userspace/sysroot; run: ./build.sh userspace" >&2; exit 1; }
[[ -d "$USQL_SRC" ]] || { echo "no usql source in $USQL_SRC (USQL_SRC)" >&2; exit 1; }
case "$(uname -m)" in
  x86_64) GO_DL=go-linux-amd64 ;;
  aarch64|arm64) GO_DL=go-linux-arm64 ;;
  *) echo "no Go toolchain for $(uname -m) in sources.lock" >&2; exit 1 ;;
esac
mkdir -p "$B" "$OUT"
cmp -s "$A/addon.json" "$OUT/$NAME.json" 2>/dev/null || cp "$A/addon.json" "$OUT/$NAME.json"

# ── fetch ────────────────────────────────────────────────────────────────────────────────────
GO_TGZ="$(fetch "$GO_DL")"
W2C2_TGZ="$(fetch w2c2)"
SQLITE_ZIP="$(fetch sqlite)"
ZLIB_TGZ="$(fetch zlib)"

# ── go ───────────────────────────────────────────────────────────────────────────────────────
G="$B/go"
if stage go "$G/.stamp" "$GO_TGZ" "$(newest "$A/patches/go")"; then
  rm -rf "$G" "$B/go.tmp"; mkdir -p "$B/go.tmp"
  tar -xzf "$GO_TGZ" -C "$B/go.tmp"
  mv "$B/go.tmp/go" "$G"; rmdir "$B/go.tmp"
  for p in "$A"/patches/go/*.patch; do patch -d "$G" -p1 -s < "$p"; done
  touch "$G/.stamp"
fi
export GOROOT="$G" PATH="$G/bin:$PATH" GOMODCACHE="$B/gomod" GOCACHE="$B/gocache" GOTOOLCHAIN=local \
       GOFLAGS="-modcacherw -trimpath" GOTELEMETRY=off

# ── w2c2 ─────────────────────────────────────────────────────────────────────────────────────
W="$B/w2c2"
if stage w2c2 "$W/w2c2/w2c2" "$W2C2_TGZ" "$(newest "$A/patches/w2c2")"; then
  rm -rf "$W" "$B/w2c2.tmp"; mkdir -p "$B/w2c2.tmp"
  tar -xzf "$W2C2_TGZ" -C "$B/w2c2.tmp" --exclude='*/tests' --exclude='*/examples'
  mv "$B/w2c2.tmp"/w2c2-* "$W"; rmdir "$B/w2c2.tmp"
  for p in "$A"/patches/w2c2/*.patch; do patch -d "$W" -p1 -s < "$p"; done
  make -C "$W/w2c2" -j"$(nproc)" CC=clang-19 > "$B/w2c2.log" 2>&1 || fail "$B/w2c2.log" "w2c2"
fi

# ── libs ─────────────────────────────────────────────────────────────────────────────────────
L="$B/libs"
if stage libs "$L/.stamp" "$SQLITE_ZIP" "$ZLIB_TGZ" "$ROOT/python/patches/sqlite-shm.c" "$CC"; then
  rm -rf "$L"; mkdir -p "$L/src" "$L/include"
  tar -xzf "$ZLIB_TGZ" -C "$L/src"
  Z="$(echo "$L"/src/zlib-*)"
  for f in adler32 crc32 inffast inflate inftrees zutil; do
    "$CC" -O2 -DHAVE_UNISTD_H -c "$Z/$f.c" -o "$L/src/z-$f.o"
  done
  llvm-ar-19 rcs "$L/libz.a" "$L"/src/z-*.o
  cp "$Z/zlib.h" "$Z/zconf.h" "$L/include/"
  (cd "$L/src" && unzip -q "$SQLITE_ZIP")
  S="$(echo "$L"/src/sqlite-amalgamation-*)"
  # as the guest's own SQLite (python/build-deps.sh): WAL through patches/sqlite-shm.c, no mmap
  "$CC" -O2 -c "$S/sqlite3.c" -o "$L/sqlite3.o" \
     -DSQLITE_WASI=1 -DSQLITE_DEFAULT_UNIX_VFS='"unix"' -DSQLITE_EXTRA_INIT=collabo_shm_init \
     -DSQLITE_MAX_MMAP_SIZE=0 -DSQLITE_THREADSAFE=1 -DSQLITE_OMIT_LOAD_EXTENSION=1 \
     -DSQLITE_ENABLE_FTS4=1 -DSQLITE_ENABLE_FTS5=1 -DSQLITE_ENABLE_RTREE=1 -DSQLITE_ENABLE_MATH_FUNCTIONS=1 \
     -DSQLITE_ENABLE_DBSTAT_VTAB=1 -DSQLITE_ENABLE_COLUMN_METADATA=1 -DSQLITE_ENABLE_UPDATE_DELETE_LIMIT=1
  "$CC" -O2 -c "$ROOT/python/patches/sqlite-shm.c" -o "$L/sqlite-shm.o" -I"$S"
  cp "$S/sqlite3.h" "$L/include/"
  touch "$L/.stamp"
fi

# ── src ──────────────────────────────────────────────────────────────────────────────────────
S="$B/src"
if stage src "$S/.stamp" "$(newest "$USQL_SRC" -not -path '*/.git/*')" "$(newest "$A/patches/usql" "$A/patches/mod" "$A/go")"; then
  rm -rf "$S"; mkdir -p "$S"
  rsync -a --exclude .git --exclude .claude --exclude .agents "$USQL_SRC/" "$S/"
  for p in "$A"/patches/usql/*.patch; do patch -d "$S" -p1 -s < "$p"; done
  cp -r "$A/go/usql/." "$S/"
  rm -rf "$B/mods"; mkdir -p "$B/mods"
  while read -r dir mod ver; do
    [[ -z "$dir" || "$dir" == \#* ]] && continue
    (cd "$S" && go mod download "$mod@$ver") >> "$B/src.log" 2>&1 || fail "$B/src.log" "go mod download $mod@$ver"
    cp -r "$GOMODCACHE/$mod@$ver" "$B/mods/$dir"
    chmod -R u+w "$B/mods/$dir"
    find "$B/mods/$dir" -name testdata -type d -prune -exec rm -rf {} +
    for p in "$A/patches/mod/$dir"/*.patch; do patch -d "$B/mods/$dir" -p1 -s < "$p"; done
    (cd "$S" && go mod edit -replace "$mod=$B/mods/$dir")
  done < "$A/patches/mod/MODULES"
  (cd "$S" && go mod edit -replace "github.com/mattn/go-sqlite3=$A/go/go-sqlite3")
  touch "$S/.stamp"
fi

# ── wasm ─────────────────────────────────────────────────────────────────────────────────────
if stage wasm "$B/usql.wasm" "$S/.stamp" "$G/.stamp"; then
  # the modules the build imports are downloaded as it needs them (not every driver's every
  # platform: go mod download would fetch 2.5 GB, DuckDB's prebuilt libraries most of it)
  (cd "$S" && GOOS=wasip1 GOARCH=wasm CGO_ENABLED=0 go build -tags "$GO_TAGS" \
     -ldflags "-s -w -X github.com/xo/usql/text.CommandVersion=$USQL_VERSION" -o "$B/usql.wasm.tmp" .) \
     > "$B/wasm.log" 2>&1 || fail "$B/wasm.log" "go build"
  mv "$B/usql.wasm.tmp" "$B/usql.wasm"
  [[ -n "${KEEP_GOCACHE:-}" ]] || go clean -cache
fi

# ── c ────────────────────────────────────────────────────────────────────────────────────────
C="$B/c"
if stage c "$C/.stamp" "$B/usql.wasm" "$W/w2c2/w2c2" "$A/tools/godata.py"; then
  rm -rf "$C" "$B/obj"; mkdir -p "$C/nodata" "$C/src"
  # w2c2 names the module after its input file: keep it usql.wasm (m4_usql...)
  python3 "$A/tools/godata.py" "$B/usql.wasm" "$C/nodata/usql.wasm" "$C/data.c"
  "$W/w2c2/w2c2" -t "$(nproc)" -f 500 "$C/nodata/usql.wasm" "$C/src/usql.c" 2>&1 | grep -v "skipping custom section" || true
  rm -f "$C/nodata/usql.wasm"
  touch "$C/.stamp"
fi

# ── obj ──────────────────────────────────────────────────────────────────────────────────────
O="$B/obj"
CFLAGS=("$OPT" -I"$W/w2c2" -I"$A/runtime" -I"$C/src" -I"$L/include" -DW2C2_EXTERNAL_MEMORY -DW2C2_RUNTIME_CHECKS=0)
if stage obj "$O/.stamp" "$C/.stamp" "$(newest "$A/runtime")" "$L/.stamp"; then
  mkdir -p "$O"
  # the translation: largest first, so that the long ones overlap; each C file goes once compiled
  # (the object stays: a run that stopped halfway goes on where it was)
  export CC O OPT
  export CFLAGS_STR="${CFLAGS[*]}"
  compile_one() {
    local f=$1 o
    o="$O/$(basename "$f" .c).o"
    [[ -f "$o" ]] && { rm -f "$f"; return 0; }
    # shellcheck disable=SC2086
    if "$CC" $CFLAGS_STR -c "$f" -o "$o.tmp" 2> "$o.log"; then
      mv "$o.tmp" "$o"; rm -f "$o.log" "$f"
    else
      echo "FAILED: $f (log: $o.log)" >&2; return 1
    fi
  }
  export -f compile_one
  n=$(ls "$C"/src/*.c 2>/dev/null | wc -l)
  echo "  compiling $n files, $JOBS at a time"
  ls -S "$C"/src/*.c | xargs -P "$JOBS" -I{} bash -c 'compile_one "$1"' _ {}
  "$CC" "${CFLAGS[@]}" -c "$C/data.c" -o "$O/data.o"
  for f in main wasi sqlite; do "$CC" -O2 -Wall "${CFLAGS[@]:1}" -c "$A/runtime/$f.c" -o "$O/rt-$f.o"; done
  touch "$O/.stamp"
fi

# ── link ─────────────────────────────────────────────────────────────────────────────────────
if stage link "$B/usql" "$O/.stamp"; then
  "$CC" -O2 -o "$B/usql.tmp" "$O"/*.o "$L/sqlite3.o" "$L/sqlite-shm.o" "$L/libz.a" "${LINK_FLAGS[@]}" \
    > "$B/link.log" 2>&1 || fail "$B/link.log" "link usql"
  mv "$B/usql.tmp" "$B/usql"
fi
if stage link "$B/c-sql" "$A/client/c-sql.c" "$CC"; then
  "$CC" -O2 -Wall -o "$B/c-sql" "$A/client/c-sql.c" "${LINK_FLAGS[@]}"
fi

# ── cpio ─────────────────────────────────────────────────────────────────────────────────────
if stage cpio "$OUT/$NAME.cpio" "$B/usql" "$B/c-sql" "$A/addon.json" "$(newest "$A/share")"; then
  python3 "$U/mkinitramfs.py" --overlay -o "$OUT/$NAME.cpio" \
    --file usr/bin/usql="$B/usql" --file usr/bin/c-sql="$B/c-sql" \
    --tree usr/share/doc/c-sql="$A/share/doc" \
    --tree etc/codex/skills/sql-databases="$A/share/skill" \
    --tree root/.claude/skills/sql-databases="$A/share/skill" \
    --tree root/.agent/skills/sql-databases="$A/share/skill"
  trap 'rm -f "$OUT/$NAME.cpio"' ERR
  rm -rf "$OUT/licenses"; mkdir -p "$OUT/licenses"
  cp "$A/../LICENSE" "$OUT/licenses/addon-$NAME-GPL-3.0.txt"
  cp "$S/LICENSE" "$OUT/licenses/addon-$NAME-usql-MIT.txt"
  cp "$G/LICENSE" "$OUT/licenses/addon-$NAME-go-BSD-3-Clause.txt"
  cp "$W/LICENSE" "$OUT/licenses/addon-$NAME-w2c2-MIT.txt"
  cp "$(echo "$L"/src/zlib-*)/LICENSE" "$OUT/licenses/addon-$NAME-zlib.txt"
  echo "SQLite $(sed -n 's/^#define SQLITE_VERSION *"\(.*\)"/\1/p' "$L/include/sqlite3.h"): public domain (https://sqlite.org/copyright.html)" \
    > "$OUT/licenses/addon-$NAME-sqlite-public-domain.txt"
  # every Go module in the program, with its license as it ships it
  (cd "$S" && GOOS=wasip1 GOARCH=wasm GOPROXY=off go list -deps -tags "$GO_TAGS" \
     -f '{{with .Module}}{{if not .Main}}{{.Path}} {{.Version}}{{end}}{{end}}' .) | sort -u | python3 -c '
import os, sys
cache, mods, rep = sys.argv[1], sys.argv[2], {}
lines = [l.split() for l in sys.stdin if l.strip()]
out = []
for mod, ver in lines:
    if not ver.startswith("v"):
        continue
    d = os.path.join(cache, mod + "@" + ver)
    if not os.path.isdir(d):
        continue
    lic = next((f for f in sorted(os.listdir(d)) if f.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE"))), None)
    text = open(os.path.join(d, lic), errors="replace").read().strip() if lic else "(no license file in the module)"
    out.append("=" * 78 + "\n" + mod + " " + ver + "\n" + "=" * 78 + "\n" + text + "\n")
print("The Go modules in usql (go list -deps), each with its license file.\n")
print("\n".join(out))
' "$GOMODCACHE" "$B/mods" > "$OUT/licenses/addon-$NAME-go-modules.txt"
fi
ls -l "$OUT/$NAME.cpio" | awk '{print "  " $NF, $5}'
