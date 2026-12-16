//go:build ignore

package main

import (
	"fmt"
	"io"
	"net/http"
)

func main() {
	resp, err := http.Get("https://proxy.golang.org/golang.org/x/text/@v/v0.20.0.info")
	if err != nil {
		fmt.Println("https:", err)
		return
	}
	b, _ := io.ReadAll(resp.Body)
	fmt.Printf("https: %d %s\n", resp.StatusCode, b)
}
