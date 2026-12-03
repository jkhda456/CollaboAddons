// Copyright 2026 The collaboCore authors. Licensed under the MIT license, as usql.

package env

import "context"

// The c-sql server (package csql) runs the sessions of several clients in one
// process, one request at a time. Each session has variables of its own, which
// it swaps in for its requests, and each request a context of its own, which
// its statements run under, so that a timeout or `c-sql cancel` stops them.

var baseCtx = context.Background()

// Context returns the context that the statements of the input run under.
func Context() context.Context {
	return baseCtx
}

// SetContext sets the context that the statements of the input run under, and
// returns the one it replaces. A nil context is context.Background.
func SetContext(ctx context.Context) context.Context {
	if ctx == nil {
		ctx = context.Background()
	}
	old := baseCtx
	baseCtx = ctx
	return old
}

// SwapVars makes v the variables of the process, and returns the ones it
// replaces.
func SwapVars(v *Variables) *Variables {
	old := vars
	vars = v
	return old
}
