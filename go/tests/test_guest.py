#!/usr/bin/env python3
"""The go add-on in the guest: guest.sh runs every step in one machine (tests/ at /work, an empty
home, no network), this script checks what each printed. Run by tests/run.sh.

The guest is the packaged runtime (COLLABO_RUNTIME, default dist/runtime/collabo-core-<platform>)
with out/go.cpio (GO_CPIO); GO_ENGINE picks another engine. NET=1 adds the steps with the network
(allowed to proxy.golang.org and sum.golang.org): a module from the Go module mirror, HTTPS.

expected/smoke.txt is what tests/src/smoke prints on Linux (built natively by the official Go
1.27.5), but for its first three lines: the platform, GOMAXPROCS (1 here) and the binary's name.
"""
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import time

T = os.path.dirname(os.path.abspath(__file__))
A = os.path.dirname(T)
ROOT = os.path.dirname(os.path.dirname(A))
PLATFORM = {("Linux", "x86_64"): "linux-x64", ("Linux", "aarch64"): "linux-arm64",
            ("Darwin", "arm64"): "darwin-arm64", ("Darwin", "x86_64"): "darwin-x64"}.get(
                (platform.system(), platform.machine()), "linux-x64")
RT = os.environ.get("COLLABO_RUNTIME") or os.path.join(ROOT, "dist/runtime/collabo-core-" + PLATFORM)
ENGINE = os.environ.get("GO_ENGINE") or os.path.join(RT, "bin/collabo-core-engine")
CPIO = os.environ.get("GO_CPIO") or os.path.join(A, "out/go.cpio")
NET = bool(os.environ.get("NET"))
R = re.compile

# what each step prints, line for line (a compiled regular expression: matched against the line)
EXPECTED = {
    "tools": ["go version go1.27.5 wasip1/wasm", "/usr/lib/go", "wasip1", "wasm", "wasip1", "wasm", "0", "local",
              "/tmp/gotest/home/.cache/go-build", "/usr/bin/gofmt", "seed: yes"],
    "first_build": ["hello, world", "compiled: 1", "cache trimmed: now"],
    "hello_run": ["hello, world"],
    "smoke": open(os.path.join(T, "expected/smoke.txt")).read().splitlines(),
    "generate": ["package main", "const Generated = 42"],
    "build_run": ["fib: 6765", "embedded: from data.txt", "generated: 42"],
    "test_pkgs": [R(r"\?\s+example\.com/proj/cmd/app\s+\[no test files\]"), R(r"ok\s+example\.com/proj/calc\s+[0-9.]+s")],
    "test_verbose": ["=== RUN   TestDiv", "=== PAUSE TestDiv", "=== CONT  TestDiv", "=== RUN   TestDiv/exact",
                     "--- PASS: TestDiv", "    --- PASS: TestDiv/exact", "=== RUN   FuzzAdd", "=== RUN   FuzzAdd/seed#0",
                     "=== RUN   FuzzAdd/seed#1", "--- PASS: FuzzAdd", "    --- PASS: FuzzAdd/seed#0",
                     "    --- PASS: FuzzAdd/seed#1", "=== RUN   ExampleAdd", "--- PASS: ExampleAdd", "PASS",
                     R(r"ok\s+example\.com/proj/calc")],
    "test_bench": ["goos: wasip1", "goarch: wasm", R(r"BenchmarkFib\s+200\s+N ns/op"), "PASS",
                   R(r"ok\s+example\.com/proj/calc")],
    "test_cover": [R(r"ok\s+example\.com/proj/calc\s+coverage: 57\.1% of statements")],
    "test_cached": [R(r"ok\s+example\.com/proj/calc\s+\(cached\)")],
    "install": ["fib: 5", "embedded: from data.txt", "generated: 42"],
    "vet": ["vet proj: clean",
            R(r"(\./)?bad\.go:5:41: fmt\.Sprintf format %d has arg \"not a number\" of wrong type string"),
            "vet exit 1"],
    "fmt": ["u.go", "package main", "", "import \"fmt\"", "", "func main() { fmt.Println(\"unformatted\") }",
            "go fmt: ok"],
    "doc": ["package fmt // import \"fmt\"", "", "func Println(a ...any) (n int, err error)"],
    "list": ["example.com/proj/calc", "example.com/proj/cmd/app", "calc Package calc is the checks' library."],
    "errors": ["# command-line-arguments", R(r"\./c\.go:3:20: undefined: undefinedName"), "compile exit 1",
               "panic: boom", "panic exit 1", "fatal error: all goroutines are asleep - deadlock!",
               "exit status 3", "exit exit 1"],
    "stdin": ["read: one", "read: two", "lines: 2"],
    "cross": [" 177 E L F", " M Z", " \\0 a s m"],
    "tool_ondemand": [R(r"\s*[0-9a-f]+ T main\.main")],
    "modules": ["go: creating new go.mod: module example.com/m", "go: to add module requirements and sums:",
                "\tgo mod tidy", "go: downloading golang.org/x/text v0.20.0", "go: added golang.org/x/text v0.20.0",
                "Hello Modules", "2"],
    "https": [R(r'https: 200 \{"Version":"v0\.20\.0","Time":"[0-9TZ:-]+".*\}')],
}
# fmt's blank lines count: they are compared as they are
KEEP_BLANK = {"fmt", "doc"}

fails = []


def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + ("" if ok or not detail else "\n" + detail))
    if not ok:
        fails.append(name)


def addon_dir():
    d = tempfile.mkdtemp(prefix="go-addon-")
    os.symlink(os.path.abspath(CPIO), os.path.join(d, "go.cpio"))
    shutil.copyfile(os.path.join(A, "addon.json"), os.path.join(d, "go.json"))
    return d


def guest(addons, command, timeout=7200):
    # the base and Python images (the CA certificates), the network only for NET=1
    net = ["--allow", "proxy.golang.org", "--allow", "sum.golang.org"] if NET else ["--no-network"]
    env = "NET=1 " if NET else ""
    argv = [ENGINE, "exec", "--kernel", f"{RT}/app/images/vmlinux.wasm", "--initramfs", f"{RT}/app/images/initramfs.cpio",
            "--python-image", f"{RT}/app/images/python.cpio", "--addon-dir", addons, "--addon", "go",
            *net, "--mount", f"{T}:/work", "--cwd", "/work", "--", "/bin/sh", "-c", env + command]
    try:
        p = subprocess.run(argv, capture_output=True, text=True, timeout=timeout, errors="replace")
    except subprocess.TimeoutExpired as e:
        return -1, f"timed out after {timeout} s: {e.stdout or ''}", ""
    err = p.stderr
    mark = err.find("init: starting /bin/sh")
    if mark >= 0:
        err = err[err.find("\n", mark) + 1:]
    return p.returncode, p.stdout, err


def lines_match(want, got):
    if len(want) != len(got):
        return False
    for w, g in zip(want, got):
        if isinstance(w, str) and w != g:
            return False
        if not isinstance(w, str) and not w.fullmatch(g):
            return False
    return True


def main():
    for f in (ENGINE, CPIO):
        if not os.path.exists(f):
            print(f"missing {f}", file=sys.stderr)
            return 2
    addons = addon_dir()
    try:
        start = time.time()
        rc, out, err = guest(addons, "/work/guest.sh")
        print(f"  (guest: {time.time() - start:.1f} s)")
    finally:
        shutil.rmtree(addons, True)
    steps, times, last = {}, {}, None
    for chunk in out.replace("\r", "").split("### ")[1:]:
        head, _, body = chunk.partition("\n")
        if head.startswith("status "):
            steps[last] = (int(head.split()[1]), steps[last][1])
            times[last] = head.split()[2] if len(head.split()) > 2 else "?"
        else:
            last = head.strip()
            steps[last] = (None, body)
    if not steps:
        check("guest ran", False, f"exit {rc}\n{out[-3000:]}\n{err[-3000:]}")
        return 1

    for name, (status, body) in steps.items():
        got = body.splitlines() if name in KEEP_BLANK else [l for l in body.splitlines() if l.strip()]
        detail = f"status {status}\n" + "\n".join(got[-60:])
        label = f"{name} ({times.get(name, '?')})"
        if name in EXPECTED:
            want = [w for w in EXPECTED[name] if not (isinstance(w, str) and w == "" and name not in KEEP_BLANK)]
            check(label, status == 0 and lines_match(want, got), detail)
        else:
            check(label, status == 0, detail)
    wanted = [n for n in EXPECTED if n not in ("modules", "https") or NET]
    missing = [n for n in wanted if n not in steps]
    if missing:
        check("all steps ran", False, "missing: " + ", ".join(missing) + "\n" + err[-2000:])
    print(f"{len(fails)} failed" if fails else "all passed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
