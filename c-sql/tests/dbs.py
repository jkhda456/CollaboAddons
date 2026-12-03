#!/usr/bin/env python3
"""Test databases for tests/test_guest.py: PostgreSQL and MariaDB from the distribution's
packages, unpacked (apt-get download, no root) into build/testdb and run as this user on
127.0.0.1 (the guest reaches them as 192.0.2.1 with --allow-loopback).

    dbs.py start    start what is not running; print shell exports (PG_DSN, PG_PW, MY_DSN, MY_PW)
    dbs.py stop     stop them
    dbs.py env      the exports of the ones that run

A database that cannot be had (no apt, another distribution) is left out: its checks skip.
"""
import glob
import os
import shutil
import socket
import subprocess
import sys
import time

T = os.path.dirname(os.path.abspath(__file__))
D = os.path.join(os.path.dirname(T), "build", "testdb")
R = os.path.join(D, "root")
PG_PORT, MY_PORT = 55432, 53306
PW = "csql-secret"
SOCK = "/tmp/csql-testdb"  # Unix sockets need a short path


def log(*a):
    print(*a, file=sys.stderr, flush=True)


def listening(port):
    with socket.socket() as s:
        s.settimeout(0.5)
        return s.connect_ex(("127.0.0.1", port)) == 0


def env():
    e = dict(os.environ)
    libs = glob.glob(os.path.join(R, "usr/lib/*-linux-gnu"))
    e["LD_LIBRARY_PATH"] = ":".join(libs + [e.get("LD_LIBRARY_PATH", "")])
    return e


def unpack(*packages):
    deb = os.path.join(D, "deb")
    os.makedirs(deb, exist_ok=True)
    have = os.listdir(deb)
    want = [p for p in packages if not any(f.startswith(p + "_") for f in have)]
    if want:
        if not shutil.which("apt-get"):
            raise RuntimeError("no apt-get")
        subprocess.run(["apt-get", "download"] + want, cwd=deb, check=True, capture_output=True)
    for p in packages:
        f = next(f for f in os.listdir(deb) if f.startswith(p + "_"))
        subprocess.run(["dpkg-deb", "-x", os.path.join(deb, f), R], check=True)


def start_pg():
    if listening(PG_PORT):
        return True
    unpack("postgresql-18", "libpq5", "liburing2")
    bindir = os.path.join(R, "usr/lib/postgresql/18/bin")
    data = os.path.join(D, "pgdata")
    os.makedirs(SOCK, exist_ok=True)
    if not os.path.isdir(data):
        pw = os.path.join(D, "pgpw")
        open(pw, "w").write(PW + "\n")
        subprocess.run([os.path.join(bindir, "initdb"), "-D", data, "-U", "postgres", "--auth=scram-sha-256",
                        "--pwfile=" + pw, "-L", os.path.join(R, "usr/share/postgresql/18")],
                       check=True, capture_output=True, env=env())
    subprocess.run([os.path.join(bindir, "pg_ctl"), "-D", data, "-l", os.path.join(D, "pg.log"), "-o",
                    f"-p {PG_PORT} -k {SOCK} -h 127.0.0.1", "start"], check=True, capture_output=True, env=env())
    return wait(PG_PORT)


def start_my():
    if listening(MY_PORT):
        return True
    unpack("mariadb-server-core", "mariadb-client-core", "libaio1t64", "libnuma1", "liburing2", "mariadb-common")
    data = os.path.join(D, "mydata")
    os.makedirs(SOCK, exist_ok=True)
    usr = os.path.join(R, "usr")
    fresh = not os.path.isdir(data)
    if fresh:
        subprocess.run([os.path.join(usr, "bin/mariadb-install-db"), "--no-defaults", "--datadir=" + data,
                        "--basedir=" + usr, "--auth-root-authentication-method=normal", "--skip-test-db"],
                       check=True, capture_output=True, env=env())
    subprocess.Popen([os.path.join(usr, "sbin/mariadbd"), "--no-defaults", "--datadir=" + data, "--basedir=" + usr,
                      "--lc-messages-dir=" + os.path.join(usr, "share/mariadb"), f"--port={MY_PORT}",
                      "--bind-address=127.0.0.1", f"--socket={SOCK}/my.sock", "--pid-file=" + os.path.join(D, "my.pid")],
                     stdout=open(os.path.join(D, "my.log"), "a"), stderr=subprocess.STDOUT, env=env(),
                     start_new_session=True)
    if not wait(MY_PORT):
        return False
    subprocess.run([os.path.join(usr, "bin/mariadb"), "--no-defaults", "-S", f"{SOCK}/my.sock", "-u", "root", "-e",
                    f"create database if not exists app; create user if not exists 'csql'@'%' identified by '{PW}'; "
                    "grant all on app.* to 'csql'@'%'; flush privileges;"], check=True, capture_output=True, env=env())
    return True


def wait(port):
    for _ in range(100):
        if listening(port):
            return True
        time.sleep(0.2)
    return False


def exports(host="127.0.0.1"):
    out = {}
    if listening(PG_PORT):
        out.update(PG_DSN=f"postgres://postgres@{host}:{PG_PORT}/postgres?sslmode=disable", PG_PW=PW)
    if listening(MY_PORT):
        out.update(MY_DSN=f"mysql://csql@{host}:{MY_PORT}/app", MY_PW=PW)
    return out


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "env"
    if cmd == "start":
        for name, f in (("PostgreSQL", start_pg), ("MariaDB", start_my)):
            try:
                if not f():
                    log(f"{name}: did not start")
            except Exception as e:  # noqa: BLE001
                log(f"{name}: left out ({e})")
    elif cmd == "stop":
        data = os.path.join(D, "pgdata")
        if os.path.isdir(data):
            subprocess.run([os.path.join(R, "usr/lib/postgresql/18/bin/pg_ctl"), "-D", data, "stop", "-m", "fast"],
                           capture_output=True, env=env())
        pid = os.path.join(D, "my.pid")
        if os.path.exists(pid):
            try:
                os.kill(int(open(pid).read()), 15)
            except (OSError, ValueError):
                pass
        return
    for k, v in exports().items():
        print(f"export {k}='{v}'")


if __name__ == "__main__":
    main()
