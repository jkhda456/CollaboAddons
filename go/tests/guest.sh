#!/bin/sh
# The checks' guest half (test_guest.py runs it, with tests/ at /work): each step's output after
# "### NAME", then "### status N". Works in a copy of src/ in /tmp, with a new home (an empty build
# cache, as a session starts with) and no network unless NET=1.
rm -rf /tmp/gotest && mkdir -p /tmp/gotest/home && cd /tmp/gotest && cp -r /work/src/* . || exit 1
export HOME=/tmp/gotest/home
unset GOCACHE GOPATH GOFLAGS GOROOT
W=/tmp/gotest

tools() {
  go version
  go env GOROOT GOOS GOARCH GOHOSTOS GOHOSTARCH CGO_ENABLED GOTOOLCHAIN GOCACHE
  for t in compile link asm cgo cover vet fix preprofile; do
    test -x "$(go env GOTOOLDIR)/$t" || echo "missing $t"
  done
  command -v gofmt
  test -d /usr/lib/go/pkg/cache && echo "seed: yes"
}
# the first build of a session: the standard library comes from the seed, only main compiles
first_build() {
  go build -x -o hello hello.go 2>build.log || { cat build.log; return 1; }
  ./hello
  echo "compiled: $(grep -c 'wasip1_wasm/compile ' build.log)"
  test -f "$HOME/.cache/go-build/trim.txt" && echo "cache trimmed: now"
}
hello_run() { go run hello.go; }
smoke() { go build -o smokeprog smoke/main.go && ./smokeprog; }
generate() { cd proj && go generate ./... && cat cmd/app/generated.go; }
build_run() { cd proj && go build ./... && go run ./cmd/app -n 20; }
test_pkgs() { cd proj && go test ./... 2>&1 | LC_ALL=C sort; }
test_verbose() { cd proj && go test -v -run 'TestDiv|ExampleAdd|FuzzAdd' ./calc 2>&1 | sed 's/ ([0-9.]*s)$//; s/\t[0-9.]*s$//'; }
test_bench() { cd proj && go test -run '^$' -bench Fib -benchtime 200x ./calc 2>&1 | grep -E '^(goos|goarch|Benchmark|PASS|ok)' | sed 's/[0-9.]* ns\/op/N ns\/op/; s/\t[0-9.]*s$//'; }
test_cover() { cd proj && go test -cover ./calc 2>&1 | sed 's/\t[0-9.]*s\t/\t/'; }
test_cached() { cd proj && go test ./calc 2>&1; }
install() { cd proj && GOBIN=$W/gobin go install ./cmd/app && $W/gobin/app -n 5; }
vet() {
  cd proj && go vet ./... && echo "vet proj: clean"
  cd ../vetbad && go vet ./... 2>&1; echo "vet exit $?"
}
fmt() {
  cp unformatted.go.txt u.go
  gofmt -l u.go
  gofmt -w u.go && cat u.go
  go fmt smoke/main.go && echo "go fmt: ok"
}
doc() { go doc fmt.Println | head -3; }
list() { cd proj && go list ./... && go list -f '{{.Name}} {{.Doc}}' ./calc; }
errors() {
  cp errs/compile.go.txt c.go
  go build -o c c.go 2>&1; echo "compile exit $?"
  go run errs/panic.go 2>&1 | head -1; go run errs/panic.go >/dev/null 2>&1; echo "panic exit $?"
  go run errs/deadlock.go 2>&1 | head -1
  go run errs/exit.go 2>&1; echo "exit exit $?"
}
stdin() { printf 'one\ntwo\n' | go run errs/stdin.go; }
# for another platform: the standard library compiled for it in the guest (not in the seed)
cross() {
  cd proj
  GOOS=linux GOARCH=amd64 go build -o $W/app-linux ./cmd/app && od -An -c -N4 $W/app-linux | tr -s ' '
  GOOS=windows GOARCH=arm64 go build -o $W/app.exe ./cmd/app && od -An -c -N2 $W/app.exe | tr -s ' '
  GOOS=js GOARCH=wasm go build -o $W/app.wasm ./cmd/app && od -An -c -N4 $W/app.wasm | tr -s ' '
}
# a tool that is not in the distribution: go tool builds it (nm reads ELF, Mach-O, PE, ...: not wasm)
tool_ondemand() { go tool nm $W/app-linux | grep -E ' T main\.main$'; }
# NET=1: modules from proxy.golang.org (and sum.golang.org), TLS
modules() {
  mkdir -p m && cd m && cat > main.go <<'EOF'
package main

import (
	"fmt"

	"golang.org/x/text/cases"
	"golang.org/x/text/language"
)

func main() { fmt.Println(cases.Title(language.English).String("hello modules")) }
EOF
  go mod init example.com/m 2>&1 && go get golang.org/x/text@v0.20.0 2>&1 && go run . && grep -c golang.org/x/text go.sum
}
https() { go run errs/https.go; }

run() {
  echo "### $1"
  start=$(date +%s)
  ( "$1" ) 2>&1
  echo "### status $? $(( $(date +%s) - start ))s"
}
for s in tools first_build hello_run smoke generate build_run test_pkgs test_verbose test_bench test_cover \
         test_cached install vet fmt doc list errors stdin cross tool_ondemand; do
  run $s
done
if [ -n "$NET" ]; then
  run modules
  run https
fi
