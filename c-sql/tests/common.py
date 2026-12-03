"""Shared by the c-sql add-on's checks: the guest (the packaged runtime with out/c-sql.cpio),
usql and c-sql built for this machine (build/host, tests/build-host.sh), the test databases
(tests/dbs.py).

COLLABO_RUNTIME (default dist/runtime/collabo-core-<platform>) is the runtime; CSQL_ENGINE and
CSQL_KERNEL pick another engine binary or kernel, CSQL_CPIO another image.
"""
import atexit
import os
import platform
import shlex
import shutil
import subprocess
import tempfile

T = os.path.dirname(os.path.abspath(__file__))
A = os.path.dirname(T)
ROOT = os.path.dirname(os.path.dirname(A))
B = os.path.join(A, "build")
PLATFORM = {("Linux", "x86_64"): "linux-x64", ("Linux", "aarch64"): "linux-arm64",
            ("Darwin", "arm64"): "darwin-arm64", ("Darwin", "x86_64"): "darwin-x64"}.get(
                (platform.system(), platform.machine()), "linux-x64")
RT = os.environ.get("COLLABO_RUNTIME") or os.path.join(ROOT, "dist/runtime/collabo-core-" + PLATFORM)
ENGINE = os.environ.get("CSQL_ENGINE") or os.path.join(RT, "bin/collabo-core-engine")
KERNEL = os.environ.get("CSQL_KERNEL") or os.path.join(RT, "app/images/vmlinux.wasm")
INITRAMFS = os.path.join(RT, "app/images/initramfs.cpio")
PYTHON = os.path.join(RT, "app/images/python.cpio")
CPIO = os.environ.get("CSQL_CPIO") or os.path.join(A, "out/c-sql.cpio")
HOST_USQL = os.path.join(B, "host/usql")
HOST_CSQL = os.path.join(B, "host/c-sql")

fails = []
skips = []


def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + ("" if ok else "\n     " + str(detail)[-4000:].replace("\n", "\n     ")), flush=True)
    if not ok:
        fails.append(name)
    return ok


def skip(name, why):
    print(f"SKIP {name}: {why}", flush=True)
    skips.append(name)


def summary():
    print(f"\n{len(fails)} failed" + (": " + ", ".join(fails) if fails else "")
          + (f", {len(skips)} skipped" if skips else ""))
    return 1 if fails else 0


def workdir(prefix):
    d = tempfile.mkdtemp(prefix=prefix, dir=os.path.join(B))
    os.chmod(d, 0o777)
    atexit.register(shutil.rmtree, d, True)
    return d


_ADDONS = None


def addon_dir():
    d = tempfile.mkdtemp(prefix="addons-", dir=B)
    atexit.register(shutil.rmtree, d, True)
    os.symlink(CPIO, os.path.join(d, "c-sql.cpio"))
    shutil.copyfile(os.path.join(A, "addon.json"), os.path.join(d, "c-sql.json"))
    return d


def guest(work, command, timeout=1800, loopback=False, python=False, env=None):
    """Runs `command` (sh) in a fresh guest with the add-on, in /work (the host folder `work`);
    returns (status, output): the command's stdout, then its stderr."""
    global _ADDONS
    if _ADDONS is None:
        _ADDONS = addon_dir()
    argv = [ENGINE, "exec", "--kernel", KERNEL, "--initramfs", INITRAMFS]
    if python:
        argv += ["--initramfs", PYTHON]
    argv += ["--addon-dir", _ADDONS, "--addon", "c-sql", "--mount", f"{work}:/work", "--cwd", "/work"]
    if loopback:
        argv += ["--allow-loopback"]
    exports = "".join(f"export {k}={shlex.quote(v)}; " for k, v in (env or {}).items())
    argv += ["--", "/bin/sh", "-c", exports + command]
    try:
        p = subprocess.run(argv, capture_output=True, text=True, timeout=timeout, errors="replace",
                           env=dict(os.environ, COLLABO_PROGRAM_CACHE=program_cache()))
    except subprocess.TimeoutExpired as e:
        def text(b):
            return b.decode(errors="replace") if isinstance(b, bytes) else (b or "")
        return 124, text(e.stdout) + text(e.stderr)
    return p.returncode, p.stdout + p.stderr


def program_cache():
    """The engine's cache of compiled programs for the checks: build/progcache, without what
    an earlier build left (usql compiles to 540 MB), so that the guest compiles it once a build."""
    d = os.environ.get("CSQL_PROGRAM_CACHE") or os.path.join(B, "progcache")
    os.makedirs(d, exist_ok=True)
    built = os.path.getmtime(CPIO) if os.path.exists(CPIO) else 0
    for f in os.listdir(d):
        path = os.path.join(d, f)
        if os.path.getmtime(path) < built:
            os.remove(path)
    return d


def present():
    missing = [p for p in (ENGINE, KERNEL, INITRAMFS, CPIO) if not os.path.exists(p)]
    if missing:
        print("missing: " + ", ".join(missing), flush=True)
        return False
    return True
