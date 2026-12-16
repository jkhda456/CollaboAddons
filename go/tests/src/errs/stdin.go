//go:build ignore

package main

import (
	"bufio"
	"fmt"
	"os"
)

func main() {
	sc := bufio.NewScanner(os.Stdin)
	n := 0
	for sc.Scan() {
		n++
		fmt.Println("read:", sc.Text())
	}
	fmt.Println("lines:", n)
}
