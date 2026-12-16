#!/usr/bin/env python3
"""Build, test, clean and release the add-ons: every folder here with a build.sh (README.md).

    python3 addons/build.py list                            the add-ons
    python3 addons/build.py status [NAME...]                what each has built, and where it went
    python3 addons/build.py build [NAME...] [-k]            run each add-on's build.sh
    python3 addons/build.py build --bundled [-k]            only those the runtime bundles
    python3 addons/build.py test [NAME...] [-k] [-- ARG...] run each add-on's tests/run.sh [ARG...]
    python3 addons/build.py clean [NAME...] [--all] [-n]    remove out/ (--all: build/ too)
    python3 addons/build.py release [NAME...] [--build]     pack each one into release/

Without a NAME a command takes every add-on (test: those with tests/run.sh; release: those that
are built). A NAME may be written as a path, addons/codex/. --bundled takes the add-ons
scripts/build-engine.sh puts in the runtime: those ADDONS names, else those whose addon.json says
"bundled": true (python3 build.py's addons step). -k goes on after an add-on fails; -n
(or DRY=1) only lists what clean would remove. The environment reaches the add-ons' scripts as it
is: FORCE=stage,..., JOBS=N, TEST=1 and the rest each build.sh lists. The scripts run through
bash, so a copy that lost its executable bits builds anyway. addons/build.sh is `build`.

release writes into addons/release/:
  collabo-core-addon-<name>.tar.gz   <name>.cpio, <name>.json and licenses/addon-<name>-*, the
                                     files of an --addon-dir: several unpack into one folder
  index.json                         per archive: its size and sha256, its image's, the add-on's
                                     description, the sources its build.sh pins (CODEX_REV=...)
  SHA256SUMS                         of the archives and index.json
Archives accumulate: one is replaced only when its add-on is packed again.
"""
import argparse
import filecmp
import gzip
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
RELEASE = HERE / "release"
INDEX = RELEASE / "index.json"
# The names the engine takes for an add-on (engine/src/addons.rs).
VALID_NAME = re.compile(r"[A-Za-z0-9_-]+\Z")
# The longest addon.json "description": the agent add-on puts each one that is on in its system
# prompt (agent/src/prompt.rs cuts a longer one there too).
DESCRIPTION_MAX = 100
# What a build.sh pins, for the release index: top-level NAME=value lines whose name ends in REV,
# VERSION, TAG or COMMIT (CODEX_REV=..., RT_TAG=...), and NIGHTLY (the guest's Rust).
PIN = re.compile(r"^((?:[A-Z][A-Z0-9_]*)?(?:REV|VERSION|TAG|COMMIT|NIGHTLY))=([^\s\"'`$;]+)", re.M)


class Failure(Exception):
    """An error reported as it is, without a traceback; the exit status is .code."""

    def __init__(self, message, code=1):
        super().__init__(message)
        self.code = code


class Addon:
    def __init__(self, folder):
        self.folder = folder
        self.name = folder.name
        self.script = folder / "build.sh"
        self.tests = folder / "tests" / "run.sh"
        self.out = folder / "out"
        self.image = self.out / (self.name + ".cpio")
        self.archive = RELEASE / ("collabo-core-addon-%s.tar.gz" % self.name)

    def meta(self):
        """addon.json as the engine reads it: a JSON object, {} when there is none."""
        path = self.folder / "addon.json"
        if not path.is_file():
            return {}
        try:
            meta = json.loads(path.read_text(encoding="utf-8"))
        except ValueError as error:
            raise Failure("%s: %s" % (rel(path), error))
        if not isinstance(meta, dict):
            raise Failure("%s: not a JSON object" % rel(path))
        description = meta.get("description", "")
        if not isinstance(description, str) or len(description) > DESCRIPTION_MAX:
            raise Failure("%s: \"description\" is a string of %d characters at most (it goes in the agent's"
                          " system prompt); this one has %s" % (rel(path), DESCRIPTION_MAX,
                          len(description) if isinstance(description, str) else "another type"))
        return meta

    def sources(self):
        """The files the image is made from: the folder's, less its output (build/, out/), its
        checks (tests/), addon.json (the engine and release/ take it as it is), documentation
        and caches."""
        for base, dirs, files in os.walk(self.folder):
            top = base == str(self.folder)
            dirs[:] = [d for d in dirs if not d.startswith(".") and d not in ("target", "__pycache__")
                       and not (top and d in ("build", "out", "tests"))]
            for name in files:
                if not name.startswith(".") and not name.endswith(".md") and not (top and name == "addon.json"):
                    yield os.path.join(base, name)

    def changed(self):
        """The newest source that is newer than the image, or None. Needs the image."""
        newest, found = self.image.stat().st_mtime, None
        for path in self.sources():
            mtime = os.stat(path).st_mtime
            if mtime > newest:
                newest, found = mtime, path
        return found

    def caches(self):
        """__pycache__ folders outside build/ and out/ (the tests', the patch tools')."""
        found = []
        for base, dirs, _ in os.walk(self.folder):
            if base == str(self.folder):
                dirs[:] = [d for d in dirs if d not in ("build", "out")]
            if "__pycache__" in dirs:
                dirs.remove("__pycache__")
                found.append(Path(base, "__pycache__"))
        return found

    def pins(self):
        return dict(PIN.findall(self.script.read_text(encoding="utf-8", errors="replace")))

    def shipped(self):
        """The packaged runtimes (dist/runtime) and whether each carries this build of the image:
        [(platform, True | False | None)], None when one carries none."""
        found = []
        for manifest in sorted((ROOT / "dist" / "runtime").glob("collabo-core-*/manifest.json")):
            copy = manifest.parent / "app" / "images" / "addons" / self.image.name
            same = None
            if copy.is_file():
                same = not self.image.is_file() or filecmp.cmp(str(self.image), str(copy), shallow=False)
            found.append((manifest.parent.name[len("collabo-core-"):], same))
        return found


def discover():
    return {path.parent.name: Addon(path.parent) for path in sorted(HERE.glob("*/build.sh"))}


def select(names, addons):
    if not names:
        return list(addons.values())
    chosen = []
    for word in names:
        name = Path(word.rstrip("/")).name  # addons/codex/, as a shell completes it
        if name not in addons:
            raise Failure("no add-on %r (here: %s)" % (word, ", ".join(addons) or "none"), 2)
        if addons[name] not in chosen:
            chosen.append(addons[name])
    return chosen


def bash(addon, script, *args):
    """Runs one of the add-on's scripts from its folder, through bash: a copy that lost its
    executable bits (a commit made on Windows, a shared folder) runs anyway."""
    try:
        return subprocess.call(["bash", str(script)] + list(args), cwd=str(addon.folder))
    except FileNotFoundError:
        raise Failure("no bash: the add-ons build on Linux")


def run_each(chosen, step, keep_going):
    """step(addon) -> exit status for each add-on, until one fails unless keep_going.
    [(addon, status, seconds)]; the status is None for those not run."""
    results, failed = [], False
    for addon in chosen:
        if failed and not keep_going:
            results.append((addon, None, 0))
            continue
        start = time.monotonic()
        try:
            status = step(addon)
        except Failure as failure:
            print("error: %s" % failure, file=sys.stderr, flush=True)
            status = failure.code
        results.append((addon, status, time.monotonic() - start))
        failed = failed or status != 0
    return results


def report(what, results):
    if len(results) == 1 and results[0][1] == 0:
        say("== %s %s: ok (%s)" % (what, results[0][0].name, duration(results[0][2])))
        return
    say("== %s" % what)
    rows = []
    for addon, status, seconds in results:
        if status is None:
            rows.append((addon.name, "not run", ""))
        else:
            rows.append((addon.name, "ok" if status == 0 else "FAILED (exit %d)" % status, duration(seconds)))
    table(rows, indent="  ")
    if any(status is None for _, status, _ in results):
        say("(not run: the build stops at a failure; -k builds the others)")


def exit_status(results):
    return next((status for _, status, _ in results if status), 0)


# ── commands ─────────────────────────────────────────────────────────────────────────────────

def cmd_list(args, addons, extra):
    rows = [("add-on", "bundled", "tests", "description")]
    for addon in select(args.names, addons):
        try:
            meta = addon.meta()
            bundled, description = "yes" if meta.get("bundled") is True else "no", meta.get("description", "")
        except Failure as error:
            bundled, description = "?", str(error)
        rows.append((addon.name, bundled, "yes" if addon.tests.is_file() else "no", description))
    table(rows, fit=True)
    return 0


def cmd_status(args, addons, extra):
    index = read_index()
    rows = [("add-on", "bundled", "image", "built", "sources", "runtime", "release")]
    notes = []
    for addon in select(args.names, addons):
        try:
            bundled = "yes" if addon.meta().get("bundled") is True else "no"
        except Failure as error:
            bundled = "?"
            notes.append(str(error))
        built = addon.image.is_file()
        if built:
            image = addon.image.stat()
            size, when = human(image.st_size), local(image.st_mtime)
            changed = addon.changed()
            sources = "changed" if changed else "up to date"
            if changed:
                notes.append("%s: %s is newer than %s" % (addon.name, rel(changed), rel(addon.image)))
        else:
            size, when, sources = "-", "not built", "-"

        # The packaged runtimes that carry it; "outdated": not this build.
        runtimes = addon.shipped()
        shipped = [platform + ("" if same else " (outdated)") for platform, same in runtimes if same is not None]
        if bundled == "yes" and built and not all(same for _, same in runtimes):
            notes.append("%s: bundled; ./build.sh engine runtime packs this build into dist/runtime" % addon.name)

        entry = index.get(addon.name)
        if not entry or not addon.archive.is_file():
            release = "-"
        elif built and (entry.get("image", {}).get("size"), entry.get("image", {}).get("built")) \
                != (image.st_size, utc(image.st_mtime)):
            release = "outdated"
        else:
            release = "yes"
        rows.append((addon.name, bundled, size, when, sources, ", ".join(shipped) or "-", release))
    table(rows)
    for note in notes:
        say(note)
    return 0


def cmd_build(args, addons, extra):
    if args.bundled:
        if args.names:
            raise Failure("build --bundled takes no NAME", 2)
        chosen = bundled(addons)
        if not chosen:
            say("== build: no add-on is bundled (ADDONS is empty)")
            return 0
        return build(chosen, args.keep_going)
    return build(select(args.names, addons), args.keep_going)


def bundled(addons):
    """The add-ons scripts/build-engine.sh puts in the runtime: those ADDONS names (none when it is
    set and empty), else those whose addon.json says "bundled": true."""
    if "ADDONS" in os.environ:
        return select(os.environ["ADDONS"].split(), addons) if os.environ["ADDONS"].split() else []
    return [addon for addon in addons.values() if addon.meta().get("bundled") is True]


def build(chosen, keep_going):
    results = run_each(chosen, build_one, keep_going)
    report("build", results)
    # A bundled add-on reaches the packaged runtime only through the engine and runtime steps.
    stale = [addon.name for addon, status, _ in results if status == 0 and addon.meta().get("bundled") is True
             and not all(same for _, same in addon.shipped())]
    # Not when build.py runs the engine and runtime steps next (COLLABO_BUILD_NEXT: its steps after
    # this one): they pack it.
    following = os.environ.get("COLLABO_BUILD_NEXT", "").split()
    if stale and not ("engine" in following and "runtime" in following):
        say("bundled, and not this build in dist/runtime: %s; ./build.sh engine runtime packs it" % ", ".join(stale))
    return exit_status(results)


def build_one(addon):
    """The add-on's build.sh, then out/<name>.json from addon.json, as an --addon-dir wants."""
    say("==== addon %s" % addon.name)
    if not VALID_NAME.match(addon.name):
        raise Failure("addons/%s: an add-on's name is letters, digits, - and _ (the engine takes no other)" % addon.name)
    meta = addon.meta()  # now, rather than after an hour of building
    if meta.get("name", addon.name) != addon.name:
        say("note: %s names it %r; the engine knows it by its folder, %r"
            % (rel(addon.folder / "addon.json"), meta["name"], addon.name))
    status = bash(addon, addon.script)
    if status:
        return status
    if not addon.image.is_file():
        raise Failure("%s wrote no %s" % (rel(addon.script), rel(addon.image)))
    if (addon.folder / "addon.json").is_file():
        shutil.copyfile(str(addon.folder / "addon.json"), str(addon.out / (addon.name + ".json")))
    say("==== addon %s: %s %s" % (addon.name, rel(addon.image), human(addon.image.stat().st_size)))
    return 0


def cmd_test(args, addons, extra):
    chosen = select(args.names, addons)
    if args.names:
        missing = [addon.name for addon in chosen if not addon.tests.is_file()]
        if missing:
            raise Failure("no tests/run.sh in: %s" % ", ".join(missing))
    else:
        chosen = [addon for addon in chosen if addon.tests.is_file()]
        if not chosen:
            raise Failure("no add-on has tests/run.sh")

    def test_one(addon):
        say("==== test %s" % addon.name)
        return bash(addon, addon.tests, *extra)

    results = run_each(chosen, test_one, args.keep_going)
    report("test", results)
    return exit_status(results)


def cmd_clean(args, addons, extra):
    """out/ is what the build made: without it the next build packs again. build/ is the build's
    own work (exported sources, vendored crates, objects); without it the next one starts over."""
    dry = args.dry_run or bool(os.environ.get("DRY"))
    paths = []
    for addon in select(args.names, addons):
        paths.append(addon.out)
        if args.all:
            paths.append(addon.folder / "build")
            paths += addon.caches()
    paths = [path for path in paths if os.path.lexists(str(path))]
    for path in paths:
        say("  %-48s %s" % (rel(path), human(size_of(path))))
        if not dry:
            remove(path)
    if not paths:
        say("nothing to clean")
    elif dry:
        say("(dry run: nothing was deleted)")
    return 0


def cmd_release(args, addons, extra):
    chosen = select(args.names, addons)
    if args.build:
        status = build(chosen, keep_going=False)
        if status:
            return status
    ready = []
    for addon in chosen:
        if addon.image.is_file():
            ready.append(addon)
        elif args.names:
            raise Failure("%s is not built (build it first, or release --build)" % addon.name)
        else:
            say("== %s: not built, left out" % addon.name)
    if not ready:
        raise Failure("no add-on is built (python3 addons/build.py build NAME)")

    RELEASE.mkdir(exist_ok=True)
    index = read_index()
    for addon in ready:
        meta = addon.meta()
        changed = addon.changed()
        if changed:
            say("note: %s is newer than %s: this packs the build before it" % (rel(changed), rel(addon.image)))
        say("== pack %s" % addon.archive.name)
        index[addon.name] = pack(addon, meta)
    index = write_index(index)
    say("== %s" % rel(RELEASE))
    table([(entry["file"], human(entry["size"]), entry.get("packed", "")) for _, entry in sorted(index.items())],
          indent="  ")
    say("  index.json, SHA256SUMS")
    return 0


# ── release ──────────────────────────────────────────────────────────────────────────────────

def pack(addon, meta):
    """One add-on's archive: <name>.cpio, <name>.json and licenses/addon-<name>-* at the top, to be
    unpacked into an --addon-dir beside others (the licenses named as scripts/build-engine.sh
    names a bundled add-on's). Reproducible: no time or file name in the gzip header, members
    owned by root, with their files' times."""
    members = [(addon.image.name, addon.image)]
    description = addon.folder / "addon.json"
    if not description.is_file():
        description = addon.out / (addon.name + ".json")
    if description.is_file():
        members.append((addon.name + ".json", description))
    licenses = addon.out / "licenses"
    if licenses.is_dir():
        prefix = "addon-%s-" % addon.name   # (some add-ons' licenses have it already)
        members += [("licenses/" + (path.name if path.name.startswith(prefix) else prefix + path.name), path)
                    for path in sorted(licenses.iterdir()) if path.is_file()]

    partial = addon.archive.with_name(addon.archive.name + ".part")
    try:
        with open(str(partial), "wb") as raw, \
                gzip.GzipFile(filename="", mode="wb", fileobj=raw, compresslevel=6, mtime=0) as gz, \
                tarfile.open(fileobj=gz, mode="w", format=tarfile.USTAR_FORMAT) as tar:
            if any(name.startswith("licenses/") for name, _ in members):
                tar.addfile(member("licenses", licenses))
            for name, path in members:
                with open(str(path), "rb") as data:
                    tar.addfile(member(name, path), data)
        os.replace(str(partial), str(addon.archive))
    finally:
        if partial.exists():
            partial.unlink()

    image = addon.image.stat()
    return {
        "file": addon.archive.name,
        "size": addon.archive.stat().st_size,
        "sha256": sha256(addon.archive),
        "image": {"size": image.st_size, "sha256": sha256(addon.image), "built": utc(image.st_mtime)},
        "description": meta.get("description", ""),
        "bundled": meta.get("bundled") is True,
        "pins": addon.pins(),
        "packed": utc(time.time()),
    }


def member(name, path):
    info = tarfile.TarInfo(name)
    status = path.stat()
    info.mtime = int(status.st_mtime)
    if path.is_dir():
        info.type, info.mode = tarfile.DIRTYPE, 0o755
    else:
        info.size, info.mode = status.st_size, 0o644
    return info


def read_index():
    try:
        return json.loads(INDEX.read_text(encoding="utf-8")).get("addons", {})
    except (OSError, ValueError, AttributeError):
        return {}


def write_index(entries):
    """index.json and SHA256SUMS for every archive in release/, those packed before included."""
    index = {}
    for archive in sorted(RELEASE.glob("collabo-core-addon-*.tar.gz")):
        name = archive.name[len("collabo-core-addon-"):-len(".tar.gz")]
        entry = entries.get(name)
        if not entry or entry.get("file") != archive.name or entry.get("size") != archive.stat().st_size:
            # Not one this script packed (or its entry was lost): what can be said of it.
            entry = {"file": archive.name, "size": archive.stat().st_size, "sha256": sha256(archive)}
        index[name] = entry
    # Bytes, so that the lines end in LF everywhere (sha256sum -c wants that).
    INDEX.write_bytes((json.dumps({"addons": index}, indent=1) + "\n").encode())
    sums = ["%s  %s" % (index[name]["sha256"], index[name]["file"]) for name in sorted(index)]
    sums.append("%s  %s" % (sha256(INDEX), INDEX.name))
    (RELEASE / "SHA256SUMS").write_bytes(("\n".join(sums) + "\n").encode())
    return index


# ── helpers ──────────────────────────────────────────────────────────────────────────────────

def say(text):
    print(text, flush=True)  # before the scripts' own output, when stdout is a pipe


def table(rows, indent="", fit=False):
    """Columns as wide as their widest cell; fit cuts the last one to the terminal's width."""
    widths = [max(len(row[i]) for row in rows) for i in range(len(rows[0]) - 1)]
    limit = shutil.get_terminal_size().columns if fit and sys.stdout.isatty() else 0
    for row in rows:
        line = indent + "".join(cell.ljust(width + 2) for cell, width in zip(row, widths)) + row[-1]
        if limit and len(line) > limit:
            line = line[:limit - 3] + "..."
        say(line.rstrip())


def rel(path):
    try:
        return Path(path).relative_to(ROOT).as_posix()
    except ValueError:
        return str(path)


def human(size):
    """As du -h writes it: 812K, 1.8M, 112M."""
    for unit in "BKMGT":
        if size < 1024 or unit == "T":
            break
        size /= 1024.0
    return ("%.1f%s" if size < 10 and unit != "B" else "%.0f%s") % (size, unit)


def duration(seconds):
    seconds = int(seconds + 0.5)
    if seconds < 60:
        return "%d s" % seconds
    if seconds < 3600:
        return "%d min %02d s" % (seconds // 60, seconds % 60)
    return "%d h %02d min" % (seconds // 3600, seconds % 3600 // 60)


def local(mtime):
    return time.strftime("%Y-%m-%d %H:%M", time.localtime(mtime))


def utc(mtime):
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(mtime))


def sha256(path):
    digest = hashlib.sha256()
    with open(str(path), "rb") as data:
        for block in iter(lambda: data.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def size_of(path):
    """The bytes in a file or a tree; symbolic links are not followed."""
    path = str(path)
    if os.path.islink(path) or not os.path.isdir(path):
        return os.lstat(path).st_size
    total = 0
    for base, _, files in os.walk(path):
        for name in files:
            try:
                total += os.lstat(os.path.join(base, name)).st_size
            except OSError:
                pass
    return total


def remove(path):
    path = str(path)
    if os.path.isdir(path) and not os.path.islink(path):
        shutil.rmtree(path)
    else:
        os.unlink(path)  # a link to a folder elsewhere goes, not what it points to


COMMANDS = {"list": cmd_list, "status": cmd_status, "build": cmd_build, "test": cmd_test,
            "clean": cmd_clean, "release": cmd_release}


def main():
    argv, extra = sys.argv[1:], []
    if "--" in argv:  # the rest goes to tests/run.sh
        at = argv.index("--")
        argv, extra = argv[:at], argv[at + 1:]
    addons = discover()
    parser = argparse.ArgumentParser(prog="addons/build.py", description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter,
                                     epilog="add-ons here: %s" % (", ".join(addons) or "none"))
    commands = parser.add_subparsers(dest="command", metavar="COMMAND")

    def command(name, text):
        sub = commands.add_parser(name, help=text, description=text)
        sub.add_argument("names", nargs="*", metavar="NAME", help="add-ons (default: every one)")
        return sub

    command("list", "the add-ons: bundled in the runtime or not, with tests or not, what each is")
    command("status", "what each add-on has built, whether its sources changed since, and whether "
                      "the packaged runtimes (dist/runtime) and release/ carry that build")
    sub = command("build", "run each add-on's build.sh; out/<name>.json follows its addon.json")
    sub.add_argument("-k", "--keep-going", action="store_true", help="build the others after one fails")
    sub.add_argument("--bundled", action="store_true",
                     help="the add-ons the runtime bundles (ADDONS, else addon.json's \"bundled\": true)")
    sub = command("test", "run each add-on's tests/run.sh, with the arguments after --")
    sub.add_argument("-k", "--keep-going", action="store_true", help="test the others after one fails")
    sub = command("clean", "remove each add-on's out/: the next build packs it again")
    sub.add_argument("--all", action="store_true", help="build/ too: the next build starts from scratch")
    sub.add_argument("-n", "--dry-run", action="store_true", help="only list what would go (or DRY=1)")
    sub = command("release", "pack each built add-on into release/, with index.json and SHA256SUMS")
    sub.add_argument("--build", action="store_true", help="build them first")

    args = parser.parse_args(argv)
    if not args.command:
        parser.print_help()
        return 0
    if extra and args.command != "test":
        parser.error("only test takes arguments after --")
    try:
        return COMMANDS[args.command](args, addons, extra)
    except Failure as failure:
        print("error: %s" % failure, file=sys.stderr)
        return failure.code
    except KeyboardInterrupt:
        print("interrupted", file=sys.stderr)
        return 130


if __name__ == "__main__":
    sys.exit(main())
