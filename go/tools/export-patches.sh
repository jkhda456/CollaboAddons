#!/usr/bin/env bash
# Writes patches/go/*.patch from the working tree build/goroot (the src stage's: a git repository
# whose first commit, "pristine", is the Go source as released): what has changed there since, by
# area, each with its description below. Then the tree is committed as it is ("patched"), which is
# what the src stage would make of the new patches, and the src stage is marked up to date: for
# working on the port, edit build/goroot, run this, then ./build.sh (from the toolchain stage on).
set -euo pipefail
export LC_ALL=C
A="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
G="$A/build/goroot"
P="$A/patches/go"
cd "$G"
base="$(git rev-list --max-parents=0 HEAD)"
# new files, so that git diff shows them (the generated z*.go of make.bash stay out)
git ls-files --others --exclude-standard -- src go.env |
  { grep -v -e '/z[a-z]*\.go$' -e '^src/cmd/dist/dist$' || true; } | xargs -r git add -N --
mkdir -p "$P"
rm -f "$P"/*.patch
patch_of() { # NAME DESCRIPTION PATH... (the tests are 0006's)
  local name=$1 desc=$2; shift 2
  { printf '%s\n\n' "$desc"; git diff "$base" -- "$@" ':!*_test.go'; } > "$P/$name.patch"
}

patch_of 0001-guest-modules "Go's wasip1/wasm modules as collaboCore guest programs (cmd/link, cmd/internal/obj/wasm).

The guest runs a WebAssembly module whose only imports are linux.syscall (and get_thread_area,
copy_siginfo) and a shared env.memory with a maximum, entered at _start, with an exported
__indirect_function_table through which the kernel starts threads, vfork children and signal
handlers (one i32 argument). So the linker:
- imports the memory (shared, 64 Ki pages at most) instead of defining it, and exports it and
  the table;
- writes the data as passive segments (and a DataCount section), which a synthesized _start
  (collabo_start) copies into memory with memory.init and drops before calling _rt0_wasm_wasip1:
  an instance made on the same memory (a vfork child) must not overwrite it with them again;
- keys the host imports by the symbol called, so raw functions can call one directly.
cmd/internal/obj/wasm assembles two raw functions outside Go's ABI (no PC_B, the parameter as
R0, their own locals): runtime.collaboSigtramp (a signal's handler) and syscall.collaboForkChild
(the vfork child), whose Calls to the import become R_WASMIMPORT relocations." \
  src/cmd/link/internal/wasm/asm.go src/cmd/internal/obj/wasm/wasmobj.go

patch_of 0002-runtime "runtime: wasip1 on the guest's Linux system calls (linux.syscall).

- os_wasip1.go: exit_group, write, clock_gettime/clock_nanosleep (time64), getrandom,
  sched_yield, arguments and environment from the kernel (wasm_get_args), the CPUs a program may
  run on (sched_getaffinity) for runtime.NumCPU; GOMAXPROCS stays 1 (one thread: cgroup_stubs.go,
  proc.go).
- Signals (os_wasm.go's stubs are js's now, os_js.go): rt_sigaction with a raw handler
  (collaboSigtramp, rt0_wasip1_wasm.s) that only marks the signal; netpoll and beforeIdle hand
  the marked ones to os/signal (sigsend). What Go does on Linux with a signal the program has
  not asked for (sigtab_linux_generic.go): SIGUSR1, SIGPIPE, SIGALRM, ... caught and dropped;
  SIGQUIT, SIGABRT, SIGSEGV, ... caught, the goroutines' stacks printed and exit 2; SIGINT,
  SIGTERM, ... left to their default; one that signal.Stop let go of between its arrival and
  its delivery sent again (Linux's handler would have taken it at once); a broken stdout or
  stderr dies of SIGPIPE unless the program wants it (os_sigpipe).
- netpoll_wasip1.go: ppoll over the armed descriptors, a signal interrupting it; no pointers
  written where there may be no P (no write barriers).
- lock_wasip1.go: a goroutine waiting on a note without a timeout (signal_recv) is parked and
  counted as a netpoll waiter, so an idle program blocks in ppoll rather than spinning;
  notewakeup queues it for netpoll/beforeIdle.
- syscall.collaboSleep (time.Sleep) for syscall.Wait4 and blocking reads and writes." \
  src/runtime

patch_of 0003-syscall-os "syscall, os, os/exec, internal/poll, internal/syscall/unix, time: the guest's Linux files and processes.

- syscall/linux_wasip1.go: Syscall/RawSyscall over the linux.syscall import, the SYS_* numbers
  (asm-generic, 32-bit, time64), Linux's flag values; tables_wasip1.go: Linux's errno numbers and
  messages; Linux's signal numbers (WASI's lack SIGSTKFLT). A read or write that would block on
  a descriptor in blocking mode (NewFile, after File.Fd) waits polling with sleeps, so that the
  program's other goroutines go on (they share its one thread).
- fs_wasip1.go: open(at) with O_CLOEXEC always, statx (Stat_t.Mode is st_mode), getdents64 as
  WASI dirents (os/dirent_wasip1.go unchanged), chmod/chown/utimensat/rename/link/symlink/readlink,
  the real working directory (getcwd, chdir, fchdir), pipes, dup, flock, truncate, _llseek.
  stdin, stdout and stderr are non-blocking only as this program sees them (ppoll before read),
  never on their shared file descriptions. The tests of WASI's path joining are gone with it.
- syscall_wasip1.go: Linux's wait status, SysProcAttr (Setsid, Setpgid, Setctty, Noctty,
  Foreground, Chroot, Credential), ids, Getpgrp, kill, umask, prlimit64 (rlimit.go: the
  open-files limit raised at start, put back for exec), uname, ReadDirent; net_wasip1.go: real sockets (inet,
  inet6, unix: socket, bind, listen, accept4, connect, recvfrom/sendto, recvmsg/sendmsg, options).
- exec_wasip1.go, asm_wasip1_wasm.s: fork/exec as vfork (clone CLONE_VM|CLONE_VFORK) of a raw
  child function that makes the system calls the parent wrote down (session, group, terminal,
  signal mask, chdir, the descriptors as forkAndExecInChild1 shuffles them, execve) and reports
  a failure's errno; Wait4 polls with WNOHANG, sleeping, so the program's goroutines go on.
- os: permissions and file types from st_mode, paths as given, pipes, Executable (/proc/self/exe),
  close-on-exec, sticky bits as Linux, regular files and directories kept out of the poller (as
  epoll refuses them), os.Root's mkdir of \"symlink/\" as on Linux; os/exec's LookPath as on
  Unix; poll's dup and Fchdir real.
- internal/syscall/unix: the *at calls, faccessat2 (Eaccess), fchmodat2 (Fchmodat's flags),
  fcntl, sendto/sendmsg with no address.
- time: the local zone and the tz database as on Unix (TZ, /etc/localtime, /usr/share/zoneinfo,
  then \$GOROOT/lib/time/zoneinfo.zip) instead of WASI's UTC." \
  src/syscall src/internal/syscall/unix src/internal/poll src/os src/time

patch_of 0004-net "net, crypto/x509: real sockets on wasip1 (the guest's TCP, UDP, Unix and raw sockets).

From the c-sql add-on's patch (its patches/go/0001-wasip1-sockets.patch), on this port's syscall
sockets: net/sock_wasip1.go dials and listens as sock_posix.go does on Unix, with SOCK_NONBLOCK
and the net poller, through net's test hooks (socktest installed on wasip1 too:
main_unix_test.go); the datagram and message calls and dup on real sockets; the fake network of
net_fake.go stays for a kernel without sockets (ENOSYS) and for js (net_fake_js.go).
file_wasip1.go: FileConn, FileListener and FilePacketConn as file_posix.go makes them (the
socket's family, type and addresses from the kernel). crypto/x509: Linux's certificate files
(root_wasip1.go)." \
  src/net src/crypto/x509

patch_of 0005-cmd-go "cmd/go, go.env, internal/testenv: the go command in the guest.

- go.env: GOTOOLCHAIN=local (no release has a toolchain for this guest to switch to).
- cfg: -p defaults to the CPUs on wasm, where each build is a process of its own and a Go
  program has one thread (GOMAXPROCS is 1).
- cache: a new build cache starts with the entries of \$GOROOT/pkg/cache, if there is one (hard
  links, copies on another file system), and its last trim now: collaboCore's distribution has
  the standard library compiled there, as every guest session starts with an empty home.
- lockedfile: flock on wasip1; base: ETXTBSY; modfetch: EROFS is Linux's 30.
- internal/testenv: wasip1 can exec (no probe by running the test binary)." \
  go.env src/cmd/go src/internal/testenv

desc="Go's own tests of the ported packages, for the guest (tests/std.sh runs them there).

- The Unix tests of what the port has, on wasip1 too: os (processes, environment, getwd, pipes and
  SIGPIPE, deadlines, raw conns), os/exec (exec_unix, exec_posix, lp_unix), os/signal (all of
  signal_test.go), syscall (process groups and terminals, dirent, rlimit), net (raw conns,
  FileConn and FileListener, dial, sendfile).
- WASI's skips gone where the guest has the feature: chmod, chown and permissions, pipes, signals,
  absolute symlinks, os.Root's consistency with the plain calls (no path cleaning), Dialer.Control,
  unnamed and unlinked Unix sockets, sendfile from pipes, the TZ tests of time, crypto/tls's
  second Close of a connection.
- What the tests expect of Linux, expected of wasip1 too: os.Root's trailing slashes on symlinks,
  long paths in RemoveAll, regular files not pollable, abstract Unix sockets.
- One skip: TestReadNonblockingFd (stdin is always in the poller here, so a read of it waits
  rather than returning EAGAIN when the program has set O_NONBLOCK itself).
- syscall: the test exports for wasip1 are Linux's (Tcgetpgrp, Tcsetpgrp), WASI's path joining
  tests are gone with it; net: socktest's hooks on wasip1 (main_unix_test.go, main_wasm_test.go
  js's only), no FileConn tests of WASI's preopened sockets (file_wasip1_test.go)."
{ printf '%s\n\n' "$desc"; git diff "$base" -- 'src/*_test.go'; } > "$P/0006-tests.patch"

# everything changed is in one of them
all="$(git diff "$base" --name-only -- src go.env | { grep -v -e '/z[a-z]*\.go$' || true; } | sort)"
covered="$(cat "$P"/*.patch | sed -n 's|^diff --git a/\([^ ]*\) .*|\1|p' | sort)"
missing="$(comm -23 <(echo "$all") <(echo "$covered"))"
[[ -z "$missing" ]] || { echo "not in any patch:" >&2; echo "$missing" >&2; exit 1; }
wc -l "$P"/*.patch

# the tree as the patches make it: the src stage's output
git add -u -- src go.env
git diff --cached --quiet || git commit -q -m "patched (exported)"
[[ -e "$A/build/src.stamp" ]] && touch "$A/build/src.stamp"
echo "build/goroot committed; ./build.sh goes on from the toolchain stage"
