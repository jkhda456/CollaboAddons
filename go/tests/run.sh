#!/usr/bin/env bash
# Checks for the go add-on, in the guest (test_guest.py, guest.sh): the go command and its tools
# built for the guest — go version/env, the first build of a session from the seeded standard
# library, go run, a program of the port's system calls (expected/smoke.txt: what it prints on
# Linux), go generate, build, test (-v, -bench, -cover, cached), install, vet, gofmt and go fmt, go
# doc, go list, errors (compile, panic, deadlock, exit codes), stdin, cross-compiling (linux/amd64,
# windows/arm64, js/wasm) and a tool built on demand (go tool nm). Offline; NET=1 adds a module from
# proxy.golang.org and HTTPS. STD=1 runs Go's own tests of the ported packages instead (std.sh).
#
# The guest is the packaged runtime (dist/runtime/collabo-core-<platform>, COLLABO_RUNTIME) with
# out/go.cpio (GO_CPIO); GO_ENGINE picks another engine.
set -euo pipefail
T="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [[ -n "${STD:-}" ]]; then exec "$T/std.sh" "$@"; fi
exec python3 "$T/test_guest.py" "$@"
