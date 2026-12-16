# node add-on

`node` in the sandbox: **Node.js v24.21.0** for the guest's WebAssembly Linux, with `npm` and `npx`
(Node's bundled npm), GNU **bash** 5.3 and **ripgrep** 15.2.0 (`rg`). Its purpose is to run
JavaScript programs and npm packages as they are, the **official Claude Code** among them:

```sh
claude-code-node                                   # the current release (claude-code-node.sh, below)
claude

npm install -g @anthropic-ai/claude-code@2.1.112   # or the last release that is JavaScript (cli.js)
```

V8 cannot run on the guest (it generates machine code), so this is Node's own JavaScript library
(`lib/`, unmodified, from the v24.21.0 tag) on the **QuickJS-ng** engine, with libuv and C
implementations of Node's internal bindings (`src/`). Programs see Node 24: `process.version`,
the same modules, errors, events and timing semantics, and `process.arch` is `x64` (programs check
it to pick a code path; nothing native is loaded).

## What works

| Area | |
|---|---|
| Modules | CommonJS, ES modules (static/dynamic `import`, `import.meta`, JSON modules, `require()` of ESM), `node:` builtins, `vm` |
| Files | `fs` (sync, callbacks, promises, streams, `fs.watch`: stat polling in the guest, which has no inotify), `path`, `os` |
| Processes | `child_process` (`spawn`, `exec`, `fork`, sync variants; the guest has no fork(), children start with posix_spawn), signals |
| Network | `net`, `http`, `https`, `http2` (nghttp2: clients, servers, push, the compat API; gRPC works), `tls` (OpenSSL 3.5, Mozilla's roots plus the guest's `/etc/ssl/cert.pem`), `dgram`, `dns` (`lookup`), `fetch`, `WebSocket` (undici) |
| Data | `zlib` (gzip, deflate, brotli, zstd), `crypto` (hashes, HMAC, ciphers, keys, sign/verify, KDFs, ECDH, X.509, `webcrypto`), `Buffer`, streams, `string_decoder`, `structuredClone` |
| Concurrency | `worker_threads` (a QuickJS runtime and event loop per thread; `MessagePort` transfer, `SharedArrayBuffer`, `Atomics.wait`), timers, `AsyncLocalStorage`, `async_hooks` |
| Other | `WebAssembly` (interpreted, wasm3), `readline`, `repl`, `util`, `events`, `assert`, `test` |
| Tools | `npm` and `npx` (install, pack, run scripts; global installs go to `/usr/lib/node_modules`, their commands to `/usr/bin`), `bash`, `rg` |

`Intl` is this add-on's own (`src/intl.c`, `src/intl.js`, data from Unicode 17 and CLDR 48):
`Segmenter` (grapheme, word, sentence: Unicode's rules, as V8 has them), `NumberFormat` (every
locale), `DateTimeFormat` with the IANA time zones, `Collator`, `PluralRules`,
`RelativeTimeFormat`, `ListFormat`, `DisplayNames`, `Locale`. English output matches V8; other
locales get their own numbers, but dates and other texts in en-US form, word segmentation has no
dictionaries (Chinese, Japanese, Thai), collation has no locale tailorings, and only Latin digits
and the Gregorian calendar are supported.

Not available: the inspector and debugger protocol, heap snapshots and V8 flags (accepted and
ignored), native addons (`.node` files).

Claude Code finds bash for its Bash tool and, in the guest, uses `rg` from `PATH` for Grep and Glob
(node sets `USE_BUILTIN_RIPGREP=0` there: the ripgrep it bundles is a native binary).

## The current Claude Code: `claude-code-node.sh`

Since 2.1.113 a Claude Code release is a native executable (Bun's `--compile`, x64/arm64), and the
npm package only installs it; https://claude.ai/install.sh downloads it. `claude-code-node.sh` is
that installer for the guest (in the add-on as `/usr/bin/claude-code-node`):

```sh
claude-code-node [stable|latest|VERSION]           # default: latest
CLAUDE_NODE_HOME=/work/.claude-node claude-code-node   # kept between boots (the guest's HOME is in memory)
```

It takes the same file as install.sh (`linux-x64-musl`, checked against the release's
`manifest.json`; zstd and sha256 through node), and unpacks the JavaScript Bun compiled into it
(the ELF section `.bun`: 2,172 ES modules, 40 MB, with their text and file assets) into
`$CLAUDE_NODE_HOME/versions/VERSION`, made to run on node:

- `bun-shim.mjs`, which every module imports first, is the part of Bun's API the build uses, on
  Node's: `Bun.stringWidth`, `wrapAnsi`, `sliceAnsi`, `stripANSI`, `hash`, `CryptoHasher`, `semver`,
  `YAML` and `TOML` (the `yaml` and `smol-toml` packages), `which`, `spawn`/`spawnSync`, `file`,
  `write`, `stdin`, zstd, `sleepSync`, `deepEquals`, ..., and `Bun.ant.CellSegmenter`, the native
  class of Anthropic's Bun that the terminal UI writes its screen with. What is left out
  (`Bun.serve`, `listen`, `connect`, `Terminal`, `Transpiler`, `SQL`, `WebView`) belongs to features
  that check for it.
- `import.meta.require` (Bun's `require` in an ES module) is the shim's: text assets give their
  text, and a module that has started gives its namespace, as Bun does. A `require()` of a chunk
  that runs while its module is evaluated (outside every function, or in a function called there)
  becomes `import * as` (a small tokenizer finds them), so that a cycle between chunks is evaluated
  as Bun evaluates it; Node's `require()` of an ES module refuses cycles.
- The paths Bun gave the modules (`/$bunfs/root/...`) become the version folder's, so a version is
  unpacked where it stays. `ws` (built into Bun) comes from the npm registry, checked against the
  sha512 the script pins, and `node-fetch` is node's `fetch`.
- One change to the build's code: its "embedded search tools" (the native executable is also
  `bfs` and `ugrep`, run by the Bash tool's shell as `find` and `grep`) are off, so the Glob and
  Grep tools work, on `rg`.

`~/.local/bin/claude` (`CLAUDE_NODE_BIN`) runs it with node, with `DISABLE_AUTOUPDATER=1` (the
updater installs native executables) and its compile cache in `$CLAUDE_NODE_HOME/compile-cache`.
The terminal UI, `-p` with each output format, the tools, sessions and settings work; its screens
are those of the native executable (compared cell by cell, with colors, in a pseudo-terminal on
the host). Installing takes about 50 s; Claude Code starts in about 6 s with its compile cache
(20 s the first time, and the first node of a boot takes 4 s more).

The network policy must allow `downloads.claude.ai` and `registry.npmjs.org` to install, and
`api.anthropic.com` (with the add-on's `apiKey`) to use it.

It needs a node whose `require()` of an ES module walks the module graph once
(`patches/quickjs`, `JS_ModuleIsGraphAsync`): the build's modules import each other in cycles, and
a walk of every path through them does not end.

## Start-up: the compile cache

QuickJS has no JIT and parses each program's source when it starts: Claude Code's `cli.js` (13 MB)
takes about 3.5 s to parse in the guest. node keeps the compiled bytecode on disk, keyed by the
source (Node's compile cache, `src/compile_cache.c`): `NODE_COMPILE_CACHE=dir` or
`module.enableCompileCache()` turn it on as in Node, and in the guest it is on by itself for files
of 32 KB and more, in `/tmp/node-compile-cache`; Claude Code then starts in about 0.4 s, from its
second start after each boot (`NODE_COMPILE_CACHE=/work/.node-cache`, a folder of the host's, keeps
it between boots; `NODE_DISABLE_COMPILE_CACHE=1` turns it off). `NODE_DEBUG_NATIVE=COMPILE_CACHE`
reports hits and misses.

## The engine

Node's code recurses deeper than the default WebAssembly stack of the engine (512 KiB per guest
thread) allows: npm, for one, fails with "Maximum call stack size exceeded". With
`addons/mod/0006-engine-room-for-deep-recursion-in-guest-programs.patch` the engine gives guest
threads 32 MiB and tells the guest so (`collabo.wasmstack=` on the kernel command line); node
then allows 12 MiB of JavaScript stack, about 13,000 calls. Without it node stays within half of
the default stack (so a deep recursion is a `RangeError`, never a trap that stops the machine).
`NODE_STACK_SIZE` (KiB) or `--stack-size=` sets the limit.

## Settings from the app

The engine writes the add-on's settings to `/etc/collabo/addons/node.json`; node reads them when it
starts, as defaults for its environment (and that of what it runs):

| Key | Meaning |
|---|---|
| `env` | an object of environment variables (or that object as a JSON string, as `--addon-config` gives it) |
| `provider` | `anthropic` (default) or `openai`: which variables `baseUrl` and `apiKey` set |
| `baseUrl` | `ANTHROPIC_BASE_URL` (or `OPENAI_BASE_URL`) |
| `apiKey` | becomes a host-side secret for `baseUrl`'s host: the host adds it to the guest's HTTPS requests there (`x-api-key`, or `authorization: Bearer` for openai), replacing what the guest sends, and node sets `ANTHROPIC_API_KEY` (`OPENAI_API_KEY`) to a placeholder so that clients send one. A plain-http `baseUrl` (a server on this computer) gets the key itself in the guest. |

So with `"addons": {"node": {"apiKey": "sk-ant-…"}}`, the official Claude Code talks to the
Anthropic API without ever seeing the key. (The first time, its terminal UI asks whether to use
the key from the environment.) The guest needs the network policy to allow `api.anthropic.com`,
and `registry.npmjs.org` to install packages.

## Building

```sh
addons/node/build.sh            # writes out/node.cpio and out/licenses/
TEST=1 addons/node/build.sh     # also build/host/bin/node, a native build for the tests
addons/node/tests/run.sh        # node_cases.js natively, then the guest checks
```

`build.sh` stages (`FORCE=stage,…` redoes them): `src` (Node's `lib/` and C dependencies from
`../org/node` at v24.21.0, QuickJS-ng at 2f0aa72 from `../org/quickjs-ng`, with `patches/`),
`wasm3`, `libcxx` (LLVM 19.1.7's libc++, for ada; from `../org/llvm-project` or the release
archive), `node` (`make TARGET=wasm`), `bash`, `ripgrep`, `host` and `cpio`. It needs the
`userspace` step (musl, compiler-rt) and the `python` step (OpenSSL, zlib for the guest). Node's
own C dependencies come from its tree: libuv, llhttp, nghttp2, ada, brotli, zstd.

The tests use the official Claude Code 2.1.112 from the npm registry (downloaded into
`build/test`, checked against the registry's sha512; it is not part of the add-on) against a
scripted Anthropic API (`tests/mock_anthropic.py`).

## Layout

```
src/                C: the program (main.c), the environment (env.c), Node's internal bindings
                    (b_*.c, crypto*.c, streams.c, worker.c, ...)
patches/quickjs/    QuickJS-ng changes for Node: host hooks (modules, errors, promise hooks,
                    WeakRef jobs), stack checks on wasm, process-wide class ids
patches/node/       libuv: posix_spawn only, no io_uring, a thread entry for wasm
patches/ripgrep/    no mmap, no fork on wasm
build/patchwork/    the scripts the patches were made with
tools/              fetch/build scripts for wasm3, bash, ripgrep; generators for tables
claude-code-node.sh the installer of the current Claude Code (/usr/bin/claude-code-node)
tests/              node_cases.js, the guest tests, the mock API
```
