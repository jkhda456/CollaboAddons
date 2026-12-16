"""The crates a Rust extension module carries, each with its license: what `cargo metadata` (on
stdin) resolves for the guest's target from ROOT_CRATE, without the proc macros and build-time
dependencies (they only run on the host), and without the package's own crates (no source: its
own license covers them) — but libc, crates.io's made the guest's (python/libc-wasm32), in a path of its own.

    cargo metadata --format-version 1 --filter-platform TARGET ... | crates.py ROOT_CRATE MODULE [--patched DIR]

Prints the list, a file for the package's .dist-info licenses (as the codex add-on lists them).
--patched DIR: crates.io's crates that a package builds from patched copies in DIR (packages/maturin:
<crate>-<version> with patches/crates applied, cargo --config patch) are listed too, marked so.
"""
import json
import os
import sys


def main():
    args = sys.argv[1:]
    patched = None
    if "--patched" in args:
        i = args.index("--patched")
        patched = os.path.realpath(args[i + 1]) + os.sep
        del args[i:i + 2]
    root_name, module = args
    meta = json.load(sys.stdin)
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    packages = {p["id"]: p for p in meta["packages"]}
    root = next(i for i, p in packages.items() if p["name"] == root_name)
    seen, stack = set(), [root]
    while stack:
        i = stack.pop()
        if i in seen or any("proc-macro" in t["kind"] for t in packages[i]["targets"]):
            continue
        seen.add(i)
        stack += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] in (None, "normal") for k in d["dep_kinds"])]
    print(f"The crates in {module} but its own, with their licenses")
    if patched:
        print("(crates.io's; those marked \"patched\" with a change for the guest, packages/*/patches/crates;")
        print(" libc crates.io's made the guest's by python/libc-wasm32):")
    else:
        print("(libc: crates.io's made the guest's by python/libc-wasm32):")
    for p in sorted((packages[i] for i in seen), key=lambda p: (p["name"], p["version"])):
        mine = patched and os.path.realpath(p["manifest_path"]).startswith(patched)
        if p["source"] or mine or p["name"] == "libc":
            print(" ", p["name"], p["version"] + ":", p.get("license") or "see the crate", p.get("repository") or "",
                  *(["(patched)"] if mine else []))


if __name__ == "__main__":
    main()
