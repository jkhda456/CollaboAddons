# Go in this sandbox

The sandbox has **Go 1.27.5**: the go command and its tools (`go`, `gofmt`; `compile`, `link`,
`asm`, `cover`, `vet`, ... in `go env GOTOOLDIR`) built for the guest, with Go's whole source tree
as GOROOT (`/usr/lib/go`). Use it as Go anywhere: `go build`, `go run`, `go test`, `go vet`,
`gofmt`, `go mod`, `go get`, `go generate`, `go install`, `go doc`, `go list`, `go tool`.

## What "wasip1/wasm" means here

`go env GOOS GOARCH` says `wasip1 wasm`, and that is what the go command builds by default — but
here wasip1 is **this sandbox's Linux**, not WASI: a program built in the guest (or for it) is a
guest program like any other, run directly (`./prog`). It sees the real file system, permissions
and owners, the working directory, `os/exec` (with pipes, `Dir`, `Env`, `ExtraFiles`, process
groups), signals (`os/signal`, `Process.Signal`), TCP, UDP and Unix sockets (`net`, `net/http`,
TLS with the guest's CA certificates), `os.Executable`, the host name, environment and arguments.
Time zones as on Linux (`TZ=Asia/Seoul`, `time.LoadLocation`): the guest has no tz database, so
they come from Go's own, `/usr/lib/go/lib/time/zoneinfo.zip`, which a program finds through the
GOROOT it was built with; one built with `-trimpath` needs `import _ "time/tzdata"`.

- A program built here does **not** run on a WASI runtime (wasmtime, wazero, ...), and a WASI
  program built elsewhere is not a guest program. To build for another platform, say so:
  `GOOS=linux GOARCH=amd64 go build`, `GOOS=windows`, `GOOS=darwin GOARCH=arm64`, `GOOS=js
  GOARCH=wasm` all work (pure Go: `CGO_ENABLED=0`), but those binaries cannot run in the guest.
- One thread per program: `GOMAXPROCS` is 1, as on js/wasm, and goroutines are not preempted:
  they switch where one blocks (channels, locks, I/O, sleeps, system calls) or calls
  `runtime.Gosched()`. Servers, pipelines and timers work as usual; a goroutine that computes
  without blocking keeps the others (and timers) waiting until it does, and a loop that spins on
  a flag another goroutine sets never ends. Builds still run in parallel: the go command starts
  one compiler process per CPU.
- No cgo (`import "C"`), no `-race`, `-msan`, `-asan`, no `go test -fuzz` (seed corpora of fuzz
  targets still run as tests), no plugins, no Delve.

## Speed

The standard library is compiled in advance (`/usr/lib/go/pkg/cache`, copied into a new build
cache at its first use), so a session's first `go build` of a small program takes seconds, not
the minute that compiling `runtime`, `fmt`, `os`, `net/http` ... would take. Code compiles about
ten times slower than on a desktop, and runs a few times slower. Building for another platform
compiles the standard library for it once (a minute or two), then that is cached too.

The build cache (`~/.cache/go-build`) and the module cache (`~/go/pkg/mod`) live in the guest's
home, which a new session starts without. To keep them between sessions, put them in a mounted
folder: `export GOCACHE=/work/.cache/go-build GOMODCACHE=/work/.cache/go-mod` (a new GOCACHE is
also filled from the precompiled standard library).

## Modules and the network

Modules come from the Go module mirror: `GOPROXY=https://proxy.golang.org,direct` and
`GOSUMDB=sum.golang.org` (the defaults), through the guest's network and its policy — allow
`proxy.golang.org` and `sum.golang.org`. The `direct` fallback needs git and the module's own
host. Offline: `go mod vendor` in a folder with the network, `-mod=vendor`; or `GOFLAGS=-mod=mod
GOPROXY=off` with a filled module cache; `GOFLAGS=-mod=vendor` for vendored projects.

`GOTOOLCHAIN=local`: there is no other toolchain to switch to, so a `go.mod` that needs a newer Go
(`go 1.28`) is an error; lower its `go` line or `toolchain` line if the code allows.

## Recipes

```sh
go mod init example.com/app            # a new module
go get golang.org/x/text@latest        # a dependency (network)
go build -o app . && ./app             # build and run
go run .                               # or both at once
go test ./...                          # tests; -v, -run REGEX, -count=1 (no cached results)
go test -bench . -benchtime 100x       # benchmarks (fixed iterations: the guest's clock is coarse)
go test -cover ./...                   # coverage; -coverprofile c.out, go tool cover -func c.out
go vet ./... && gofmt -l .             # checks; gofmt -w . to format
GOBIN=$PWD/bin go install ./cmd/...    # install commands (default GOBIN: ~/go/bin, not on PATH)
GOOS=linux GOARCH=arm64 go build -o app-linux .   # for another platform (not runnable here)
```

`go tool pprof`, `trace`, `nm`, `objdump`, `addr2line`, `test2json`, `covdata`, ... are not in the
distribution (as in Go's own releases): `go tool NAME` builds one the first time (half a minute
to a minute), then it is cached.

## When something fails

- `exec format error` running a binary: it was built for another GOOS/GOARCH.
- `go: go.mod requires go >= 1.28 (running go 1.27.5; GOTOOLCHAIN=local)`: see above.
- `dial tcp: lookup proxy.golang.org ...` or a refused connection: the network policy does not
  allow the module mirror; vendor the modules or ask for the hosts to be allowed.
- `tls: failed to verify certificate`: the guest has no CA bundle
  (`/etc/ssl/certs/ca-certificates.crt` or `/etc/ssl/cert.pem`); `SSL_CERT_FILE` names another.
- A program or test that hangs with a busy goroutine: it spins waiting for another goroutine,
  which never gets to run (no preemption, above); make it block (a channel, `sync.WaitGroup`) or
  call `runtime.Gosched()` in the loop.
