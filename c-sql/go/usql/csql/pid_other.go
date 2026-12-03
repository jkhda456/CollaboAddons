// Copyright 2026 The collaboCore authors. Licensed under the MIT license, as usql.

//go:build !wasip1

package csql

import "os"

func pid() int { return os.Getpid() }
