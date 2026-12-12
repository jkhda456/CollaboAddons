"""Shim wheels of installed packages, for pip in the guest (/usr/share/python-wheels).

    make-shims.py OUTDIR PIP_CONF DIST_INFO...

Each DIST_INFO is an installed package's .dist-info (the add-on's build/site, or the Python image's
site-packages in python/stage). Its shim is a wheel with that .dist-info — METADATA (the version and
requirements pip resolves with), entry_points.txt (the console scripts pip writes), the licenses —
and a .pth that has etc/_collabo_shim.py link the package's top-level modules from the system's
installed copy: a virtual environment, or a build's isolated one, gets the package without a copy of
it (a few KiB, where the package is megabytes). The wheel's name and tags are the installed one's
(its WHEEL file), so pip takes it where it would take a real wheel of that version; WHEEL's
Generator says it is a shim. The top-level modules are those its RECORD installed (pillow's PIL).

pip would still pick an index's sdist of a higher version over the shim, and no sdist of these
builds here: each package must be in PIP_CONF's only-binary, or this stops. OUTDIR is emptied
first; the same .dist-info makes the same wheel (fixed time and order, as tools/make-wheels.py).
"""
import configparser
import importlib.util
import os
import re
import shutil
import sys
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("install_tree", os.path.join(HERE, "install-tree.py"))
install_tree = importlib.util.module_from_spec(spec)
spec.loader.exec_module(install_tree)

TIME = (2020, 1, 1, 0, 0, 0)
# what pip writes into an installed .dist-info, or the shim writes anew
LEFT_OUT = {"RECORD", "INSTALLER", "REQUESTED", "direct_url.json", "WHEEL"}
GENERATOR = "collabo-core python-extension (a shim: the system's installed copy, linked by _collabo_shim)"


def canonical(name):
    return re.sub(r"[-_.]+", "-", name).lower()


def only_binary(pip_conf):
    parser = configparser.ConfigParser()
    parser.read(pip_conf)
    value = parser.get("global", "only-binary", fallback="")
    return {canonical(name) for name in re.split(r"[,\s]+", value) if name}


def field(text, name):
    found = re.search(rf"^{name}:\s*(.+)$", text, re.M)
    if not found:
        sys.exit(f"no {name} field")
    return found.group(1).strip()


def tags(wheel_text):
    """The file name's tags from WHEEL's Tag lines (several make dotted sets: py2.py3-none-any)."""
    found = [line.split(":", 1)[1].strip() for line in wheel_text.splitlines() if line.startswith("Tag:")]
    if not found:
        sys.exit("WHEEL: no Tag")
    parts = [sorted({t.split("-")[i] for t in found}) for i in range(3)]
    return "-".join(".".join(p) for p in parts)


def top_level(info_dir):
    """The importable names the package's RECORD put at the top of site-packages."""
    names = set()
    for line in open(os.path.join(info_dir, "RECORD")):
        path = line.rsplit(",", 2)[0]
        first, _, rest = path.partition("/")
        if first in ("..", "__pycache__") or first.endswith((".dist-info", ".data")):
            continue
        name = first if rest else first.split(".", 1)[0]   # a package's folder, or a module's file
        if not rest and not first.endswith((".py", ".so")):
            continue
        if name.isidentifier():
            names.add(name)
    if not names:
        sys.exit(f"{info_dir}: RECORD installs no top-level module")
    return sorted(names)


def shim(info_dir, outdir, binary_only):
    info = os.path.basename(info_dir.rstrip("/"))
    if not info.endswith(".dist-info"):
        sys.exit(f"{info_dir}: not a .dist-info")
    metadata = open(os.path.join(info_dir, "METADATA"), encoding="utf-8").read()
    name, version = field(metadata, "Name"), field(metadata, "Version")
    if canonical(name) not in binary_only:
        sys.exit(f"{name}: not in pip.conf's only-binary (pip would take an index's sdist of a higher version)")
    wheel = open(os.path.join(info_dir, "WHEEL")).read()
    wheel = re.sub(r"^Generator:.*\n", "", wheel, flags=re.M)
    wheel = wheel.replace("Wheel-Version: 1.0\n", f"Wheel-Version: 1.0\nGenerator: {GENERATOR}\n", 1)
    names = top_level(info_dir)
    pth = f"collabo-shim-{canonical(name).replace('-', '_')}.pth"
    entries = [(pth, ('import importlib.util as u; u.find_spec("_collabo_shim") and '
                      f'__import__("_collabo_shim").link({canonical(name)!r}, {tuple(names)!r})\n').encode())]
    for directory, dirs, files in os.walk(info_dir):
        dirs.sort()
        for file in sorted(files):
            rel = os.path.relpath(os.path.join(directory, file), info_dir)
            if rel not in LEFT_OUT:
                entries.append((f"{info}/{rel}", open(os.path.join(directory, file), "rb").read()))
    entries.append((f"{info}/WHEEL", wheel.encode()))
    entries.sort(key=lambda entry: (entry[0].startswith(info + "/"), entry[0]))   # the .dist-info last
    whl = os.path.join(outdir, f"{info[:-len('.dist-info')]}-{tags(wheel)}.whl")
    record = [f"{rel},{install_tree.record_hash(data)},{len(data)}" for rel, data in entries]
    record.append(f"{info}/RECORD,,")
    entries.append((f"{info}/RECORD", ("\n".join(record) + "\n").encode()))
    with zipfile.ZipFile(whl, "w", zipfile.ZIP_DEFLATED) as z:
        for rel, data in entries:
            entry = zipfile.ZipInfo(rel, TIME)
            entry.external_attr = 0o644 << 16
            z.writestr(entry, data, zipfile.ZIP_DEFLATED)
    print(f"  {os.path.basename(whl):48} shim of {', '.join(names)}, {os.path.getsize(whl) // 1024} KiB")


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    outdir, pip_conf, *infos = sys.argv[1:]
    binary_only = only_binary(pip_conf)
    shutil.rmtree(outdir, ignore_errors=True)
    os.makedirs(outdir)
    for info in infos:
        shim(info, outdir, binary_only)


if __name__ == "__main__":
    main()
