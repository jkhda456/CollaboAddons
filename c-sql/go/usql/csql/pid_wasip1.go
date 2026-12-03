// Copyright 2026 The collaboCore authors. Licensed under the MIT license, as usql.

//go:build wasip1

package csql

// The process ID, which the c-sql add-on's runtime knows (WASI has none).
//
//go:wasmimport collabo getpid
func c_getpid() int32

func pid() int { return int(c_getpid()) }
