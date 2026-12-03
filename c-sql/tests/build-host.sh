#!/usr/bin/env bash
# usql and c-sql built for this machine from the same source as the add-on (build/src, which
# ../build.sh prepares), for tests/test_guest.py to compare the guest's output with: build/host.
# SQLite is github.com/mattn/go-sqlite3 here (cgo, clang-19), the driver the add-on's
# go/go-sqlite3 stands in for. FORCE=1 rebuilds.
set -euo pipefail
A="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
B="$A/build"
H="$B/host"
[[ -f "$B/src/.stamp" && -x "$B/go/bin/go" ]] || { echo "run ../build.sh first (build/src, build/go)" >&2; exit 1; }
if [[ -z "${FORCE:-}" && -x "$H/usql" && -x "$H/c-sql" && "$H/usql" -nt "$B/src/.stamp" && "$H/c-sql" -nt "$A/client/c-sql.c" ]]; then
  exit 0
fi
mkdir -p "$H/tmp"
export GOTMPDIR="$H/tmp" TMPDIR="$H/tmp"
export GOROOT="$B/go" PATH="$B/go/bin:$PATH" GOMODCACHE="$B/gomod" GOCACHE="$H/gocache" GOTOOLCHAIN=local \
       GOFLAGS="-modcacherw -trimpath" GOTELEMETRY=off
cp "$B/src/go.mod" "$H/go.host.mod"
cp "$B/src/go.sum" "$H/go.host.sum"
(cd "$B/src" && go mod edit -modfile "$H/go.host.mod" -dropreplace github.com/mattn/go-sqlite3)
echo "  usql for $(uname -m) (cgo SQLite)"
(cd "$B/src" && CGO_ENABLED=1 CC=clang-19 go build -modfile "$H/go.host.mod" \
   -tags "no_duckdb no_odbc no_moderncsqlite timetzdata sqlite_math_functions" \
   -ldflags "-s -w -X github.com/xo/usql/text.CommandVersion=${USQL_VERSION:-0.21.6+main}" -o "$H/usql" .)
clang-19 -O2 -Wall -o "$H/c-sql" "$A/client/c-sql.c"
go clean -cache
rm -rf "$H/gocache" "$H/tmp"
