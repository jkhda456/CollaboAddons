"""maturin, the build backend and command of the Python packages in Rust, where it needs no Rust:
its version and help; the projects `maturin new` and `maturin init` write for each binding (PyO3,
cffi, uniffi, a program; a mixed Rust/Python layout; a name it refuses), their GitHub CI workflow
included. What needs cargo (build, develop, sdist, generate-ci, which reads `cargo metadata`, pip
building a package with it) is tests/test_guest.py's, with the rust add-on. tests/reference.py runs this with maturin's own wheel,
whose program is in the wheel's scripts (maturin-<version>.data/scripts/maturin, beside the
package); in the guest it is /usr/bin/maturin.
"""
import glob
import os
import shutil
import subprocess
import sys
import tempfile

import maturin


def program():
    site = os.path.dirname(os.path.dirname(os.path.abspath(maturin.__file__)))
    unpacked = glob.glob(os.path.join(site, "maturin-*.data", "scripts", "maturin"))
    return unpacked[0] if unpacked else shutil.which("maturin")


MATURIN = program()
work = os.path.realpath(tempfile.mkdtemp())


def run(*args, cwd):
    p = subprocess.run([MATURIN, *args], cwd=cwd, capture_output=True, text=True,
                       env={**os.environ, "NO_COLOR": "1", "TERM": "dumb"})
    return p.returncode, p.stdout.replace(work, "<work>"), p.stderr.replace(work, "<work>")


def show_tree(root):
    for directory, dirs, files in os.walk(root):
        dirs.sort()
        for name in sorted(files):
            path = os.path.join(directory, name)
            rel = os.path.relpath(path, root)
            print(f"--- {rel}")
            sys.stdout.write(open(path, encoding="utf-8").read())


rc, out, err = run("--version", cwd=work)
print("version", rc, out.strip())
rc, out, err = run("--help", cwd=work)
print("help", rc)
print(out)
rc, out, err = run("new", "--help", cwd=work)
print("new --help", rc)
print(out)

for binding in ("pyo3", "cffi", "uniffi", "bin"):
    name = f"demo-{binding}"
    rc, out, err = run("new", "--bindings", binding, "--name", name, name, cwd=work)
    print(f"new {binding}", rc, out.strip(), err.strip())
    show_tree(os.path.join(work, name))
rc, out, err = run("new", "--mixed", "--bindings", "pyo3", "--name", "demo-mixed", "demo-mixed", cwd=work)
print("new --mixed", rc, out.strip(), err.strip())
show_tree(os.path.join(work, "demo-mixed"))
rc, out, err = run("new", "--bindings", "pyo3", "--name", "1demo", "bad", cwd=work)
print("new 1demo", rc, out.strip(), err.strip().splitlines()[-1:] if err.strip() else "")

os.makedirs(os.path.join(work, "existing"))
rc, out, err = run("init", "--bindings", "pyo3", "--name", "existing", cwd=os.path.join(work, "existing"))
print("init", rc, out.strip(), err.strip())
show_tree(os.path.join(work, "existing"))
rc, out, err = run("init", "--bindings", "pyo3", "--name", "existing", cwd=os.path.join(work, "existing"))
print("init again", rc, err.strip().splitlines()[-1:] if err.strip() else "")

shutil.rmtree(work)
print("done")
