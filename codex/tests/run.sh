#!/usr/bin/env bash
# Checks for the codex add-on, against a scripted model (mock_responses.py, the Responses API and
# a ChatGPT sign-in issuer) on 127.0.0.1:18093, which the guest reaches as localhost through the
# host's request API:
#
#   tests/run.sh          the add-on crate's unit tests (native), then codex in the guest:
#                         `codex exec` (test_guest.py) and the terminal UI (test_guest_tty.py)
#   tests/run.sh unit     the unit tests only
#
# The guest is the packaged runtime (dist/runtime/collabo-core-<platform>, COLLABO_RUNTIME), with
# the add-on from it or, when it has none, from out/ (CODEX_ADDON_DIR).
set -euo pipefail
T="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
A="$(dirname "$T")"
ROOT="$(cd "$A/../.." && pwd)"
export RUSTUP_HOME="$ROOT/.tools/rustup" CARGO_HOME="$ROOT/.tools/cargo"
export PATH="$CARGO_HOME/bin:$PATH"
NIGHTLY=nightly-2026-07-22
HOST_TRIPLE="$(rustc +"$NIGHTLY" -vV | sed -n 's/^host: //p')"
export "CARGO_TARGET_$(echo "$HOST_TRIPLE" | tr a-z- A-Z_)_LINKER=clang-19" "CC_${HOST_TRIPLE//-/_}=clang-19"

[[ -d "$A/build/src/codex-rs/collabo" ]] || { echo "no build tree; run: addons/codex/build.sh" >&2; exit 1; }
echo "== unit tests (codex-collabo)"
(cd "$A/build/src/codex-rs" && cargo +"$NIGHTLY" test --quiet --frozen -p codex-collabo --target-dir "$A/build/host" 2>&1) \
  | grep -E "^test result|FAILED|panicked"
[[ "${1:-}" == unit ]] && exit 0

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) platform=linux-x64 ;; Linux-aarch64) platform=linux-arm64 ;;
  Darwin-arm64) platform=darwin-arm64 ;; Darwin-x86_64) platform=darwin-x64 ;;
esac
export COLLABO_RUNTIME="${COLLABO_RUNTIME:-$ROOT/dist/runtime/collabo-core-$platform}"
[[ -x "$COLLABO_RUNTIME/bin/collabo-core-engine" ]] || { echo "no runtime at $COLLABO_RUNTIME; run: ./build.sh engine runtime" >&2; exit 1; }
if [[ ! -f "$COLLABO_RUNTIME/app/images/addons/codex.cpio" && -z "${CODEX_ADDON_DIR:-}" ]]; then
  [[ -f "$A/out/codex.cpio" ]] || { echo "no codex add-on; run: addons/codex/build.sh" >&2; exit 1; }
  export CODEX_ADDON_DIR="$A/out"
fi

work="$(mktemp -d)"
python3 "$T/mock_responses.py" 18093 >"$work/mock.log" 2>&1 &
mock=$!
trap 'kill $mock 2>/dev/null; rm -rf "$work"' EXIT
sleep 0.5

status=0
echo "== in the guest: codex exec, settings, sign-in"
python3 "$T/test_guest.py" || status=1
echo "== in the guest: the terminal UI"
python3 "$T/test_guest_tty.py" || status=1
exit $status
