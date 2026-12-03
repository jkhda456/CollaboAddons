#!/usr/bin/env python3
"""The c-sql add-on in the guest. tests/scripts/{sqlite,csvq,pg,mysql}.sh run natively (build/host:
usql built for this machine from the same source, with mattn's cgo SQLite) and in the guest, and
print the same, byte for byte; pg and mysql only when tests/dbs.py has those databases running
(tests/run.sh starts them). tests/scripts/guest-extra.sh checks what only the guest has. Run by
tests/run.sh; see common.py for the environment variables.
"""
import difflib
import os
import re
import shutil
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import B, HOST_CSQL, HOST_USQL, T, check, guest, present, skip, summary, workdir  # noqa: E402


def db_env(host):
    out = subprocess.run([sys.executable, os.path.join(T, "dbs.py"), "env"], capture_output=True, text=True).stdout
    env = dict(re.findall(r"export (\w+)='([^']*)'", out))
    return {k: v.replace("127.0.0.1", host) for k, v in env.items()}


def main():
    if not present():
        return 1
    subprocess.run([os.path.join(T, "build-host.sh")], check=True)
    scripts = ["sqlite", "csvq"]
    dbs = db_env("127.0.0.1")
    if "PG_DSN" in dbs:
        scripts.append("pg")
    else:
        skip("pg", "no PostgreSQL (tests/dbs.py start)")
    if "MY_DSN" in dbs:
        scripts.append("mysql")
    else:
        skip("mysql", "no MariaDB (tests/dbs.py start)")

    w = workdir("csql-test-")
    shutil.copytree(os.path.join(T, "scripts"), os.path.join(w, "scripts"))
    for d in ("h", "g"):
        os.makedirs(os.path.join(w, d))
    os.chmod(os.path.join(w, "g"), 0o777)

    # natively
    sock = os.path.join(B, "hsock")
    os.makedirs(sock, exist_ok=True)
    env = dict(os.environ, CSQL=HOST_CSQL, C_SQL_USQL=HOST_USQL, C_SQL_DIR=sock, TZ="UTC", **dbs)
    host = {}
    for name in scripts:
        d = os.path.join(w, "h", name)
        os.makedirs(d)
        p = subprocess.run(["sh", "-c", f"sh ../../scripts/{name}.sh 2>&1"], cwd=d, env=env, capture_output=True,
                           text=True, timeout=900, errors="replace")
        host[name] = p.stdout
    subprocess.run([HOST_CSQL, "stop"], env=env, capture_output=True)

    # in the guest: one machine for all of them
    gdb = db_env("192.0.2.1")
    cmd = "".join(f"mkdir -p g/{n} && (cd g/{n} && sh /work/scripts/{n}.sh > ../{n}.out 2>&1); " for n in scripts)
    cmd += "mkdir -p g/extra && cd g/extra && sh /work/scripts/guest-extra.sh > ../extra.out 2>&1; echo done"
    start = time.monotonic()
    st, out = guest(w, cmd, loopback=True, python=True, env=dict(gdb, CSQL="c-sql", TZ="UTC"))
    took = time.monotonic() - start
    check(f"guest ran ({took:.0f} s)", st == 0 and "done" in out, out[-3000:])

    for name in scripts:
        path = os.path.join(w, "g", name + ".out")
        g = open(path, errors="replace").read() if os.path.exists(path) else ""
        h = host[name]
        same = g == h and len(g) > 0
        diff = "".join(difflib.unified_diff(h.splitlines(True), g.splitlines(True), "native", "guest", n=1))
        check(f"{name}.sh: the guest prints what usql prints natively ({h.count(chr(10))} lines)", same,
              diff or g or "(nothing)")
        if os.environ.get("CSQL_SHOW"):
            print(g)

    path = os.path.join(w, "g", "extra.out")
    extra = open(path, errors="replace").read() if os.path.exists(path) else ""
    lines = re.findall(r"^CHECK ([\w-]+): (ok|FAIL.*)$", extra, re.M)
    if not lines:
        check("guest-extra.sh", False, extra or "(no output)")
    for name, result in lines:
        check(name, result == "ok", result)
    return summary()


if __name__ == "__main__":
    sys.exit(main())
