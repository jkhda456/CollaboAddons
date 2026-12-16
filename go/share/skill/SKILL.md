---
name: go
description: Write, build, run, test, vet, format and benchmark Go code in this sandbox with Go 1.27.5 (`go build`, `go run`, `go test`, `go vet`, `gofmt`, `go mod`/`go get` from proxy.golang.org, `go generate`, `go install`, cross-compiling with GOOS/GOARCH). Use when the user wants Go code written or changed and checked, a Go project built or its tests run, a Go tool or library tried out, or a binary built for another platform.
---

# Go in this sandbox

`go` (Go 1.27.5) is on PATH, GOROOT `/usr/lib/go`. Full guide: `/usr/share/doc/go/AGENTS.md` —
read it before anything unusual (network, cross-compiling, caches, limits).

## Steps

1. In the project: `go version`, `cat go.mod` (a `go` line above 1.27.5 fails: `GOTOOLCHAIN=local`;
   lower it if the code allows). New code: `go mod init example.com/NAME`.
2. Dependencies: `go mod tidy` / `go get MODULE@VERSION` need the network to `proxy.golang.org`
   and `sum.golang.org`; without it, `-mod=vendor` or a filled module cache.
3. Build and run: `go build -o app . && ./app` or `go run .` — binaries built here are programs of
   this sandbox (its files, processes, sockets, signals) and run directly.
4. Check: `go vet ./...`, `gofmt -l .` (`gofmt -w .` to fix), `go test ./...` (`-v`, `-run`,
   `-count=1`, `-cover`; benchmarks with a fixed `-benchtime 100x`).
5. Report what was built and run, the exact commands, and test results (failures verbatim).

## Notes

- `GOOS=wasip1 GOARCH=wasm` (the default here) means this sandbox, not a WASI runtime; for another
  platform set GOOS/GOARCH (`linux/amd64`, `windows/amd64`, `darwin/arm64`, ...): those binaries
  do not run here. No cgo, no `-race`, no `-fuzz` (seed corpora run as tests).
- One thread, no preemption: goroutines switch when one blocks or calls `runtime.Gosched()`; a
  goroutine spinning on a flag hangs the program.
- The first build of a session is quick (the standard library comes precompiled); compiling is
  ~10x slower than a desktop, so prefer `go build`/`go test` of the packages that changed over
  `./...` in a large repository. `go tool pprof`/`nm`/`objdump`/... are built on first use.
- Caches live in the home (lost with the session); `GOCACHE`/`GOMODCACHE` in a mounted folder
  keep them.
