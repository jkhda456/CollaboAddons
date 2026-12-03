// Copyright 2026 The collaboCore authors. Licensed under the MIT license, as usql.

package handler

import (
	"context"
	"fmt"

	"github.com/xo/dbmeta"
	"github.com/xo/usql/drivers"
	"github.com/xo/usql/text"
)

// What the c-sql server (package csql) needs of a handler beyond what usql's
// command line uses.

// RunScript runs s as the input of the handler, as -c and -f do: its
// statements and meta commands in turn, with \if blocks of its own, and what
// is left in the query buffer at its end sent. It returns the error of the
// last statement that failed, which it has already written out.
func (h *Handler) RunScript(s string) error {
	h.quit = false
	return h.runText(s)
}

// InTransaction reports whether a transaction is open.
func (h *Handler) InTransaction() bool {
	return h.tx != nil
}

// Database returns the current database as dbmeta reports it, or "".
func (h *Handler) Database() string {
	if h.database.Valid {
		return h.database.V
	}
	return ""
}

// ServerVersion returns the version of the database server, as the line that
// usql writes when it connects at a terminal.
func (h *Handler) ServerVersion(ctx context.Context) (string, error) {
	if h.db == nil {
		return "", text.ErrNotConnected
	}
	if _, ok := dbmeta.Dialect(h.u.Dialect).Info(); ok && !drivers.OwnVersion(h.u) {
		m, err := h.metadata(ctx)
		if err != nil {
			return "", err
		}
		return m.String(), nil
	}
	return drivers.Version(ctx, h.u, h.DB())
}

// ConnInfo returns usql's line for a connection: the scheme and the version.
func (h *Handler) ConnInfo(ctx context.Context) string {
	ver, err := h.ServerVersion(ctx)
	switch {
	case err != nil:
		ver = fmt.Sprintf("<unknown, error: %v>", err)
	case ver == "":
		ver = "<unknown>"
	}
	return fmt.Sprintf(text.ConnInfo, h.u.SchemeName, ver)
}
