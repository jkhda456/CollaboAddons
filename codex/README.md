# codex add-on

`codex` in the sandbox: **OpenAI's Codex CLI itself** (`codex-rs`, Rust), cross-compiled for the
guest's WebAssembly Linux and packed as an overlay (`/usr/bin/codex`). Unlike the claude-code
add-on (Claude Code's own program cannot run here, so that add-on is a program of its own), this is
upstream codex at a pinned commit with a small set of patches: its terminal UI, `codex exec`,
tools (shell, `apply_patch`, plans, images), approvals, `AGENTS.md`, skills, sessions and
`codex resume`, MCP servers and `codex mcp`, profiles and `-c` overrides, sub-agents and the rest
behave as codex does, and say so: the header reads *WASM native port for collaboCore*.

It talks to

- **OpenAI with an API key** (the Responses API; codex's default model), or a gateway that
  speaks it: the key stays on the host;
- **OpenAI with a ChatGPT account** (Plus, Pro, Business, Enterprise), signed in from the sandbox
  with a one-time code, as codex does on a machine without a browser; or
- an **OpenAI-compatible server that speaks the Responses API** (`/v1/responses`): a local LLM
  (vLLM, llama.cpp's `llama-server`, Ollama, LM Studio) or a hosted one. Codex no longer speaks
  Chat Completions, so a server that only has `/v1/chat/completions` will not do.

## How it reaches the model

Every HTTP request codex makes through its HTTP client (the model, its model list, MCP servers over
HTTP, the ChatGPT backend) goes through the host's request API (vsock port 1080, the one `hfetch`
uses): the host makes the request under the sandbox's network policy, adds the app's API key and
streams the answer back. So:

- **The key stays on the host.** Give it as the add-on's `apiKey` (or as a network `secret`):
  codex in the guest holds only a placeholder (`collabo-host-key`), which the host replaces on
  the way out. If the host has no key for the API, codex says so and how to give one. (A
  plain-http `baseUrl`, such as a model server on the LAN, gets the key in the guest's settings
  instead: the host adds keys to https requests only.)
- **`localhost` means the host computer**, because the host makes the request. A model server on
  the computer running the app is `http://localhost:8000/v1`, and needs
  `network.allowHostLoopback: true` (`--allow-loopback` on the engine's command line).
- The network policy applies: the model's host must be allowed.
- The host lets the guest set the request headers the add-on's `addon.json` lists
  (`extraAllowedHeaders`: codex's `originator`, `version`, `session_id`, `openai-beta`, …). A
  header the host still refuses is left out and the request sent again.

Answers stream as server-sent events: the request API carries HTTP, so codex's WebSocket transport
for the Responses API is off. `COLLABO_BRIDGE=off` makes codex use its own HTTP client and TLS over
the guest's network instead (the host then adds keys only for hosts it intercepts).

## Signing in with a ChatGPT account

Turn the add-on on with `auth: "chatgpt"` (`CodexSettings.chatgpt()`), and give codex a `home` in
a mounted folder so that the sign-in outlives the sandbox:

```dart
CollaboConfig(
  addons: {'codex': CodexSettings.chatgpt(home: '/work/.codex').toJson()},
  mounts: [Mount(hostPath: projectDir, guestPath: '/work')],
)
```

The first `codex` asks to sign in with a one-time code (`codex login` does the same, also
`--device-auth`): open the link it shows on any device, sign in to ChatGPT, enter the code. The
sandbox has no browser, and the browser sign-in's redirect to `localhost:1455` could not reach it,
so codex offers the code (and an API key) only. The account's tokens are then in
`<home>/auth.json`, in the sandbox, like codex's own on a computer (not on the host, unlike an API
key): mount a folder you keep private. ChatGPT's security settings must allow device code sign-in
for Codex (Settings → Security), and the sandbox must reach `auth.openai.com` and `chatgpt.com`.

`codex login status`, `codex logout` and `/status` work as usual; a `codex login --with-api-key`
or a stored sign-in always takes precedence over the app's API key.

## Settings from the app

The app gives them at start; the engine writes them to `/etc/collabo/addons/codex.json`, and codex
reads them as its lowest configuration layer (under `/etc/codex/config.toml`,
`~/.codex/config.toml`, a project's `.codex/config.toml`, profiles and `-c`):

| Setting | Meaning | Default |
|---|---|---|
| `provider` | `openai`; `compatible` (an OpenAI-compatible Responses API server at `baseUrl`); `ollama`, `lmstudio` (codex's own local providers) | `openai` |
| `baseUrl` | the API's base URL | `https://api.openai.com/v1`; for `compatible` `http://localhost:8000/v1` |
| `model` | the model | codex's default; for `compatible`, give the one the server serves |
| `apiKey` | becomes a host-side secret for `baseUrl`'s host (https); a plain-http `baseUrl` gets it in the guest | none |
| `auth` | `apiKey` (the app's key, or a placeholder the host replaces with it) or `chatgpt` (sign in with a ChatGPT account) | `apiKey` |
| `home` | codex's home (`CODEX_HOME`): its sign-in, sessions, history, `config.toml`; a mounted folder keeps them | `/root/.codex` (goes with the sandbox) |
| `providerName` | the provider's name in codex (`compatible`) | `OpenAI-compatible` |
| `reasoningEffort`, `reasoningSummary`, `verbosity` | `model_reasoning_effort`, `model_reasoning_summary`, `model_verbosity` | |
| `approvalPolicy` | `on-request` (the model asks before what the mode does not allow), `never` | `on-request` |
| `sandboxMode` | codex's own sandbox, see below | `danger-full-access` |
| `contextWindow`, `autoCompactTokenLimit` | `model_context_window`, `model_auto_compact_token_limit` | |
| `webSearch` | `web_search` | |
| `instructions` | `developer_instructions` | |
| `config` | any codex configuration, as JSON (`{"features": {…}, "profiles": {…}}`), merged last | |

Any other key is passed to codex's configuration as it is (`mcp_servers`, `model_providers`,
`shell_environment_policy`, …). `codex -c key=value`, `--model`, `--profile` and the files above
override all of it; `/status` in the TUI shows what is in effect.

```dart
// OpenAI; the key is added by the host.
CollaboConfig(addons: {'codex': CodexSettings.openai(apiKey: key).toJson()})

// A local model on this computer (vLLM, llama-server, … with /v1/responses).
CollaboConfig(
  addons: {'codex': CodexSettings.compatible(baseUrl: 'http://localhost:8000/v1', model: 'qwen3-coder').toJson()},
  network: NetworkPolicy(allowHostLoopback: true),
)
```

The add-on is not bundled in the runtime (113 MB; `addons/README.md`): an app takes
`out/codex.cpio` and `out/codex.json` into its add-on folder, or a runtime is packaged with it
(`ADDONS="claude-code codex" ./build.sh engine runtime`). From the engine's command line, with the
add-on straight from `out/`:

```sh
cd dist/runtime/collabo-core-linux-arm64
bin/collabo-core-engine --kernel app/images/vmlinux.wasm \
  --initramfs app/images/initramfs.cpio --initramfs app/images/python.cpio \
  --addon-dir ../../../addons/codex/out --allow-loopback \
  --addon-config codex:provider=compatible \
  --addon-config codex:baseUrl=http://localhost:8000/v1 \
  --addon-config codex:model=qwen3-coder \
  --mount "$OLDPWD:/work"
# in the guest: cd /work && codex          (Ctrl-] then q leaves the engine)
```

## Using it

```sh
codex                                   # the terminal UI
codex "fix the failing test"            # the UI, starting with that prompt
codex exec "summarize README.md"        # one run, no UI; the answer on stdout
codex exec --json "…"                   # events as JSON lines
codex resume --last                     # continue the last session
codex mcp add docs -- python3 -m my_mcp_server
codex -c model_reasoning_effort=high -m gpt-5.5
```

From the app: `sandbox.run('codex exec "…"', cwd: '/work')`.

## What is different in the guest

- **No codex sandbox; the machine is the sandbox.** Codex confines commands with Landlock, seccomp
  and bubblewrap on Linux; the guest's WebAssembly kernel has none of them, and the guest is
  already the boundary (only the folders the app mounts, only the hosts it allows). So
  `sandbox_mode` defaults to `danger-full-access`, and codex runs commands without a sandbox of
  its own whatever the mode says (as on a platform it has no sandbox for). Approvals still work.
- **Commands start with `posix_spawn`.** WebAssembly Linux has no `fork()`: a command gets a
  process group of its own rather than a session (a terminal command still gets a session and
  its terminal), and no parent-death signal.
- **No `mmap()`**: reads of git's pack files and the like read the file instead.
- Not here, because the sandbox has no use for them or no way to: the clipboard (no display: copy
  from the terminal), the desktop keyring (credentials go to `~/.codex/auth.json`), browser sign-in
  (the one-time code works), opening files in an editor, update
  checks, and voice.
- The shell is busybox's (hush), whose `HUSH_VERSION` codex's shell snapshot leaves alone.

## Building

```sh
./build.sh userspace                  # musl sysroot, compiler-rt (once)
addons/codex/build.sh                 # or python3 addons/build.py build codex
```

Needs the codex clone at `../org/codex` (beside `CollaboCore`), at `CODEX_REV` in `build.sh` (the
clone itself is never modified). Stages, each skipped when up to date (`FORCE=stage,…` redoes
one); logs are `build/*.log`:

| Stage | |
|---|---|
| `src` | `codex-rs` exported at `CODEX_REV` with `patches/codex/*.patch`, this add-on's own crate (`collabo/`) added; its crates vendored (`cargo vendor`) with `patches/crates/*.patch` |
| `std` | the guest's Rust standard library (as `python/build-rust-toolchain.sh` builds it) with `patches/std/*.patch`, in `build/rust`; the shared toolchain is left alone |
| `cross` | `codex` for `wasm32-unknown-linux-musl`, about 1,000 crates (`KEEP_GOING=1` shows every failure at once) |
| `cpio` | `out/codex.cpio` (`/usr/bin/codex`), `out/codex.json`, `out/licenses/` |

`TEST=1` also runs the add-on crate's unit tests natively. From scratch the build takes about 45
minutes and 6 GB of memory (a change to codex itself, 10–25); the program is 112 MB. The first
`codex` in a sandbox takes about 10 seconds while the engine compiles it, later ones start at once.

### The add-on's crate

`collabo/` (`codex-collabo`, a workspace member) holds what codex needs here: `bridge.rs` (HTTP
through the host), `settings.rs` (the app's settings as configuration, the placeholder key),
`spawn.rs` (programs started without `fork`), `guest_libc.rs` (`mmap`, `munmap`, `mlock`,
`fork` for a libc without them).

### Patches

| | |
|---|---|
| `patches/codex/0001-build-for-the-guest` | reqwest without native-tls (OpenSSL); the add-on's crate as a dependency; the version (`0.161.0-dev+<commit>`) |
| `0002-no-codex-sandbox-in-the-guest` | no Linux sandbox helper and no platform sandbox on wasm32 |
| `0003-http-through-the-host` | codex-http-client hands every request to the bridge (keeping ChatGPT's infrastructure cookies); no Responses WebSocket then |
| `0004-the-apps-settings` | the settings in the packaged defaults; the placeholder API key when nothing is stored; `home` as codex's home |
| `0005-port-notice` | *WASM native port for collaboCore* in the header and in `codex exec` |
| `0006-spawn-without-fork` | children (pipes and terminals) start with `posix_spawn` only |
| `0007-sign-in-and-sessions-in-the-guest` | `codex login` and the first-run sign-in use the one-time code; the terminal UI runs its server in its own process (no background server) |
| `0008-busybox-sh-snapshots` | the shell snapshot skips hush's read-only `HUSH_VERSION` |
| `patches/crates/<crate>.patch` | made by `patches/narrow-wasm-cfg.py`: the crate's `wasm32` cfgs (which mean "a browser") narrowed to non-Linux wasm, so tokio, mio, reqwest, chrono, dirs, parking_lot, … take their Linux paths |
| `patches/crates/<crate>@<what>.patch` | by hand: `linux-raw-sys` and `rustix` (wasm32 is an asm-generic 32-bit Linux), `aws-lc-sys` (no fork or VM detection through `mmap`) |
| `patches/std/0001-std-dup-fds-on-wasm32-linux` | std refuses to duplicate a descriptor on any wasm32; this Linux can |

To change one: edit `build/src/codex-rs/…` (or `build/vendor/<crate>/…`), rebuild (incremental),
then write the patch again with `patches/mkpatch-codex.sh NNNN-what FILE…` (or
`patches/mkpatch.sh CRATE-VERSION what`). After moving `CODEX_REV`, `patches/narrow-wasm-cfg.py`
remakes the cfg patches for the new crate versions.

## Testing

`tests/run.sh` runs the add-on crate's unit tests, then codex in the guest (the packaged runtime,
or `out/` as the add-on folder) against a scripted model (`tests/mock_responses.py`: the Responses
API, and a ChatGPT sign-in issuer): `codex exec` with commands through pipes and in a terminal and
`apply_patch` on a mounted folder, the app's settings, the placeholder key and its message, the
ChatGPT sign-in by one-time code kept in a mounted home and the ChatGPT backend with it, and the
terminal UI in a pseudo-terminal.

## Licenses

codex: Apache-2.0 (`out/licenses/codex-LICENSE.txt`, `codex-NOTICE.txt`); the crates linked in are
listed with theirs in `out/licenses/crates.txt`.
