// Command app is the checks' program: flags, an embedded file, a generated constant, a library.
package main

import (
	_ "embed"
	"flag"
	"fmt"
	"strings"

	"example.com/proj/calc"
)

//go:generate sh -c "printf 'package main\\n\\nconst Generated = 42\\n' > generated.go"

//go:embed data.txt
var data string

func main() {
	n := flag.Int("n", 10, "Fibonacci of")
	flag.Parse()
	fmt.Println("fib:", calc.Fib(*n))
	fmt.Println("embedded:", strings.TrimSpace(data))
	fmt.Println("generated:", Generated)
}
