# go add-on

The Go toolchain in the sandbox, for agents that write Go: **Go 1.27.5** (the release; the source is
the one in `/mnt/utm/original/go-1.27.5`, the same files as the official `go1.27.5.src.tar.gz`)
built for the guest — the go command, gofmt and the tools a build runs (compile, link, asm, cgo,
cover, vet, fix, preprofile) as WebAssembly programs of the guest, with Go's whole tree as GOROOT.
They build programs **for the guest** by default: `GOOS=wasip1 GOARCH=wasm` is made to mean this
sandbox's Linux (below), so what `go build` writes runs here like any guest program, with the
guest's files, processes, signals and network. Other platforms are a `GOOS`/`GOARCH` away, as
anywhere.

```
$ go mod init example.com/app && go get golang.org/x/text@latest
$ go build -o app . && ./app
$ go test -v -cover ./... && go vet ./... && gofmt -l .
$ go run . &  curl localhost:8080        # net/http servers and clients, TLS
$ GOOS=linux GOARCH=amd64 go build -o app-linux .
```

| In the image | |
|---|---|
| `/usr/lib/go` | GOROOT: the distribution as Go's release process packs it (`make.bash -distpack`: `bin/go`, `bin/gofmt`, `pkg/tool/wasip1_wasm/{asm,cgo,compile,cover,fix,link,preprofile,vet}`, `src`, `lib`, `misc`, `api`, `test`, `go.env` with `GOTOOLCHAIN=local`) |
| `/usr/lib/go/pkg/cache` | the standard library compiled for the guest, with its vet facts (147 MB): a new build cache starts with these entries, so a session's first build compiles only its own packages |
| `/usr/bin/go`, `/usr/bin/gofmt` | links to them |
| `/usr/share/doc/go/AGENTS.md` | the agents' guide; the same as a skill for agent, Claude Code and Codex (`~/.agent/skills/go`, `~/.claude/skills/go`, `/etc/codex/skills/go`; `share/skill/SKILL.md`) |

The image is 474 MB (107 MB compressed): Go's distribution 324 MB, the seed 147 MB. The engine
serves it read-only (virtio-fs): only the files a command reads come into the guest's memory.
`go tool pprof`, `trace`, `nm`, `objdump` and the other tools Go's releases leave out are built by
`go tool` the first time (into the build cache), as with an official Go.

## Turning it on

```json
"addons": {"go": true}
```

or `--addon-dir addons/go/out --addon go` on the engine's command line. It has no settings. Modules
come through the guest's network and its policy: allow `proxy.golang.org` and `sum.golang.org`
(Go's defaults, `GOPROXY` and `GOSUMDB`). TLS takes the guest's CA certificates (the Python
image's `/etc/ssl/certs/ca-certificates.crt` or the tools image's `/etc/ssl/cert.pem`).

## wasip1 is the guest

Go has two WebAssembly ports, js/wasm (browsers, Node) and wasip1/wasm (WASI preview 1: a
capability-based sandbox with no processes, no sockets but preopened ones, no signals, no working
directory, no permissions). The guest runs neither: its programs are WebAssembly modules that import
only `linux.syscall` (Linux's system calls, by number) and a shared memory, and that the kernel
starts threads, vfork children and signal handlers in through their function table. Rather than a
third port (a new GOOS would need every package's build tags and every tool's tables), this one
keeps the name wasip1 and changes what it is (`patches/go`):

- **cmd/link, cmd/internal/obj/wasm** (0001): the module imports `env.memory` (shared, at most 4 GiB)
  instead of defining it, exports it and `__indirect_function_table`, and keeps its data in passive
  segments that its `_start` copies in (a vfork child is a second instance on the same memory,
  which must not overwrite it). Two raw functions, outside Go's calling convention, are assembled
  for the kernel to call: the signal handler and the vfork child.
- **runtime** (0002): exit, write, clocks, sleeps, randomness, arguments and environment
  (`wasm_get_args`), `NumCPU` from the affinity mask; signals with `rt_sigaction` (the handler
  marks them; the scheduler hands them to os/signal) and Go's default handling of each as on
  Linux (SIGUSR1, SIGPIPE, ... ignored unless asked for, SIGQUIT and the like a goroutine dump
  and exit 2, SIGINT and SIGTERM fatal); the net poller on `ppoll`; a goroutine waiting for
  signals parks instead of spinning. One thread: `GOMAXPROCS` is 1; a read or write on a
  descriptor in blocking mode waits by polling, so that the other goroutines go on.
- **syscall, os, os/exec, internal/poll, internal/syscall/unix, time** (0003): Linux's errno and
  signal numbers and system calls for files (`openat`, `statx`, `getdents64`, permissions, owners,
  times, links, `fchmodat2`), the real working directory, pipes, `dup`, `flock`, ids, `kill`,
  rlimits (the open-files limit raised at start, as Go does on Unix); processes as `vfork`
  children that set up their descriptors, session, process group, user and groups
  (`Credential`) and terminal, then `execve`, as Linux's `forkAndExecInChild1` does; `Wait4`
  without blocking the program's other goroutines. Time zones as on Unix (`TZ`,
  `/etc/localtime`, then Go's `lib/time/zoneinfo.zip`) where WASI's Go has UTC only.
- **net, crypto/x509** (0004): real TCP, UDP, Unix and raw sockets (the c-sql add-on's socket layer
  for usql, on this port's system calls), `FileConn`/`FileListener` of inherited sockets, `localhost`
  without an `/etc/hosts` (the base image has none), Linux's certificate files.
- **cmd/go, go.env, internal/testenv** (0005): `-p` is the number of CPUs (builds are processes;
  a Go program has one thread), a new build cache is seeded from `$GOROOT/pkg/cache`, `flock` for
  the module cache's locks, `GOTOOLCHAIN=local`; tests know wasip1 can exec.
- **Go's tests** (0006): the Unix tests of os, os/exec, os/signal, syscall and net built for
  wasip1 as well, and WASI's skips (no chmod, owners, pipes, signals, `Dialer.Control`, ...) gone,
  so that the port is tested where Linux is (`STD=1` below).

What does not work, as on js/wasm or for want of a guest facility: cgo, `-race`/`-msan`/`-asan`,
`go test -fuzz` (its workers share memory through mmap; the seed corpora run as tests), plugins
and `-buildmode=c-shared`, Delve; goroutines are not preempted (no sysmon on wasm: one that
computes without blocking holds up the others); stdin, stdout and stderr are always in the poller
(a program that sets O_NONBLOCK on stdin itself still sees its reads wait, not EAGAIN). A binary
built here does not run on a WASI runtime, nor does a WASI program from elsewhere run here.

## How it is built

```sh
addons/go/build.sh          # or: python3 addons/build.py build go
```

Stages (each skipped when up to date): `dl` (the pinned downloads, `sources.lock`), `bootstrap` (the
official Go 1.27.5 for this machine), `src` (GO_SRC, default `/mnt/utm/original/go-1.27.5`, or the
source tarball when it is not there, copied to `build/goroot` with `patches/go/*.patch`: a git
repository, commit "pristine" the release), `toolchain` (`make.bash -distpack` with
`GOOS=wasip1 GOARCH=wasm`, as Go's release builds make a cross-compiled distribution), `seed` (the
standard library compiled for the guest by this machine's go command: a release's tools name
themselves by its version and action IDs do not depend on the host, so the guest's go command finds
these entries under the keys it computes), `cpio`. About 7 minutes from scratch (the copy from the
shared folder is most of it), ~1.6 GB in `build/`. `./build.sh verify-src` compares GO_SRC with the
official tarball. The go commands of the build see none of this machine's Go settings (their own
`GOCACHE`, `GOENV=off`, no downloads).

Working on the port: edit `build/goroot`, run `tools/export-patches.sh` (the patches by area, each
with its description; the tree committed as the src stage would make it), then `./build.sh`. A
change in `build/goroot` that is not in the patches stops the src stage (`FORCE=src` drops it).

## Checks

```sh
addons/go/tests/run.sh          # in the guest, offline (~4 min)
NET=1 addons/go/tests/run.sh    # + a module from proxy.golang.org, HTTPS
STD=1 addons/go/tests/run.sh    # Go's own tests of the ported packages in the guest (tests/std.sh)
```

`tests/run.sh` boots one guest with the add-on and an empty home (as a session starts) and checks
each step's output: `go version`/`go env`; the first build of a session (only `main` compiled: the
standard library comes from the seed); `go run`; a program of the port's system calls
(`tests/src/smoke`: files, permissions, umask, links, times, the working directory, `os.Root`,
`os/exec` with stdin, `Dir`, `Env`, `ExtraFiles`, signals to children, kills, contexts, process
groups, pipes with deadlines, 100 sleeping goroutines, tickers, signals to itself and from another
process, ignored signals, time zones and `TZ`, HTTP, UDP, Unix sockets, refused connections,
`localhost`), which prints what it prints on Linux built by the official Go
(`tests/expected/smoke.txt`); `go generate`,
`build`, `test` (`-v` with subtests, parallel tests, examples and fuzz seeds, `-bench`, `-cover`,
cached results), `install`, `vet` (a printf mistake found), `gofmt`/`go fmt`, `go doc`, `go list`,
a compile error, a panic, a deadlock and an exit status as Go reports them, stdin through `go run`,
cross-compiling for linux/amd64, windows/arm64 and js/wasm, and `go tool nm` built on demand.

`STD=1` builds the tests of syscall, os, os/exec, os/signal, os/user, io, io/fs, path/filepath,
internal/poll, internal/syscall/unix, net, net/http, net/netip, crypto/x509, crypto/tls, time,
context, sync, runtime/debug, bufio, flag and testing for the guest and runs each in its directory
of the add-on's GOROOT, `-test.short -test.v`, with the Unix tests of os, os/exec, os/signal,
syscall and net that the port makes possible (0006). All 22 pass: 2,190 top-level tests, 118
skipped by the tests themselves (`-short`, no external network or IPv6 in the guest, running as
root, FIPS mode, Windows-only, one Linux-only, and os's `TestReadNonblockingFd`, which 0006
skips: stdin is in the poller here), and one on purpose: net/http's
`TestCmdGoNoHTTPServer` runs `go tool nm` on the go command, and Go's nm reads no WebAssembly.
About 5 minutes; each package's whole output stays in `build/std`.

## License

The add-on's own work is GPL-3.0-only (`../LICENSE`). Go keeps its license (BSD-3-Clause, with
Google's patent grant), in `out/licenses`; what Go vendors (`src/vendor`, `src/cmd/vendor`) has
its licenses beside it in the image.
