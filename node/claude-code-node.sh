#!/usr/bin/env bash
# Claude Code for the node add-on: the official release, as https://claude.ai/install.sh installs
# it, made to run on node in the guest.
#
# A release is a native executable (Bun's --compile, x64/arm64) that the guest's WebAssembly Linux
# cannot run. This takes the same file from downloads.claude.ai, checks it against the release's
# manifest, and unpacks the JavaScript that Bun compiled into it; that runs on node with a layer of
# Bun's API on Node's (bun-shim.mjs, written beside it) and a few packages Bun has built in (yaml,
# smol-toml and ws, from the npm registry, checked against the sha512 pinned here). `claude` runs it.
#
#   bash claude-code-node.sh [stable|latest|VERSION]       (default: latest)
#
#   CLAUDE_NODE_HOME      where it goes: versions/VERSION, compile-cache (default ~/.local/share/claude-node).
#                         The guest's HOME is in memory; a folder under /work keeps it between boots.
#   CLAUDE_NODE_BIN       where `claude` goes (default ~/.local/bin)
#   CLAUDE_NODE_PLATFORM  the build to unpack (default linux-x64-musl; the JavaScript is the same in each)
#   CLAUDE_NODE_FORCE=1   unpack a version again that is there already
#
# Needs the node add-on (node 24) and curl or wget; the network policy must allow downloads.claude.ai
# and registry.npmjs.org. Claude Code itself then needs api.anthropic.com (the add-on's apiKey).

set -euo pipefail

TARGET="${1:-}"
if [[ -n "$TARGET" ]] && [[ ! "$TARGET" =~ ^(stable|latest|[0-9]+\.[0-9]+\.[0-9]+(-[^[:space:]]+)?)$ ]]; then
    echo "Usage: $0 [stable|latest|VERSION]" >&2
    exit 1
fi

DOWNLOAD_BASE_URL="https://downloads.claude.ai/claude-code-releases"
REGISTRY="https://registry.npmjs.org"
NODE_HOME="${CLAUDE_NODE_HOME:-$HOME/.local/share/claude-node}"
BIN_DIR="${CLAUDE_NODE_BIN:-$HOME/.local/bin}"
platform="${CLAUDE_NODE_PLATFORM:-linux-x64-musl}"
# Bun's built-in packages the build imports: name version sha512
PACKAGES=(
    "yaml 2.9.1 sha512-3NxN8+78OdzbT7C/WjGsyfPAtJaN3FNDsWxv7Y7mcDsT/oOmgW8BpyQQFFBnvZE3j9Y2Sdz1ULFLezL7Eb2yFw=="
    "smol-toml 1.9.0 sha512-hpd+HLON7HdZXqYchMM/+LaTTbdK0AU3NngIJ4KVyWbY9bfQqdL9cD+4yf6dUoU2Ap4VsU0JkQi6FxAI1B2mXQ=="
    "ws 8.22.0 sha512-Ydggc987+RO0AnWtZ/7Wq9FtNvcrL1b/RO0ud9mWjUPgDrsAAwQSF51sm2hm1XofbU/4jkpGEsLFsZZxU+1DOg=="
)

if ! command -v node >/dev/null 2>&1; then
    echo "node is not here: boot the sandbox with the node add-on (--addon node)" >&2
    exit 1
fi
# require() of ES modules, zstd, module.registerHooks: Node 24
if ! node -e 'const m = require("module"); process.exit(typeof m.registerHooks === "function" && require("zlib").zstdDecompressSync ? 0 : 1)' 2>/dev/null; then
    echo "node $(node --version) is too old: Claude Code needs the node add-on's Node 24" >&2
    exit 1
fi

DOWNLOADER=""
if command -v curl >/dev/null 2>&1; then
    DOWNLOADER="curl"
elif command -v wget >/dev/null 2>&1; then
    DOWNLOADER="wget"
else
    echo "Either curl or wget is required but neither is installed" >&2
    exit 1
fi

download_file() {
    local url="$1"
    local output="${2:-}"
    if [ "$DOWNLOADER" = "curl" ]; then
        if [ -n "$output" ]; then
            curl -fsSL -o "$output" "$url"
        else
            curl -fsSL "$url"
        fi
    else
        if [ -n "$output" ]; then
            wget -q -O "$output" "$url"
        else
            wget -q -O - "$url"
        fi
    fi
}

mkdir -p "$NODE_HOME/downloads" "$NODE_HOME/versions" "$BIN_DIR"
work="$(mktemp -d "$NODE_HOME/downloads/install.XXXXXX")"
trap 'node "$helper" rm "$work" 2>/dev/null || rm -rf "$work"' EXIT
helper="$work/helper.mjs"

# ── the helper: what install.sh does with zstd, jq and sha256sum, and the unpacking ──────────────
cat > "$helper" <<'CLAUDE_NODE_HELPER'
// The installer's helper, run by node: what install.sh does with zstd, jq and sha256sum, and
// what it leaves to `claude install` -- here, unpacking the JavaScript that Bun compiled into the
// release binary so that node can run it.
import fs from "node:fs";
import crypto from "node:crypto";
import zlib from "node:zlib";
import path from "node:path";
import { pipeline } from "node:stream/promises";

const [cmd, ...args] = process.argv.slice(2);
const die = (msg) => { process.stderr.write(msg + "\n"); process.exit(1); };

async function digest(file, algo, encoding) {
  const h = crypto.createHash(algo);
  await pipeline(fs.createReadStream(file), h);
  return h.digest(encoding);
}

// The payload Bun's `--compile` puts in the executable: on Linux the ELF section .bun, which is
// a u64 length and then the module graph, which ends with its offsets and "\n---- Bun! ----\n".
const TRAILER = Buffer.from("\n---- Bun! ----\n");
const ROOTS = ["/$bunfs/root/", "B:/~BUN/root/"];

function readAt(fd, offset, length) {
  const b = Buffer.alloc(length);
  let done = 0;
  while (done < length) {
    const n = fs.readSync(fd, b, done, length - done, offset + done);
    if (n === 0) die("unexpected end of file");
    done += n;
  }
  return b;
}

function bunSection(file) {
  const fd = fs.openSync(file, "r");
  try {
    const eh = readAt(fd, 0, 64);
    if (eh.readUInt32BE(0) !== 0x7f454c46 || eh[4] !== 2 || eh[5] !== 1) die(`${file}: not a 64-bit little-endian ELF file`);
    const shoff = Number(eh.readBigUInt64LE(0x28));
    const shentsize = eh.readUInt16LE(0x3a), shnum = eh.readUInt16LE(0x3c), shstrndx = eh.readUInt16LE(0x3e);
    const sh = readAt(fd, shoff, shentsize * shnum);
    const sec = (i) => ({
      name: sh.readUInt32LE(i * shentsize),
      offset: Number(sh.readBigUInt64LE(i * shentsize + 24)),
      size: Number(sh.readBigUInt64LE(i * shentsize + 32)),
    });
    const strtab = sec(shstrndx);
    const names = readAt(fd, strtab.offset, strtab.size);
    for (let i = 0; i < shnum; i++) {
      const s = sec(i);
      const end = names.indexOf(0, s.name);
      if (names.toString("latin1", s.name, end) !== ".bun") continue;
      const head = readAt(fd, s.offset, 8);
      const length = Number(head.readBigUInt64LE(0));
      if (length + 8 > s.size) die(".bun: bad length");
      return readAt(fd, s.offset + 8, length);
    }
    die(`${file}: no .bun section (not a Bun executable?)`);
  } finally {
    fs.closeSync(fd);
  }
}

// Bun's StandaloneModuleGraph: Offsets {u64 byte_count; StringPointer modules; u32 entry_point_id;
// StringPointer exec_argv; u32 flags} before the trailer, `modules` an array of CompiledModuleGraphFile
// {StringPointer name, contents, sourcemap, bytecode, ...; u8 encoding, loader, format, side}. The
// record's size has changed between Bun versions, so it is found: the one whose names all are paths.
function moduleGraph(p) {
  const t = p.lastIndexOf(TRAILER);
  if (t < 32) die(".bun: no module graph trailer");
  const modOff = p.readUInt32LE(t - 24), modLen = p.readUInt32LE(t - 20), entry = p.readUInt32LE(t - 16);
  const str = (o) => [p.readUInt32LE(o), p.readUInt32LE(o + 4)];
  for (const size of [52, 44, 48, 40, 36, 56, 60, 64]) {
    if (modLen % size) continue;
    const count = modLen / size, files = [];
    let ok = true;
    for (let k = 0; k < count && ok; k++) {
      const [no, nl] = str(modOff + k * size), [co, cl] = str(modOff + k * size + 8);
      if (no + nl > p.length || co + cl > p.length) { ok = false; break; }
      const name = p.toString("utf8", no, no + nl);
      const root = ROOTS.find((r) => name.startsWith(r));
      if (!root) { ok = false; break; }
      // the loader byte: 13 is Bun's text loader (require() gives the file's text)
      files.push({ name: name.slice(root.length), contents: p.subarray(co, co + cl), loader: p[modOff + k * size + size - 3] });
    }
    if (ok && files.length) return { files, entry: files[entry]?.name };
  }
  die(".bun: unknown module graph layout");
}

// Bun's code splitting turns a require() of an ES module into import.meta.require(chunk). Bun
// evaluates the chunk there and then, even while a module it imports is still being evaluated (a
// cycle); Node's require() of an ES module refuses that (ERR_REQUIRE_CYCLE_MODULE). The calls that
// run while their module is evaluated -- those outside every function -- become static imports
// (`import * as`), which Node evaluates with the cycle semantics of ES modules, as Bun did.
//
// topLevelCalls(src, call) finds them with a tokenizer that knows strings, templates, regular
// expressions and comments, which braces open a function body, and which functions are called
// where they are defined.
const TOKEN = /\s+|\/\/[^\n]*|\/\*[\s\S]*?\*\/|[A-Za-z_$\u0080-\uffff][\w$\u0080-\uffff]*|\d[\w.]*|=>|\?\?=?|\?\.(?!\d)|\.\.\.|[{}()[\];,?:"'`/]|[^\s\w$"'`/{}()[\];,?:]+/y;
const STRING = { '"': /"(?:[^"\\\n\r]|\\[\s\S])*"/y, "'": /'(?:[^'\\\n\r]|\\[\s\S])*'/y };
const TEMPLATE = /(?:[^`\\$]|\\[\s\S]|\$(?!\{))*/y;
const REGEXP = /\/(?:[^/\\[\n\r]|\\.|\[(?:[^\]\\\n\r]|\\.)*\])+\/[a-z]*/y;
// after these, a / starts a regular expression
const BEFORE_REGEXP = new Set(["return", "typeof", "case", "do", "else", "in", "instanceof", "new", "delete", "void",
  "throw", "yield", "await", "of", "extends"]);
const BLOCK_PARENS = new Set(["if", "for", "while", "switch", "catch", "with"]);
const BLOCK_WORDS = new Set(["else", "try", "finally", "do"]);
// after a function's end: it is called right there, `function(){...}(` or `(()=>{...})(`
const CALLED = /\s*\)?\s*\(/y, CALLED_WRAPPED = /\s*\(/y;
const calledAt = (re, src, i) => { re.lastIndex = i; return re.test(src); };

function topLevelCalls(src, call) {
  const found = [];
  // contexts: f (function body), b (block), o (object literal or class body), p (parens),
  // k (brackets), t (template substitution), a (an arrow function's expression body)
  const stack = [];
  const funcs = [];          // the f and a contexts open
  let prev = ";";            // the last significant token: ";" (statement start), "v" (a value),
                             // "op", ")" / "]" / "}" / "=>", or a keyword
  let parenOwner = "";       // what came before the "(" that the last ")" closed
  let closedBlock = false;   // the last "}" closed a statement block (a / after it is a regexp)
  let arrow = false;         // "=>" was the last token: a "{" next is its body
  let lastWord = "";         // the last word, which owns a "(" after it (if, for, function, f, ...)
  let i = 0;
  const n = src.length;
  const push = (c) => { stack.push(c); if (c.k === "f" || c.k === "a") funcs.push(c); };
  const pop = () => { const c = stack.pop(); if (c && (c.k === "f" || c.k === "a")) funcs.pop(); return c; };
  // arrow bodies end at , ; : or a closing bracket; `(x=>...)(` calls the outermost one
  const endArrows = (t) => {
    let last;
    while (stack.length && stack.at(-1).k === "a") last = pop();
    if (last && t === ")") last.called = calledAt(CALLED_WRAPPED, src, i);
  };
  const template = () => { // at the start of template text; leaves i after "`" or "${"
    TEMPLATE.lastIndex = i; TEMPLATE.exec(src); i = TEMPLATE.lastIndex;
    if (src[i] === "`") { i++; prev = "v"; return; }
    i += 2; push({ k: "t" }); prev = "op";
  };
  while (i < n) {
    TOKEN.lastIndex = i;
    const m = TOKEN.exec(src);
    if (!m) { i++; continue; }
    const t = m[0], c0 = t.charCodeAt(0);
    if (c0 <= 32 || (c0 === 47 && (t[1] === "/" || t[1] === "*"))) { i = TOKEN.lastIndex; continue; } // space, comment
    if (arrow && t !== "{") push({ k: "a", q: 0 });
    const wasArrow = arrow;
    arrow = false;
    if (t === '"' || t === "'") {
      const re = STRING[t]; re.lastIndex = i;
      if (!re.exec(src)) { i++; continue; }
      i = re.lastIndex; prev = "v"; continue;
    }
    if (t === "`") { i++; template(); continue; }
    if (t === "/") {
      const regexp = prev === ";" || prev === "op" || prev === "=>" || BEFORE_REGEXP.has(prev) || (prev === "}" && closedBlock)
        || (prev === ")" && BLOCK_PARENS.has(parenOwner));
      if (regexp) { REGEXP.lastIndex = i; if (REGEXP.exec(src)) { i = REGEXP.lastIndex; prev = "v"; continue; } }
      i++; prev = "op"; continue;
    }
    i = TOKEN.lastIndex;
    switch (t) {
      case "{": {
        let k;
        if (wasArrow) k = "f";
        else if (prev === ")") k = BLOCK_PARENS.has(parenOwner) ? "b" : "f";
        else if (prev === ";" || prev === "}" || BLOCK_WORDS.has(prev)) k = "b";
        else k = "o"; // an object literal, or a class body
        push({ k }); prev = "op"; continue;
      }
      case "}": {
        endArrows(t);
        const c = pop();
        if (c?.k === "t") { template(); continue; }
        if (c?.k === "f") c.called = calledAt(CALLED, src, i);
        closedBlock = c?.k === "b" || c?.k === "f";
        prev = "}"; continue;
      }
      case "(": push({ k: "p", owner: prev === "v" ? lastWord : prev }); prev = "op"; continue;
      case ")": endArrows(t); parenOwner = pop()?.owner ?? ""; prev = ")"; continue;
      case "[": push({ k: "k" }); prev = "op"; continue;
      case "]": endArrows(t); pop(); prev = "]"; continue;
      case ";": case ",": endArrows(t); prev = t === ";" ? ";" : "op"; continue;
      case "=>": arrow = true; prev = "=>"; continue;
      case "?": if (stack.at(-1)?.k === "a") stack.at(-1).q++; prev = "op"; continue;
      case ":": {
        const top = stack.at(-1);
        if (top?.k === "a") { if (top.q > 0) top.q--; else endArrows(t); }
        prev = "op"; continue;
      }
    }
    if (c0 === 95 || c0 === 36 || (c0 >= 65 && c0 <= 90) || (c0 >= 97 && c0 <= 122) || c0 >= 128) { // a word
      if (t === "globalThis" && src.startsWith(call, i - t.length)) {
        const start = i - t.length, q = start + call.length, end = src.indexOf('")', q);
        if (end > q) {
          found.push({ start, end: end + 2, path: src.slice(q, end), in: funcs.slice() });
          i = end + 2; prev = ")"; parenOwner = ""; continue;
        }
      }
      lastWord = t;
      prev = BEFORE_REGEXP.has(t) || BLOCK_WORDS.has(t) ? t : "v";
      continue;
    }
    if (c0 >= 48 && c0 <= 57) { prev = "v"; continue; }
    prev = "op"; // an operator
  }
  // the calls outside functions, or in functions called where they are (an IIFE at the top level)
  return { calls: found.filter((c) => c.in.every((f) => f.called)), balanced: stack.length === 0 };
}

// Rewrites one module's source: each chunk it requires at the top level becomes `import * as`.
function hoist(src, root) {
  const call = 'globalThis.__bunRequire("';
  if (!src.includes(call + root)) return src;
  const calls = topLevelCalls(src, call).calls.filter((c) => c.path.startsWith(root) && c.path.endsWith(".js"));
  if (!calls.length) return src;
  const names = new Map();
  for (const c of calls) if (!names.has(c.path)) names.set(c.path, `__bunReq${names.size}`);
  let out = "";
  for (const [p, v] of names) out += `import*as ${v} from"${p}";`;
  // every require of those chunks, also the ones in functions: it is the same namespace
  let s = src;
  for (const [p, v] of names) s = s.split(call + p + '")').join(v);
  return out + s;
}

const isJs = (name) => /\.(m?js|cjs)$/.test(name);

// Changes to the build's own code, each found by what the code does.
const PATCHES = [
  {
    // "Embedded search tools": the native executable is also bfs and ugrep, and the Bash tool's shell
    // gets find and grep functions that run it as them (exec -a bfs "$CLAUDE_CODE_EXECPATH" ...),
    // in place of the Glob and Grep tools. node is not them; off, Glob and Grep are back, on rg.
    name: "embedded search tools",
    re: /(function [\w$]+\(\)\{if\(![\w$]+\()"true"(\)\)return!1;if\([\w$]+\(\)\)return!1;return [\w$]+\.CLAUDE_CODE_ENTRYPOINT!=="local-agent"\})/g,
    to: '$1""$2',
  },
];

// Unpacks the release binary's modules into `dir`, as files node loads: the paths Bun gives them
// (/$bunfs/root/...) become `dir`'s, import.meta.require (Bun's require in an ES module) the
// shim's, and every module imports the shim first, so that `Bun` is there before its code runs
// (in worker threads too).
function extract(binary, dir) {
  const { files, entry } = moduleGraph(bunSection(binary));
  if (!entry) die(".bun: no entry point");
  const root = dir.replace(/\/+$/, "") + "/";
  const entryJs = entry + ".js";
  let js = 0, bytes = 0;
  const text = [];
  for (const f of files) {
    let name = f.name === entry ? entryJs : f.name;
    const out = path.join(dir, name);
    if (!out.startsWith(root)) die(`.bun: ${f.name} is outside the root`);
    fs.mkdirSync(path.dirname(out), { recursive: true });
    if (!isJs(name)) {
      fs.writeFileSync(out, f.contents);
      if (f.loader === 13) text.push(out);
      continue;
    }
    let s = f.contents.toString("utf8");
    for (const r of ROOTS) s = s.split(r + entry + '"').join(root + entryJs + '"').split(r).join(root);
    s = s.split("import.meta.require").join("globalThis.__bunRequire")
         .replace(/import\.meta\.dir\b(?!name)/g, "import.meta.dirname");
    for (const p of PATCHES) {
      const before = s;
      s = s.replace(p.re, p.to);
      if (s !== before) p.done = true;
    }
    s = hoist(s, root);
    const shim = path.relative(path.dirname(out), path.join(dir, "bun-shim.mjs"));
    // the module registers its namespace as its body starts: a require() of it from then on is
    // answered with it, as Bun answers, without Node's require() of an ES module
    s = `import "${shim.startsWith(".") ? shim : "./" + shim}";import*as __bunSelf from"./${path.basename(out)}";` +
      `globalThis.__bunRegister(${JSON.stringify(out)},__bunSelf);` + s;
    fs.writeFileSync(out, s);
    js++; bytes += s.length;
  }
  for (const p of PATCHES) if (!p.done) console.log(`warning: the build has changed, not patched: ${p.name}`);
  fs.writeFileSync(path.join(dir, "bun-text-assets.json"), JSON.stringify(text) + "\n");
  fs.writeFileSync(path.join(dir, "package.json"),
    JSON.stringify({ name: "claude-code-node", private: true, type: "module", main: entryJs }, null, 2) + "\n");
  console.log(`${files.length} files (${js} modules, ${(bytes / 1048576).toFixed(1)} MB of JavaScript), entry ${entryJs}`);
}

// An npm package's tarball into dir, less its first path component ("package/").
function untgz(file, dir) {
  const data = zlib.gunzipSync(fs.readFileSync(file)), base = path.resolve(dir) + path.sep;
  let off = 0, long = null;
  while (off + 512 <= data.length) {
    const h = data.subarray(off, off + 512);
    if (h.every((b) => b === 0)) break;
    const str = (a, b) => { const s = h.subarray(a, b), z = s.indexOf(0); return s.subarray(0, z < 0 ? s.length : z).toString("utf8"); };
    const size = parseInt(str(124, 136).trim() || "0", 8), type = String.fromCharCode(h[156] || 48);
    const body = data.subarray(off + 512, off + 512 + size);
    off += 512 + Math.ceil(size / 512) * 512;
    if (type === "x") { long = /(?:^|\n)\d+ path=([^\n]*)\n/.exec(body.toString("utf8"))?.[1] ?? long; continue; }
    if (type === "L") { long = body.toString("utf8").replace(/\0[\s\S]*$/, ""); continue; }
    if (type === "g") continue;
    const prefix = str(345, 500), name = long ?? (prefix ? prefix + "/" + str(0, 100) : str(0, 100));
    long = null;
    const rel = name.split("/").slice(1).join("/");
    if (!rel || (type !== "0" && type !== "7")) continue; // files; directories come with them
    const out = path.resolve(dir, rel);
    if (!out.startsWith(base)) die(`${file}: ${name} is outside the package`);
    fs.mkdirSync(path.dirname(out), { recursive: true });
    fs.writeFileSync(out, body);
  }
}

// rm -r. In a virtiofs folder (/work) a directory read while its entries are removed leaves some
// out, and busybox's rm -r (and Node's) then fails with ENOTEMPTY: read it whole, again until empty.
function removeTree(d) {
  let st;
  try { st = fs.lstatSync(d); } catch { return; }
  if (!st.isDirectory()) { fs.rmSync(d, { force: true }); return; }
  for (let pass = 0; pass < 100; pass++) {
    const names = fs.readdirSync(d);
    if (!names.length) { fs.rmdirSync(d); return; }
    for (const n of names) removeTree(path.join(d, n));
  }
  die(`could not remove ${d}`);
}

switch (cmd) {
  case "json": { // json FILE KEY.PATH...: the value, or nothing
    let v = JSON.parse(fs.readFileSync(args[0], "utf8"));
    for (const k of args[1].split(".")) v = v == null ? undefined : v[k];
    if (v !== undefined && v !== null) console.log(typeof v === "object" ? JSON.stringify(v) : String(v));
    break;
  }
  case "sha256": console.log(await digest(args[0], "sha256", "hex")); break;
  case "sri": { // sri FILE sha512-BASE64: exits 1 unless it matches
    const [algo, want] = args[1].split(/-(.*)/s);
    if ((await digest(args[0], algo, "base64")) !== want) die(`${args[0]}: ${algo} mismatch`);
    break;
  }
  case "untgz": untgz(args[0], args[1]); break;
  case "rm": for (const d of args) removeTree(d); break;
  case "unzst": // unzst IN OUT
    await pipeline(fs.createReadStream(args[0]), zlib.createZstdDecompress(), fs.createWriteStream(args[1]));
    break;
  case "extract": extract(args[0], args[1]); break;
  default: die(`usage: helper.mjs json|sha256|sri|unzst|untgz|rm|extract ...`);
}
CLAUDE_NODE_HELPER

if [[ "$TARGET" =~ ^[0-9] ]]; then
    version="$TARGET"
else
    version=$(download_file "$DOWNLOAD_BASE_URL/${TARGET:-latest}")
fi
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+ ]]; then
    echo "Failed to get a valid version from downloads.claude.ai (got unexpected content)." >&2
    echo "This can happen if the download service is unreachable or not allowed by the sandbox's network policy." >&2
    exit 1
fi

dir="$NODE_HOME/versions/$version"
if [[ -f "$dir/.complete" && -z "${CLAUDE_NODE_FORCE:-}" ]]; then
    echo "Claude Code $version is unpacked already ($dir)"
else
    echo "Downloading Claude Code $version ($platform)..."
    download_file "$DOWNLOAD_BASE_URL/$version/manifest.json" "$work/manifest.json"
    checksum=$(node "$helper" json "$work/manifest.json" "platforms.$platform.checksum")
    if [ -z "$checksum" ] || [[ ! "$checksum" =~ ^[a-f0-9]{64}$ ]]; then
        echo "Platform $platform not found in manifest" >&2
        exit 1
    fi

    binary="$work/claude-$version-$platform"
    verified=false
    if download_file "$DOWNLOAD_BASE_URL/$version/manifest.zst.json" "$work/manifest.zst.json" 2>/dev/null; then
        zst_checksum=$(node "$helper" json "$work/manifest.zst.json" "platforms.$platform.checksum" 2>/dev/null || true)
        if [[ "$zst_checksum" =~ ^[a-f0-9]{64}$ ]] \
            && download_file "$DOWNLOAD_BASE_URL/$version/$platform/claude.zst" "$binary.zst" \
            && [ "$(node "$helper" sha256 "$binary.zst")" = "$zst_checksum" ]; then
            node "$helper" unzst "$binary.zst" "$binary" && [ "$(node "$helper" sha256 "$binary")" = "$checksum" ] && verified=true
        fi
        rm -f "$binary.zst"
    fi
    if [ "$verified" = false ]; then
        if ! download_file "$DOWNLOAD_BASE_URL/$version/$platform/claude" "$binary"; then
            echo "Download failed" >&2
            exit 1
        fi
        if [ "$(node "$helper" sha256 "$binary")" != "$checksum" ]; then
            echo "Checksum verification failed" >&2
            exit 1
        fi
    fi

    # The build's paths are absolute: it is unpacked where it stays.
    echo "Unpacking..."
    node "$helper" rm "$dir"
    if ! node "$helper" extract "$binary" "$dir"; then
        node "$helper" rm "$dir" || true
        exit 1
    fi
    rm -f "$binary"

    for package in "${PACKAGES[@]}"; do
        read -r name pversion integrity <<<"$package"
        download_file "$REGISTRY/$name/-/$name-$pversion.tgz" "$work/$name.tgz"
        node "$helper" sri "$work/$name.tgz" "$integrity"
        node "$helper" untgz "$work/$name.tgz" "$dir/node_modules/$name"
    done
    # Bun's node-fetch is the runtime's fetch (the build imports it for Google's auth library)
    mkdir -p "$dir/node_modules/node-fetch"
    echo '{"name": "node-fetch", "version": "3.3.2-bun", "main": "index.js"}' > "$dir/node_modules/node-fetch/package.json"
    echo 'module.exports = Object.assign((...a) => fetch(...a), { default: (...a) => fetch(...a), Headers, Request, Response, FormData });' \
        > "$dir/node_modules/node-fetch/index.js"

    # ── Bun's API on Node's ─────────────────────────────────────────────────────────────────────
    cat > "$dir/bun-shim.mjs" <<'CLAUDE_NODE_SHIM'
// Bun, for Claude Code's release build on Node: the part of Bun's API the build uses, on Node's.
// Every module of the build imports this first (claude-code-node.sh puts the import there).
// What is left out (Bun.serve, listen, connect, Terminal, Transpiler, SQL, WebView, ...) belongs
// to features that check for it or that a sandbox has no use for; they fail as they would on a
// Bun without them.
import module, { createRequire } from "node:module";
import childProcess from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { Readable } from "node:stream";
import { fileURLToPath, pathToFileURL } from "node:url";
import util from "node:util";
import zlib from "node:zlib";

const require = createRequire(import.meta.url);

// import.meta.require: Node's require, but a module that has started (each registers itself as its
// body starts) is answered with its namespace, as Bun answers, and the files Bun loads as text
// give their text.
let textAssets;
const modules = new Map();
function bunRequire(id) {
  if (typeof id === "string" && id.startsWith("/")) {
    const ns = modules.get(id);
    if (ns) return ns;
    textAssets ??= new Set(JSON.parse(fs.readFileSync(new URL("./bun-text-assets.json", import.meta.url), "utf8")));
    if (textAssets.has(id)) return fs.readFileSync(id, "utf8");
  }
  return require(id);
}
Object.assign(bunRequire, { resolve: require.resolve, cache: require.cache, main: require.main, extensions: require.extensions });

// ── text: widths, ANSI escapes, wrapping, slicing ─────────────────────────────────────────────────
// East Asian Width (Unicode 16): W and F ranges, and A, delta-encoded "gap.length" in hex.
const WIDE = "1100.5f,11bb.1,e.1,bf.3,4.0,3.0,20a.1,16.1,1b.7,11.b,2c.0,b.5,4.0,e.0,9.1,12.1,6.1,9.0,6.0,16.0,8.1,2.0,5.0,3.0,8.0,5.1,1d.0,24.0,2.0,5.2,2.0,3e.2,19.0,f.0,35c.1,34.0,5.0,32b.19,2.58,d.d5,1b.4e,3.55,3.66,6.2a,2.5d,2.55,a.2f,2.27,9.723c,4.36,49a.1c,284.2ba3,215d.1ff,311.9,17.22,2.12,2.3,96.5f,80.6,6ffa.4,c.1,f.17f7,9.4d5,2a.9,22e8.3,2.6,2.1,2.122,10.0,1e.2,3.0,f.3,9.18b,2005.56,a.16,1c8e.0,cb.0,bf.0,3.9,66.2,e.2b,5.8,8.1,f.5,9b.20,d.8,2.45,2.15,d.2a,5.4,d.10,4.0,4.46,2.0,2.ba,3.3e,e.3,2.17,13.0,1b.1,e.0,57.54,31.45,7.0,4.2,3.2,5.3,c.1,8.8,e4.b,5.0,11c.2e,2.9,2.b8,71.c,4.9,6.37,8.e,3.a,7.8,508.fffd,3.fffd";
const AMBIGUOUS = "a1.0,3.0,3.1,2.0,3.1,2.4,2.4,2.3,7.0,a.0,7.1,6.3,5.0,2.2,2.1,3.0,2.1,4.3,2.0,2.0,3.0,10.0,2.0,8.0,b.1,4.0,6.2,5.0,7.3,2.0,4.3,2.0,5.1,13.1,4.0,63.0,2.0,2.0,2.0,2.0,2.0,2.0,2.0,75.0,10.0,63.0,3.0,2.2,2.0,3.0,8.3,2.0,2.0,21.6f,22.10,2.6,8.10,2.6,38.0,f.3f,2.0,1bbf.0,3.3,2.1,3.1,3.2,2.3,9.0,2.1,2.0,6.0,3.0,36.0,b.0,2.3,28.0,57.0,2.0,4.0,a.0,3.0,b.1,4.0,5.0,28.1,7.3,2.b,5.9,10.0,7.9,1f.1,19.0,2.0,13.0,19.0,2.1,4.1,3.0,4.0,2.0,4.0,5.0,3.3,3.0,2.0,2.5,2.0,6.3,5.1,b.0,4.0,6.0,e.1,3.3,3.1,3.1,13.1,3.1,e.0,4.0,c.0,1a.0,53.0,14e.89,2.60,5.23,d.f,3.3,b.1,2.6,9.1,3.1,5.1,3.1,5.2,3.0,3.3,11.3,a.0,16.1,3.0,5.1,d.0,2.0,22.0,2.0,1e.1,2.2,2.3,2.1,2.0,2f.1,20.0,7.7,2.4,2.c,2.0,5.1,2.6,3.0,2.3,2.1,2.1,3e.0,39.9,3d7.3,6ef.7,cbb1.f,1ee.0,f103.a,6.1d,3.39,7.1d,2.1,b.11,c0f54.ef";
const decode = (s) => {
  const out = []; let prev = 0;
  for (const p of s.split(",")) {
    const [gap, len] = p.split(".").map((h) => parseInt(h, 16));
    out.push(prev + gap, prev + gap + len); prev += gap + len;
  }
  return Int32Array.from(out);
};
const WIDE_R = decode(WIDE), AMBIGUOUS_R = decode(AMBIGUOUS);
const inRanges = (r, cp) => {
  let lo = 0, hi = r.length / 2 - 1;
  if (cp < r[0] || cp > r[r.length - 1]) return false;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (cp < r[2 * mid]) hi = mid - 1; else if (cp > r[2 * mid + 1]) lo = mid + 1; else return true;
  }
  return false;
};

const ANSI_RE = /[\u001B\u009B](?:\][^\u0007\u001B]*(?:\u0007|\u001B\\)|[P^_][^\u001B]*\u001B\\|[[()#;?]*(?:\d{1,4}(?:[;:]\d{0,4})*)?[\dA-PR-TZcf-nq-uy=><~]|[@-Z\\-_])/g;
const stripANSI = (s) => (typeof s === "string" && (s.includes("\u001B") || s.includes("\u009B")) ? s.replace(ANSI_RE, "") : String(s ?? ""));

const ZERO_RE = /^[\p{Mn}\p{Me}\p{Cf}\p{Cc}\p{Cs}ᅠ-ᇿ​-‏︀-️\u{E0000}-\u{E0FFF}]/u;
const PICTO_RE = /\p{Extended_Pictographic}/u;
const EMOJI_PRES_RE = /^\p{Emoji_Presentation}/u;
const RI_RE = /^[\u{1F1E6}-\u{1F1FF}]{2}/u;
let segmenter;
const graphemes = (s) => (segmenter ??= new Intl.Segmenter()).segment(s);
const ASCII_RE = /^[\x20-\x7e]*$/;

// The cells one grapheme takes in a terminal: 0, 1 or 2.
function graphemeWidth(g, ambiguousIsNarrow = true) {
  const cp = g.codePointAt(0);
  if (cp < 0x7f) return cp < 0x20 ? 0 : 1;
  if (cp <= 0x9f) return 0;
  if (g.length > 1) {
    if (RI_RE.test(g) || g.includes("⃣")) return 2;
    if (PICTO_RE.test(g) && (g.includes("️") || g.includes("‍") || EMOJI_PRES_RE.test(g))) return 2;
  }
  if (ZERO_RE.test(g)) return 0;
  if (EMOJI_PRES_RE.test(g) || inRanges(WIDE_R, cp)) return 2;
  if (!ambiguousIsNarrow && inRanges(AMBIGUOUS_R, cp)) return 2;
  return 1;
}

function stringWidth(s, options) {
  if (typeof s !== "string") s = String(s ?? "");
  if (!s) return 0;
  const narrow = options?.ambiguousIsNarrow ?? true;
  if (!options?.countAnsiEscapeCodes) s = stripANSI(s);
  if (ASCII_RE.test(s)) return s.length;
  let w = 0;
  for (const { segment } of graphemes(s)) w += graphemeWidth(segment, narrow);
  return w;
}

// SGR codes and the code that ends each (ansi-styles' table, as wrap-ansi uses it).
const SGR_END = new Map([[0, 0], [1, 22], [2, 22], [3, 23], [4, 24], [53, 55], [7, 27], [8, 28], [9, 29],
  ...[30, 31, 32, 33, 34, 35, 36, 37, 90, 91, 92, 93, 94, 95, 96, 97].map((c) => [c, 39]),
  ...[40, 41, 42, 43, 44, 45, 46, 47, 100, 101, 102, 103, 104, 105, 106, 107].map((c) => [c, 49])]);

// wrap-ansi 9's algorithm (MIT, Sindre Sorhus et al.).
const ESC = new Set(["\u001B", "\u009B"]), LINK = "]8;;", BEL = "\u0007";
function wrapWord(rows, word, columns) {
  const chars = [...word];
  let inEsc = false, inLink = false, visible = stringWidth(stripANSI(rows.at(-1)));
  for (const [i, ch] of chars.entries()) {
    const len = stringWidth(ch);
    if (visible + len <= columns) rows[rows.length - 1] += ch; else { rows.push(ch); visible = 0; }
    if (ESC.has(ch)) { inEsc = true; inLink = chars.slice(i + 1, i + 1 + LINK.length).join("") === LINK; }
    if (inEsc) {
      if (inLink) { if (ch === BEL) inEsc = inLink = false; } else if (ch === "m") inEsc = false;
      continue;
    }
    visible += len;
    if (visible === columns && i < chars.length - 1) { rows.push(""); visible = 0; }
  }
  if (!visible && rows.at(-1).length > 0 && rows.length > 1) rows[rows.length - 2] += rows.pop();
}
function trimRight(s) {
  const words = s.split(" ");
  let last = words.length;
  while (last > 0 && stringWidth(words[last - 1]) === 0) last--;
  return last === words.length ? s : words.slice(0, last).join(" ") + words.slice(last).join("");
}
function wrapLine(string, columns, o) {
  if (o.trim !== false && string.trim() === "") return "";
  const words = string.split(" "), lengths = words.map((w) => stringWidth(w));
  let rows = [""];
  for (const [i, word] of words.entries()) {
    if (o.trim !== false) rows[rows.length - 1] = rows.at(-1).trimStart();
    let rowLength = stringWidth(rows.at(-1));
    if (i !== 0) {
      if (rowLength >= columns && (o.wordWrap === false || o.trim === false)) { rows.push(""); rowLength = 0; }
      if (rowLength > 0 || o.trim === false) { rows[rows.length - 1] += " "; rowLength++; }
    }
    if (o.hard && lengths[i] > columns) {
      const remaining = columns - rowLength;
      const thisLine = 1 + Math.floor((lengths[i] - remaining - 1) / columns);
      const nextLine = Math.floor((lengths[i] - 1) / columns);
      if (nextLine < thisLine) rows.push("");
      wrapWord(rows, word, columns);
      continue;
    }
    if (rowLength + lengths[i] > columns && rowLength > 0 && lengths[i] > 0) {
      if (o.wordWrap === false && rowLength < columns) { wrapWord(rows, word, columns); continue; }
      rows.push("");
    }
    if (rowLength + lengths[i] > columns && o.wordWrap === false) { wrapWord(rows, word, columns); continue; }
    rows[rows.length - 1] += word;
  }
  if (o.trim !== false) rows = rows.map(trimRight);
  const pre = rows.join("\n"), chars = [...pre];
  let out = "", code, url, at = 0;
  for (const [i, ch] of chars.entries()) {
    out += ch;
    if (ESC.has(ch)) {
      const m = /(?:\[(?<code>\d+)m|\]8;;(?<uri>.*?)\u0007)/.exec(pre.slice(at));
      if (m?.groups.code !== undefined) { const c = Number(m.groups.code); code = c === 39 ? undefined : c; }
      else if (m?.groups.uri !== undefined) url = m.groups.uri || undefined;
    }
    const end = SGR_END.get(Number(code));
    if (chars[i + 1] === "\n") {
      if (url) out += `\u001B]8;;${BEL}`;
      if (code && end) out += `\u001B[${end}m`;
    } else if (ch === "\n") {
      if (code && end) out += `\u001B[${code}m`;
      if (url) out += `\u001B]8;;${url}${BEL}`;
    }
    at += ch.length;
  }
  return out;
}
function wrapAnsi(s, columns, options = {}) {
  return String(s).normalize().replaceAll("\r\n", "\n").split("\n").map((l) => wrapLine(l, columns, options ?? {})).join("\n");
}

// The text in columns [start, end), with every escape sequence kept (they take no columns, and keep
// the styles and links as they were); a wide character that does not fit is left out.
const TOKEN_RE = new RegExp(`(${ANSI_RE.source})`, "g");
function sliceAnsi(s, start = 0, end) {
  s = String(s);
  if (end === undefined) end = Infinity;
  let col = 0, out = "";
  for (const part of s.split(TOKEN_RE)) {
    if (!part) continue;
    if (ESC.has(part[0]) && part.replace(ANSI_RE, "") === "") { out += part; continue; }
    if (col >= end && ASCII_RE.test(part)) continue;
    for (const { segment } of graphemes(part)) {
      const w = graphemeWidth(segment);
      if (col >= start && col + w <= end && (w > 0 || col < end)) out += segment;
      else if (w === 0 && col > start && col <= end) out += segment;
      col += w;
    }
  }
  return out;
}

// ── hashes ───────────────────────────────────────────────────────────────────────────────────────
// Bun's are wyhash and friends; the build uses them as keys it makes and reads itself, so any
// stable 64-bit hash does.
const bytes = (d) => (typeof d === "string" ? Buffer.from(d) : ArrayBuffer.isView(d) ? Buffer.from(d.buffer, d.byteOffset, d.byteLength) : d instanceof ArrayBuffer ? Buffer.from(d) : Buffer.from(String(d)));
const hash64 = (algo) => (data, seed = 0) => {
  const h = crypto.createHash("sha256").update(algo).update(String(seed)).update(bytes(data)).digest();
  return h.readBigUInt64LE(0);
};
const hash32 = (algo) => (data, seed = 0) => Number(hash64(algo)(data, seed) & 0xffffffffn);
let crcTable;
function crc32(data, crc = 0) {
  const b = bytes(data);
  if (zlib.crc32) return zlib.crc32(b, crc);
  crcTable ??= Int32Array.from({ length: 256 }, (_, n) => { for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1; return n; });
  crc = ~crc;
  for (let i = 0; i < b.length; i++) crc = crcTable[(crc ^ b[i]) & 0xff] ^ (crc >>> 8);
  return ~crc >>> 0;
}
const hash = Object.assign(hash64("wyhash"), {
  wyhash: hash64("wyhash"), xxHash64: hash64("xxh64"), xxHash3: hash64("xxh3"), cityHash64: hash64("city64"),
  murmur64v2: hash64("murmur64"), rapidhash: hash64("rapid"), xxHash32: hash32("xxh32"), cityHash32: hash32("city32"),
  murmur32v2: hash32("murmur32v2"), murmur32v3: hash32("murmur32v3"), crc32,
  adler32: (d) => { const b = bytes(d); let a = 1, c = 0; for (const x of b) { a = (a + x) % 65521; c = (c + a) % 65521; } return ((c << 16) | a) >>> 0; },
});
const hasher = (algo) => class {
  #h = crypto.createHash(algo);
  static hash(data, encoding) { const d = crypto.createHash(algo).update(bytes(data)).digest(); return typeof encoding === "string" ? d.toString(encoding) : encoding ? (encoding.set(d), encoding) : new Uint8Array(d); }
  static get byteLength() { return crypto.createHash(algo).digest().length; }
  update(data) { this.#h.update(bytes(data)); return this; }
  digest(encoding) { const d = this.#h.digest(); return typeof encoding === "string" ? d.toString(encoding) : new Uint8Array(d); }
};

class CryptoHasher {
  #h; algorithm;
  constructor(algorithm, key) { this.algorithm = algorithm; this.#h = key ? crypto.createHmac(algorithm, bytes(key)) : crypto.createHash(algorithm); }
  update(data) { this.#h.update(bytes(data)); return this; }
  digest(encoding) { const d = this.#h.digest(); return typeof encoding === "string" ? d.toString(encoding) : new Uint8Array(d); }
  copy() { const c = Object.create(CryptoHasher.prototype); c.algorithm = this.algorithm; c.#h = this.#h.copy(); return c; }
  static hash(algorithm, data, encoding) { return new CryptoHasher(algorithm).update(data).digest(encoding); }
}

// ── semver ───────────────────────────────────────────────────────────────────────────────────────
const SEMVER_RE = /^\s*[v=]*\s*(\d+)(?:\.(\d+|[xX*]))?(?:\.(\d+|[xX*]))?(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?\s*$/;
function parseVersion(v) {
  const m = SEMVER_RE.exec(String(v));
  if (!m) throw new TypeError(`Invalid SemVer: ${v}`);
  const n = (x) => (x === undefined || /[xX*]/.test(x) ? undefined : Number(x));
  return { major: Number(m[1]), minor: n(m[2]), patch: n(m[3]), pre: m[4] ? m[4].split(".") : [] };
}
function comparePre(a, b) {
  if (!a.length || !b.length) return a.length ? -1 : b.length ? 1 : 0;
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if (a[i] === undefined) return -1;
    if (b[i] === undefined) return 1;
    if (a[i] === b[i]) continue;
    const na = /^\d+$/.test(a[i]), nb = /^\d+$/.test(b[i]);
    if (na && nb) return Math.sign(Number(a[i]) - Number(b[i]));
    if (na !== nb) return na ? -1 : 1;
    return a[i] < b[i] ? -1 : 1;
  }
  return 0;
}
function order(a, b) {
  const x = typeof a === "object" ? a : parseVersion(a), y = typeof b === "object" ? b : parseVersion(b);
  for (const k of ["major", "minor", "patch"]) {
    const d = (x[k] ?? 0) - (y[k] ?? 0);
    if (d) return Math.sign(d);
  }
  return comparePre(x.pre, y.pre);
}
// One comparator set ("^1.2 <2.0.0-0", ">=1 <2", "1.2.x", "1 - 2"): [op, version] pairs.
function comparators(set) {
  const out = [];
  const hy = /^\s*(\S+)\s+-\s+(\S+)\s*$/.exec(set);
  if (hy) {
    const lo = parseVersion(hy[1]), hi = parseVersion(hy[2]);
    out.push([">=", { ...lo, minor: lo.minor ?? 0, patch: lo.patch ?? 0 }]);
    if (hi.minor === undefined) out.push(["<", { major: hi.major + 1, minor: 0, patch: 0, pre: ["0"] }]);
    else if (hi.patch === undefined) out.push(["<", { major: hi.major, minor: hi.minor + 1, patch: 0, pre: ["0"] }]);
    else out.push(["<=", hi]);
    return out;
  }
  for (const tok of set.trim().replace(/([<>=~^]+)\s+/g, "$1").split(/\s+/)) {
    if (!tok || tok === "*" || /^[xX]$/.test(tok)) continue;
    const m = /^(\^|~>?|[<>]=?|=)?(.*)$/.exec(tok), op = m[1] ?? "", v = parseVersion(m[2]);
    const { major: M, minor: m2, patch: p } = v;
    const at = (a, b, c, pre = []) => ({ major: a, minor: b, patch: c, pre });
    if (op === "^") {
      out.push([">=", at(M, m2 ?? 0, p ?? 0, v.pre)]);
      if (M > 0 || m2 === undefined) out.push(["<", at(M + 1, 0, 0, ["0"])]);
      else if (m2 > 0 || p === undefined) out.push(["<", at(0, m2 + 1, 0, ["0"])]);
      else out.push(["<", at(0, 0, p + 1, ["0"])]);
    } else if (op.startsWith("~")) {
      out.push([">=", at(M, m2 ?? 0, p ?? 0, v.pre)]);
      out.push(["<", m2 === undefined ? at(M + 1, 0, 0, ["0"]) : at(M, m2 + 1, 0, ["0"])]);
    } else if (m2 === undefined || p === undefined) { // x-ranges
      const lo = at(M, m2 ?? 0, 0), hi = m2 === undefined ? at(M + 1, 0, 0, ["0"]) : at(M, m2 + 1, 0, ["0"]);
      if (op === "" || op === "=") out.push([">=", lo], ["<", hi]);
      else if (op === ">") out.push([">=", hi]);
      else if (op === ">=") out.push([">=", lo]);
      else if (op === "<") out.push(["<", { ...lo, pre: ["0"] }]);
      else out.push(["<", hi]);
    } else out.push([op || "=", v]);
  }
  return out;
}
function satisfies(version, range) {
  let v;
  try { v = parseVersion(version); } catch { return false; }
  if (v.minor === undefined || v.patch === undefined) return false;
  return String(range).split("||").some((set) => {
    let cs;
    try { cs = comparators(set); } catch { return false; }
    const ok = cs.every(([op, c]) => {
      const d = order(v, c);
      return op === "<" ? d < 0 : op === "<=" ? d <= 0 : op === ">" ? d > 0 : op === ">=" ? d >= 0 : d === 0;
    });
    // a prerelease only satisfies a set that names a prerelease of the same version
    return ok && (!v.pre.length || cs.some(([, c]) => c.pre.length && c.pre[0] !== "0" && c.major === v.major && c.minor === v.minor && c.patch === v.patch));
  });
}

// ── YAML, TOML (the add-on's packages beside the build) ─────────────────────────────────────────
let yaml, toml;
const YAML = {
  parse(text) {
    yaml ??= require("yaml");
    const docs = yaml.parseAllDocuments(String(text), { prettyErrors: true });
    if (!Array.isArray(docs)) return docs.toJS();  // an empty source
    for (const d of docs) if (d.errors.length) throw d.errors[0];
    if (docs.length === 0) return null;
    return docs.length === 1 ? docs[0].toJS() : docs.map((d) => d.toJS());
  },
  stringify(value, replacer, space) { yaml ??= require("yaml"); return yaml.stringify(value, replacer, { indent: typeof space === "number" ? space : 2 }); },
};
const TOML = { parse(text) { toml ??= require("smol-toml"); return toml.parse(String(text)); } };

// ── files and processes ──────────────────────────────────────────────────────────────────────────
class BunFile {
  constructor(p, options) { this.name = p instanceof URL ? p.pathname : p; this.type = options?.type ?? "application/octet-stream"; }
  get size() { try { return typeof this.name === "number" ? fs.fstatSync(this.name).size : fs.statSync(this.name).size; } catch { return 0; } }
  get lastModified() { try { return fs.statSync(this.name).mtimeMs; } catch { return 0; } }
  async exists() { try { await fs.promises.access(this.name); return true; } catch { return false; } }
  async text() { return fs.promises.readFile(this.name, "utf8"); }
  async json() { return JSON.parse(await this.text()); }
  async bytes() { return new Uint8Array(await fs.promises.readFile(this.name)); }
  async arrayBuffer() { const b = await fs.promises.readFile(this.name); return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength); }
  stream() { return Readable.toWeb(fs.createReadStream(this.name)); }
  slice(start, end) { const f = this, b = fs.readFileSync(this.name).subarray(start, end); return Object.assign(new Blob([b]), { name: f.name }); }
  async write(data) { return write(this.name, data); }
  async delete() { await fs.promises.rm(this.name, { force: true }); }
  unlink() { return this.delete(); }
  stat() { return fs.promises.stat(this.name); }
  writer() {
    const fd = fs.openSync(this.name, "w");
    return { write(d) { const b = bytes(d); fs.writeSync(fd, b); return b.length; }, flush() { return 0; }, end() { fs.closeSync(fd); return 0; }, ref() {}, unref() {} };
  }
}
const file = (p, options) => new BunFile(p, options);
async function write(dest, data) {
  const target = dest instanceof BunFile ? dest.name : dest;
  let body = data;
  if (data instanceof BunFile) body = await fs.promises.readFile(data.name);
  else if (data instanceof Response || data instanceof Blob) body = Buffer.from(await data.arrayBuffer());
  else if (!(typeof data === "string")) body = bytes(data);
  if (typeof target === "number") { fs.writeSync(target, body); return body.length; }
  await fs.promises.writeFile(target, body);
  return Buffer.byteLength(body);
}

function which(cmd, options) {
  if (!cmd) return null;
  const ok = (p) => { try { fs.accessSync(p, fs.constants.X_OK); return fs.statSync(p).isFile(); } catch { return false; } };
  if (cmd.includes("/")) { const p = path.resolve(options?.cwd ?? process.cwd(), cmd); return ok(p) ? p : null; }
  for (const dir of (options?.PATH ?? process.env.PATH ?? "").split(":")) {
    if (!dir) continue;
    const p = path.join(path.resolve(options?.cwd ?? process.cwd(), dir), cmd);
    if (ok(p)) return p;
  }
  return null;
}

const stdioOf = (s, input) => {
  if (s === undefined || s === null) return input;
  if (s === "inherit" || s === "pipe" || s === "ignore" || typeof s === "number") return s;
  if (s instanceof BunFile) return typeof s.name === "number" ? s.name : fs.openSync(s.name, "a");
  return "pipe"; // a string, buffer, Blob or Response to feed in
};
function spawnOptions(a, b) {
  const o = Array.isArray(a) ? { ...(b ?? {}), cmd: a } : { ...a };
  const io = o.stdio ?? [o.stdin, o.stdout, o.stderr];
  return { o, io: [io[0] ?? "ignore", io[1] ?? "pipe", io[2] ?? "inherit"] };
}
const notFound = (cmd) => Object.assign(new Error(`Executable not found in $PATH: "${cmd}"`), { code: "ENOENT", errno: -2, path: cmd, syscall: "spawn" });

function spawn(a, b) {
  const { o, io } = spawnOptions(a, b);
  const [cmd, ...args] = o.cmd.map(String);
  const env = o.env ?? process.env;
  if (!which(cmd, { PATH: env.PATH, cwd: o.cwd })) throw notFound(cmd);
  const cp = childProcess.spawn(cmd, args, {
    cwd: o.cwd, env, argv0: o.argv0, detached: !!o.detached, windowsHide: true,
    stdio: io.map((s, i) => stdioOf(s, i === 0 ? "ignore" : "pipe")),
  });
  const feed = io[0];
  if (cp.stdin && feed !== "pipe" && typeof feed !== "number" && feed !== "inherit") {
    (async () => {
      const d = typeof feed === "string" ? feed : feed instanceof Blob || feed instanceof Response ? Buffer.from(await feed.arrayBuffer()) : bytes(feed);
      cp.stdin.end(d);
    })().catch(() => {});
  }
  let resolveExit;
  const proc = {
    pid: cp.pid, exitCode: null, signalCode: null, killed: false,
    exited: new Promise((r) => (resolveExit = r)),
    stdout: cp.stdout ? Readable.toWeb(cp.stdout) : undefined,
    stderr: cp.stderr ? Readable.toWeb(cp.stderr) : undefined,
    stdin: feed === "pipe" && cp.stdin ? {
      write(d) { const b = bytes(d); cp.stdin.write(b); return b.length; },
      flush() { return 0; }, end(e) { if (e !== undefined) cp.stdin.write(bytes(e)); cp.stdin.end(); return 0; },
      ref() {}, unref() { cp.stdin.unref?.(); },
    } : undefined,
    kill(sig) { proc.killed = true; try { cp.kill(sig); } catch {} },
    ref() { cp.ref(); }, unref() { cp.unref(); for (const s of [cp.stdout, cp.stderr, cp.stdin]) s?.unref?.(); },
    resourceUsage() { return undefined; },
    async [Symbol.asyncDispose]() { proc.kill(); await proc.exited; },
  };
  cp.on("error", (e) => { proc.exitCode ??= 1; resolveExit(1); o.onExit?.(proc, 1, null, e); });
  cp.on("exit", (code, signal) => {
    proc.exitCode = code; proc.signalCode = signal;
    const status = code ?? 128 + (os.constants.signals[signal] ?? 0);
    resolveExit(status); o.onExit?.(proc, code, signal);
  });
  return proc;
}
function spawnSync(a, b) {
  const { o, io } = spawnOptions(a, b);
  const [cmd, ...args] = o.cmd.map(String);
  const env = o.env ?? process.env;
  if (!which(cmd, { PATH: env.PATH, cwd: o.cwd })) throw notFound(cmd);
  const feed = io[0];
  const input = feed !== "pipe" && feed !== "inherit" && feed !== "ignore" && typeof feed !== "number" && !(feed instanceof BunFile) ? (typeof feed === "string" ? feed : bytes(feed)) : undefined;
  const r = childProcess.spawnSync(cmd, args, {
    cwd: o.cwd, env, argv0: o.argv0, input, maxBuffer: o.maxBuffer ?? 1 << 30, timeout: o.timeout, killSignal: o.killSignal, windowsHide: true,
    stdio: io.map((s, i) => (i === 0 && input !== undefined ? "pipe" : stdioOf(s, i === 0 ? "ignore" : "pipe"))),
  });
  return {
    pid: r.pid, exitCode: r.status, signalCode: r.signal, success: r.status === 0,
    stdout: r.stdout ?? undefined, stderr: r.stderr ?? undefined, exitedDueToTimeout: r.error?.code === "ETIMEDOUT" || undefined,
  };
}

const stdin = {
  stream: () => Readable.toWeb(process.stdin),
  text: async () => { const c = []; for await (const d of process.stdin) c.push(d); return Buffer.concat(c).toString("utf8"); },
  async json() { return JSON.parse(await this.text()); },
  get name() { return 0; },
};
const fdFile = (fd) => Object.assign(new BunFile(fd), { writer() { return { write(d) { const b = bytes(d); fs.writeSync(fd, b); return b.length; }, flush() { return 0; }, end() { return 0; } }; } });

function sleepSync(ms) { Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, Math.max(0, Number(ms) || 0)); }

// ── Bun.ant.CellSegmenter: the terminal renderer's text-to-cells step ────────────────────────────
// Claude Code's Ink writes each line of styled text into a screen of cells through this native class
// of Anthropic's Bun. segment() splits a line into graphemes (interned in .graphemes), each with its
// width and its run of style (an SGR key in .sgrKeys/.sgrCloseKeys) and link (.uris); paint() and
// setCell() write cells into the screen: pairs of Int32 [char id, style<<17 | link<<2 | width kind],
// a wide character as a head and a spacer tail. Both return the columns they changed, packed as
// end + first * 2^20 + last * 2^36.
const SGR_END_OF = (p) => {
  const n = Number(p.split(/[;:]/)[0]);
  if (n === 0) return "";
  if (n === 1 || n === 2) return "22";
  if (n === 3) return "23";
  if (n === 4 || n === 21) return "24";
  if (n === 5 || n === 6) return "25";
  if (n === 7) return "27";
  if (n === 8) return "28";
  if (n === 9) return "29";
  if (n === 53) return "55";
  if ((n >= 30 && n <= 38) || (n >= 90 && n <= 97)) return "39";
  if ((n >= 40 && n <= 48) || (n >= 100 && n <= 107)) return "49";
  if (n === 58) return "59";
  return null;
};
const SGR_ENDS = new Set(["22", "23", "24", "25", "27", "28", "29", "39", "49", "55", "59"]);
// one escape sequence, or a run of text without one
const SEG_TOKEN = /\u001B\[([0-9;:?]*)([@-~])|\u009B([0-9;:?]*)([@-~])|\u001B\]([^\u0007\u001B]*)(?:\u0007|\u001B\\)|\u001B[P^_][^\u001B]*\u001B\\|\u001B[@-Z\\-_]|[^\u001B\u009B]+/g;
const PRINTABLE = /^[\x20-\x7e]*$/;

class CellSegmenter {
  constructor(o = {}) {
    const s = o.screen ?? {};
    this.narrowAmbiguous = o.ambiguousIsNarrow ?? true;
    this.substitute = (o.substitute ?? []).map(([a, b]) => [a, b]);
    this.k = {
      mask: s.widthMask ?? 3, narrow: s.narrow ?? 0, wide: s.wide ?? 1, tail: s.spacerTail ?? 2, head: s.spacerHead ?? 3,
      empty: s.emptyCharIndex ?? 0, spacer: s.spacerCharIndex ?? 1, emptyWord: s.emptyWord ?? 0, tab: s.tabWidth ?? 8,
    };
    this.graphemes = []; this.graphemeIds = new Map();
    this.sgrKeys = [""]; this.sgrCloseKeys = [""]; this.sgrIds = new Map([["", 0]]);
    this.uris = [""]; this.uriIds = new Map([["", 0]]);
  }
  #grapheme(g) {
    let i = this.graphemeIds.get(g);
    if (i === undefined) { i = this.graphemes.length; this.graphemes.push(g); this.graphemeIds.set(g, i); }
    return i;
  }
  #sgr(styles) {
    if (!styles.length) return 0;
    const key = styles.map((s) => s.code).join("\0");
    let i = this.sgrIds.get(key);
    if (i === undefined) {
      i = this.sgrKeys.length;
      this.sgrKeys.push(key); this.sgrCloseKeys.push(styles.map((s) => s.end).join("\0")); this.sgrIds.set(key, i);
    }
    return i;
  }
  #uri(u) {
    let i = this.uriIds.get(u);
    if (i === undefined) { i = this.uris.length; this.uris.push(u); this.uriIds.set(u, i); }
    return i;
  }
  #substituted(cp) { for (const [a, b] of this.substitute) if (cp >= a && cp <= b) return true; return false; }

  // -> the number of cells, or minus the room it needs when cells or runs are too small
  segment(text, cells, runs, _reordered) {
    text = String(text);
    let count = 0, nruns = 0, run = -1, styles = [], sgr = 0, uri = 0, runSgr = -1, runUri = -1;
    const capCells = cells.length >> 1, capRuns = runs.length >> 1;
    const emit = (g, info) => {
      if (sgr !== runSgr || uri !== runUri) {
        run = nruns++; runSgr = sgr; runUri = uri;
        if (run < capRuns) { runs[2 * run] = sgr; runs[2 * run + 1] = uri; }
      }
      if (count < capCells) { cells[2 * count] = g; cells[2 * count + 1] = info | (run << 10); }
      count++;
    };
    const textRun = (t) => {
      if (PRINTABLE.test(t)) {
        for (let i = 0; i < t.length; i++) emit(this.#grapheme(t[i]), 1);
        return;
      }
      for (const { segment } of graphemes(t)) {
        const cp = segment.codePointAt(0);
        if (segment === "\t") { emit(this.#grapheme("\t"), 256); continue; }
        if (this.substitute.length && this.#substituted(cp)) { emit(this.#grapheme("�"), 1); continue; }
        const w = graphemeWidth(segment, this.narrowAmbiguous);
        if (w === 0) continue;
        emit(this.#grapheme(segment), w);
      }
    };
    if (!text.includes("\u001B") && !text.includes("\u009B")) textRun(text);
    else {
      SEG_TOKEN.lastIndex = 0;
      let m;
      while ((m = SEG_TOKEN.exec(text))) {
        const t = m[0];
        if (t[0] !== "\u001B" && t[0] !== "\u009B") { textRun(t); continue; }
        const params = m[1] ?? m[3], final = m[2] ?? m[4];
        if (final === "m" && params !== undefined && !params.includes("?")) {
          styles = applySgr(styles, params); sgr = this.#sgr(styles);
        } else if (m[5] !== undefined && m[5].startsWith("8;")) {
          const rest = m[5].slice(2), semi = rest.indexOf(";");
          uri = this.#uri(semi < 0 ? "" : rest.slice(semi + 1));
        }
      }
    }
    if (count > capCells || nruns > capRuns) return -Math.max(count, nruns);
    return count;
  }

  paint(scr, width, x, y, cells, count, _unused, chars, words) {
    const k = this.k, row = y * width;
    let first = Infinity, last = -1, col = x;
    const put = (c, ch, word) => {
      if (c < 0 || c >= width) return;
      const i = (row + c) << 1;
      if (scr[i] !== ch || scr[i + 1] !== word) {
        scr[i] = ch; scr[i + 1] = word;
        if (c < first) first = c;
        if (c >= last) last = c + 1;
      }
    };
    const kindAt = (c) => (c >= 0 && c < width ? scr[((row + c) << 1) + 1] & k.mask : -1);
    // writing over a wide character's tail leaves its head alone: clear it
    if (count > 0 && kindAt(x) === k.tail) put(x - 1, k.empty, k.emptyWord);
    for (let g = 0; g < count; g++) {
      const info = cells[2 * g + 1], word = words[info >>> 10] & ~k.mask;
      if (info & 256) { for (let n = k.tab - (((col % k.tab) + k.tab) % k.tab); n > 0; n--) put(col++, k.empty, word | k.narrow); continue; }
      const w = info & 255, ch = chars[cells[2 * g]];
      if (w >= 2) {
        if (col + 1 === width) put(col, k.spacer, word | k.head); // no room for both halves
        else { put(col, ch, word | k.wide); put(col + 1, k.spacer, word | k.tail); }
        col += 2;
      } else if (w === 1) put(col++, ch, word | k.narrow);
    }
    // and writing over its head leaves its tail
    if (col > x && kindAt(col) === k.tail) put(col, k.empty, k.emptyWord);
    if (last < 0) first = last = 0;
    return Math.max(0, Math.min(col, width)) + first * 1048576 + last * 68719476736;
  }

  setCell(scr, width, x, y, ch, word) {
    const k = this.k, row = y * width;
    if (x < 0 || x >= width) return 0;
    let first = Infinity, last = -1;
    const put = (c, chr, wd) => {
      if (c < 0 || c >= width) return;
      const i = (row + c) << 1;
      if (scr[i] !== chr || scr[i + 1] !== wd) { scr[i] = chr; scr[i + 1] = wd; if (c < first) first = c; if (c >= last) last = c + 1; }
    };
    const kindAt = (c) => (c >= 0 && c < width ? scr[((row + c) << 1) + 1] & k.mask : -1);
    const wide = (word & k.mask) === k.wide, end = x + (wide && x + 1 < width ? 2 : 1);
    if (kindAt(x) === k.tail) put(x - 1, k.empty, k.emptyWord);
    const after = kindAt(end);
    put(x, ch, word);
    if (wide && x + 1 < width) put(x + 1, k.spacer, (word & ~k.mask) | k.tail);
    if (after === k.tail) put(end, k.empty, k.emptyWord);
    if (last < 0) first = last = 0;
    return end + first * 1048576 + last * 68719476736;
  }
}

// ansi-tokenize's reduction: a reset clears, an end code ends the styles it ends, any other code
// replaces the style with its end code.
function applySgr(styles, params) {
  const p = params === "" ? ["0"] : params.split(";");
  let out = styles;
  for (let i = 0; i < p.length; i++) {
    let code = p[i];
    const n = Number(code.split(":")[0]);
    if ((n === 38 || n === 48 || n === 58) && !code.includes(":")) {
      const take = p[i + 1] === "5" ? 2 : p[i + 1] === "2" ? 4 : 0;
      code = p.slice(i, i + 1 + take).join(";"); i += take;
    }
    if (code === "" || n === 0) { out = []; continue; }
    if (SGR_ENDS.has(code)) { out = out.filter((s) => s.endNum !== code); continue; }
    const end = SGR_END_OF(code);
    if (end === null) continue;
    out = out.filter((s) => s.endNum !== end);
    out.push({ code: `\u001B[${code}m`, end: `\u001B[${end}m`, endNum: end });
  }
  return out;
}

// ── Bun ──────────────────────────────────────────────────────────────────────────────────────────
// `version` and `revision` are left out on purpose: libraries take them to mean a Bun runtime.
const Bun = {
  isStandaloneExecutable: false,
  env: process.env,
  get argv() { return process.argv; },
  get main() { return process.argv[1]; },
  stringWidth, stripANSI, wrapAnsi, sliceAnsi,
  hash, CryptoHasher, SHA1: hasher("sha1"), MD5: hasher("md5"), SHA224: hasher("sha224"), SHA256: hasher("sha256"),
  SHA384: hasher("sha384"), SHA512: hasher("sha512"), SHA512_256: hasher("sha512-256"),
  semver: { order, satisfies },
  YAML, TOML,
  deepEquals: (a, b, strict) => (strict ? util.isDeepStrictEqual(a, b) : util.isDeepStrictEqual(JSON.parse(JSON.stringify(a ?? null)), JSON.parse(JSON.stringify(b ?? null)))),
  inspect: Object.assign((v, o) => util.inspect(v, o), { custom: util.inspect.custom }),
  file, write, which, spawn, spawnSync,
  stdin, stdout: fdFile(1), stderr: fdFile(2),
  zstdDecompressSync: (d) => zlib.zstdDecompressSync(bytes(d)),
  zstdDecompress: async (d) => zlib.zstdDecompressSync(bytes(d)),
  zstdCompressSync: (d, o) => zlib.zstdCompressSync(bytes(d), o?.level ? { params: { [zlib.constants.ZSTD_c_compressionLevel]: o.level } } : undefined),
  zstdCompress: async (d, o) => Bun.zstdCompressSync(d, o),
  gzipSync: (d, o) => zlib.gzipSync(bytes(d), o), gunzipSync: (d) => zlib.gunzipSync(bytes(d)),
  deflateSync: (d, o) => zlib.deflateRawSync(bytes(d), o), inflateSync: (d) => zlib.inflateRawSync(bytes(d)),
  sleep: (ms) => new Promise((r) => setTimeout(r, ms instanceof Date ? ms - Date.now() : ms)),
  sleepSync,
  nanoseconds: () => Number(process.hrtime.bigint()),
  gc() { globalThis.gc?.(); },
  generateHeapSnapshot() { throw new Error("heap snapshots are not available on this runtime"); },
  unsafe: {},
  // Anthropic's own additions to Bun; the build checks for each one but this
  ant: { CellSegmenter },
  escapeHTML: (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#x27;" })[c]),
  fileURLToPath, pathToFileURL,
  randomUUIDv7: () => crypto.randomUUID(),
  peek: Object.assign((p) => p, { status: () => "pending" }),
  openInEditor() {},
  resolveSync: (id, from) => createRequire(path.join(from ?? process.cwd(), "x.js")).resolve(id),
};

if (!globalThis.Bun) {
  Object.defineProperty(globalThis, "Bun", { value: Bun, writable: true, configurable: true });
  globalThis.__bunRequire = bunRequire;
  globalThis.__bunRegister = (id, ns) => modules.set(id, ns);
}
// Node resolves each import afresh, with a stat of the file, and the build's modules import each
// other some 14,000 times by absolute paths of files that are there: resolved here, it starts in
// half the time.
if (typeof module.registerHooks === "function" && !globalThis.__bunHooks) {
  globalThis.__bunHooks = true;
  const root = path.dirname(fileURLToPath(import.meta.url)) + "/", urls = new Map();
  module.registerHooks({
    resolve(specifier, context, next) {
      if (specifier.startsWith(root) && /\.m?js$/.test(specifier) && !specifier.includes("/node_modules/")) {
        let url = urls.get(specifier);
        if (!url) urls.set(specifier, (url = pathToFileURL(specifier).href));
        return { url, format: "module", shortCircuit: true };
      }
      return next(specifier, context);
    },
  });
}
export default Bun;
CLAUDE_NODE_SHIM
    touch "$dir/.complete"
    node "$helper" rm "$NODE_HOME/compile-cache" || true   # the code of the versions before
fi

# ── `claude` ─────────────────────────────────────────────────────────────────────────────────────
# DISABLE_AUTOUPDATER: the updater installs native executables. SHELL: the Bash tool's shell.
# NODE_COMPILE_CACHE: node keeps the build's compiled code, beside it.
cat > "$BIN_DIR/claude" <<LAUNCHER
#!/bin/sh
# Claude Code $version on node (claude-code-node.sh)
export DISABLE_AUTOUPDATER="\${DISABLE_AUTOUPDATER:-1}"
[ -n "\${SHELL:-}" ] || export SHELL="\$(command -v bash || echo /bin/sh)"
export NODE_COMPILE_CACHE="\${NODE_COMPILE_CACHE:-$NODE_HOME/compile-cache}"
exec node "$dir/cli.js" "\$@"
LAUNCHER
chmod +x "$BIN_DIR/claude"

# the versions this one replaces
for old in "$NODE_HOME"/versions/*; do
    [ "$old" = "$dir" ] || [ ! -d "$old" ] || node "$helper" rm "$old" || true
done

echo ""
echo "✅ Installation complete!"
echo ""
echo "  $("$BIN_DIR/claude" --version 2>/dev/null || echo "Claude Code $version") -> $BIN_DIR/claude"
case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *) echo "  $BIN_DIR is not on PATH: export PATH=\"$BIN_DIR:\$PATH\"" ;;
esac
echo ""
