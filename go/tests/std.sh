#!/usr/bin/env bash
# Go's own tests of the packages the port changes or rests on (PKGS), in the guest: each test binary
# built here for wasip1/wasm by build/goroot's go (the same source as the add-on's), and run in the
# guest in its package's directory of the add-on's GOROOT (/usr/lib/go/src/PKG: its testdata, and
# bin/go and gofmt for the tests that run them), -test.short -test.v. Prints each package's result,
# the top-level tests passed, skipped (by the tests themselves: -short, wasm, ...) and failed, and its
# failed tests; the whole outputs stay in build/std/PKG.out. Offline but for loopback.
#
# Skipped on purpose (-test.skip), for what is not the port's: net/http TestCmdGoNoHTTPServer runs
# `go tool nm` on the go command, and Go's nm reads no WebAssembly (any GOARCH=wasm binary, as on
# js/wasm, where the test does not run either). The image's files all have the mtime 0 (the cpio is
# made reproducible), which ServeContent and others take for "no time": the package's testdata is
# touched first, as a checkout's would be.
#
#   PKGS="os net"   other packages        TARGS="-test.run TestX -test.v"   more flags for each binary
set -euo pipefail
T="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
A="$(dirname "$T")"
ROOT="$(cd "$A/../.." && pwd)"
case "$(uname -s)-$(uname -m)" in
  Linux-aarch64) PLATFORM=linux-arm64 ;; Linux-x86_64) PLATFORM=linux-x64 ;;
  Darwin-arm64) PLATFORM=darwin-arm64 ;; *) PLATFORM=linux-x64 ;;
esac
RT="${COLLABO_RUNTIME:-$ROOT/dist/runtime/collabo-core-$PLATFORM}"
ENGINE="${GO_ENGINE:-$RT/bin/collabo-core-engine}"
CPIO="${GO_CPIO:-$A/out/go.cpio}"
HOSTGO="$A/build/goroot/bin/go"
PKGS="${PKGS:-syscall os os/exec os/signal os/user io io/fs path/filepath internal/poll internal/syscall/unix
  net net/http net/netip crypto/x509 crypto/tls time context sync runtime/debug bufio flag testing}"
for f in "$ENGINE" "$CPIO" "$HOSTGO"; do [[ -e "$f" ]] || { echo "missing $f (./build.sh)" >&2; exit 2; }; done

W="$A/build/std"
rm -rf "$W"; mkdir -p "$W/tests"
ADDONS="$(mktemp -d)"; trap 'rm -rf "$ADDONS"' EXIT
ln -s "$CPIO" "$ADDONS/go.cpio"; cp "$A/addon.json" "$ADDONS/go.json"

echo "== building the tests"
for p in $PKGS; do
  GOENV=off GOFLAGS= GOCACHE="$W/cache" GOOS=wasip1 GOARCH=wasm \
    "$HOSTGO" test -c -o "$W/tests/$(echo "$p" | tr / _).test" "$p"
done

cat > "$W/run.sh" <<'EOF'
#!/bin/sh
# GOROOT: the binaries were built here, and runtime.GOROOT() would be this machine's
export HOME=/tmp/stdhome GOCACHE=/tmp/stdhome/cache PATH=/usr/lib/go/bin:$PATH GOROOT=/usr/lib/go
mkdir -p $HOME
for p in $PKGS; do
  n=$(echo $p | tr / _)
  cd /usr/lib/go/src/$p || { echo "== $p: no directory"; continue; }
  [ -d testdata ] && find testdata -type f -exec touch {} +
  case $p in
    net/http) skip='^TestCmdGoNoHTTPServer$' ;;
    *) skip= ;;
  esac
  start=$(date +%s)
  /work/tests/$n.test -test.short -test.v -test.timeout=20m ${skip:+-test.skip "$skip"} $TARGS > /work/$n.out 2>&1
  rc=$?
  echo "== $p: exit $rc, $(( $(date +%s) - start )) s, tests: $(grep -c -- '^--- PASS' /work/$n.out) passed, $(grep -c -- '^--- SKIP' /work/$n.out) skipped, $(grep -c -- '^--- FAIL' /work/$n.out) failed"
  grep -- '^--- FAIL\|^panic:\|^fatal error' /work/$n.out | head -20
done
EOF
chmod +x "$W/run.sh"

echo "== running them in the guest"
"$ENGINE" exec --kernel "$RT/app/images/vmlinux.wasm" --initramfs "$RT/app/images/initramfs.cpio" \
  --python-image "$RT/app/images/python.cpio" --addon-dir "$ADDONS" --addon go --no-network \
  --mount "$W:/work" --cwd /work -- /bin/sh -c "PKGS='$(echo $PKGS)' TARGS='${TARGS:-}' /work/run.sh" 2>/dev/null \
  | tee "$W/summary.txt"
rm -rf "$W/cache"
failed=$(grep -c '^== .*: exit [^0]' "$W/summary.txt" || true)
ran=$(grep -c '^== .*: exit' "$W/summary.txt" || true)
echo "$ran packages, $failed failed"
[[ "$ran" -gt 0 && "$failed" -eq 0 ]]
