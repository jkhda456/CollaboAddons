// Copyright 2026 The collaboCore authors. Licensed under the MIT license, as
// github.com/mattn/go-sqlite3, whose API this package keeps.

//go:build wasip1

// Package sqlite3 is a database/sql driver for SQLite, named "sqlite3", for a
// Go program built for wasip1 that runs on the c-sql add-on's runtime: the
// SQLite C library is linked into that program (runtime/sqlite.c) and reached
// through wasm imports, where github.com/mattn/go-sqlite3 needs cgo. It keeps
// the parts of mattn's API that usql uses (Error, ErrNo, ErrNoExtended) and its
// DSN: a file name or a file: URI, then "?" and parameters (_busy_timeout,
// _foreign_keys, _journal_mode, _synchronous, _txlock, _loc, mode, cache,
// immutable, ...).
package sqlite3

import (
	"context"
	"database/sql"
	"database/sql/driver"
	"errors"
	"fmt"
	"io"
	"math"
	"net/url"
	"strconv"
	"strings"
	"syscall"
	"time"
	"unsafe"
)

// ErrNo is a primary result code of SQLite.
type ErrNo int

// ErrNoMask masks an extended result code to its primary code.
const ErrNoMask = 0xff

// ErrNoExtended is an extended result code of SQLite.
type ErrNoExtended int

// Error is an error of SQLite.
type Error struct {
	Code         ErrNo
	ExtendedCode ErrNoExtended
	SystemErrno  syscall.Errno
	err          string
}

// The primary result codes.
var (
	ErrError      = ErrNo(1)
	ErrInternal   = ErrNo(2)
	ErrPerm       = ErrNo(3)
	ErrAbort      = ErrNo(4)
	ErrBusy       = ErrNo(5)
	ErrLocked     = ErrNo(6)
	ErrNomem      = ErrNo(7)
	ErrReadonly   = ErrNo(8)
	ErrInterrupt  = ErrNo(9)
	ErrIoErr      = ErrNo(10)
	ErrCorrupt    = ErrNo(11)
	ErrNotFound   = ErrNo(12)
	ErrFull       = ErrNo(13)
	ErrCantOpen   = ErrNo(14)
	ErrProtocol   = ErrNo(15)
	ErrEmpty      = ErrNo(16)
	ErrSchema     = ErrNo(17)
	ErrTooBig     = ErrNo(18)
	ErrConstraint = ErrNo(19)
	ErrMismatch   = ErrNo(20)
	ErrMisuse     = ErrNo(21)
	ErrNoLFS      = ErrNo(22)
	ErrAuth       = ErrNo(23)
	ErrFormat     = ErrNo(24)
	ErrRange      = ErrNo(25)
	ErrNotADB     = ErrNo(26)
	ErrNotice     = ErrNo(27)
	ErrWarning    = ErrNo(28)
)

const (
	rcOK   = 0
	rcRow  = 100
	rcDone = 101
)

func errstr(rc int) string {
	var buf [256]byte
	n := c_errstr(int32(rc), unsafe.Pointer(&buf[0]), int32(len(buf)))
	return string(buf[:n])
}

func (err ErrNo) Error() string { return Error{Code: err}.Error() }

// Extend returns the extended code of err with by.
func (err ErrNo) Extend(by int) ErrNoExtended { return ErrNoExtended(int(err) | (by << 8)) }

func (err ErrNoExtended) Error() string {
	return Error{Code: ErrNo(int(err) & ErrNoMask), ExtendedCode: err}.Error()
}

func (err Error) Error() string {
	str := err.err
	if str == "" {
		str = errstr(int(err.Code))
	}
	if err.SystemErrno != 0 {
		str += ": " + err.SystemErrno.Error()
	}
	return str
}

// SQLiteTimestampFormats are the formats a TEXT value of a column declared as a
// date, a time or a timestamp is read with; the first is the one a time.Time
// is written with.
var SQLiteTimestampFormats = []string{
	"2006-01-02 15:04:05.999999999-07:00",
	"2006-01-02T15:04:05.999999999-07:00",
	"2006-01-02 15:04:05.999999999",
	"2006-01-02T15:04:05.999999999",
	"2006-01-02 15:04:05",
	"2006-01-02T15:04:05",
	"2006-01-02 15:04",
	"2006-01-02T15:04",
	"2006-01-02",
}

func init() {
	sql.Register("sqlite3", &SQLiteDriver{})
}

// Version returns the version of the SQLite library: its text, its number,
// and its source id (empty here).
func Version() (libVersion string, libVersionNumber int, sourceID string) {
	var buf [64]byte
	n := c_libversion(unsafe.Pointer(&buf[0]), int32(len(buf)))
	libVersion = string(buf[:n])
	var a, b, c int
	fmt.Sscanf(libVersion, "%d.%d.%d", &a, &b, &c)
	return libVersion, a*1000000 + b*1000 + c, ""
}

// SQLiteDriver is the driver.
type SQLiteDriver struct{}

// SQLiteConn is a connection: a database handle.
type SQLiteConn struct {
	db     uint32
	loc    *time.Location
	txlock string
	closed bool
}

// SQLiteTx is a transaction.
type SQLiteTx struct{ c *SQLiteConn }

// SQLiteStmt is a prepared statement.
type SQLiteStmt struct {
	c      *SQLiteConn
	s      uint32
	closed bool
	cls    bool // close with its rows
}

// SQLiteResult is the result of Exec.
type SQLiteResult struct {
	id      int64
	changes int64
}

// SQLiteRows are the rows of a query.
type SQLiteRows struct {
	s        *SQLiteStmt
	cols     []string
	decltype []string
	ctx      context.Context
	done     bool
}

func cstring(s string) (unsafe.Pointer, int32) {
	if s == "" {
		return nil, 0
	}
	return unsafe.Pointer(unsafe.StringData(s)), int32(len(s))
}

func (c *SQLiteConn) lastError(rc int32) error {
	if rc == rcOK || rc == rcRow || rc == rcDone {
		return nil
	}
	e := Error{Code: ErrNo(rc & ErrNoMask), ExtendedCode: ErrNoExtended(rc)}
	if c != nil && c.db != 0 {
		var buf [1024]byte
		n := c_errmsg(c.db, unsafe.Pointer(&buf[0]), int32(len(buf)))
		e.err = string(buf[:n])
		if x := c_extended_errcode(c.db); x != 0 && x&ErrNoMask == int32(e.Code) {
			e.ExtendedCode = ErrNoExtended(x)
		}
	}
	return e
}

// Open opens a database: a file name or a file: URI, then "?" and parameters.
func (d *SQLiteDriver) Open(dsn string) (driver.Conn, error) {
	name, query, _ := strings.Cut(dsn, "?")
	params, err := url.ParseQuery(query)
	if err != nil {
		return nil, err
	}
	get := func(keys ...string) (string, bool) {
		for _, k := range keys {
			if v, ok := params[k]; ok && len(v) > 0 {
				return v[len(v)-1], true
			}
		}
		return "", false
	}
	c := &SQLiteConn{loc: nil, txlock: "BEGIN"}
	if v, ok := get("_loc"); ok {
		switch strings.ToLower(v) {
		case "auto":
			c.loc = time.Local
		case "", "none":
		default:
			if c.loc, err = time.LoadLocation(v); err != nil {
				return nil, fmt.Errorf("invalid _loc: %v: %v", v, err)
			}
		}
	}
	if v, ok := get("_txlock"); ok {
		switch strings.ToLower(v) {
		case "immediate":
			c.txlock = "BEGIN IMMEDIATE"
		case "exclusive":
			c.txlock = "BEGIN EXCLUSIVE"
		case "deferred":
			c.txlock = "BEGIN"
		default:
			return nil, fmt.Errorf("invalid _txlock: %v", v)
		}
	}
	// open flags: SQLITE_OPEN_READWRITE|CREATE, FULLMUTEX does not apply (one thread)
	const (
		openReadOnly  = 0x1
		openReadWrite = 0x2
		openCreate    = 0x4
		openURI       = 0x40
		openMemory    = 0x80
	)
	flags := int32(openReadWrite | openCreate)
	if strings.HasPrefix(name, "file:") {
		flags |= openURI
		// the URI's own parameters (mode, cache, immutable, vfs, ...) stay on it
		var own []string
		for k, vs := range params {
			if !strings.HasPrefix(k, "_") {
				for _, v := range vs {
					own = append(own, url.QueryEscape(k)+"="+url.QueryEscape(v))
				}
			}
		}
		if len(own) > 0 {
			name += "?" + strings.Join(own, "&")
		}
	} else if v, ok := get("mode"); ok {
		switch v {
		case "ro":
			flags = openReadOnly
		case "rw":
			flags = openReadWrite
		case "memory":
			flags |= openMemory
		}
	}
	p, n := cstring(name)
	if name == "" {
		p, n = cstring(":memory:")
	}
	rc := c_open(p, n, flags, &c.db)
	if rc != rcOK {
		err := c.lastError(rc)
		if c.db != 0 {
			c_close(c.db)
		}
		return nil, err
	}
	timeout := 5000
	if v, ok := get("_busy_timeout", "_timeout"); ok {
		if timeout, err = strconv.Atoi(v); err != nil {
			c.Close()
			return nil, fmt.Errorf("invalid _busy_timeout: %v: %v", v, err)
		}
	}
	c_busy_timeout(c.db, int32(timeout))
	pragmas := []struct {
		keys   []string
		pragma string
		values map[string]string
	}{
		{[]string{"_auto_vacuum", "_vacuum"}, "auto_vacuum", map[string]string{"0": "NONE", "none": "NONE", "1": "FULL", "full": "FULL", "2": "INCREMENTAL", "incremental": "INCREMENTAL"}},
		{[]string{"_case_sensitive_like", "_cslike"}, "case_sensitive_like", nil},
		{[]string{"_defer_foreign_keys", "_defer_fk"}, "defer_foreign_keys", nil},
		{[]string{"_foreign_keys", "_fk"}, "foreign_keys", nil},
		{[]string{"_ignore_check_constraints"}, "ignore_check_constraints", nil},
		{[]string{"_journal_mode", "_journal"}, "journal_mode", map[string]string{"delete": "DELETE", "truncate": "TRUNCATE", "persist": "PERSIST", "memory": "MEMORY", "wal": "WAL", "off": "OFF"}},
		{[]string{"_locking_mode", "_locking"}, "locking_mode", map[string]string{"normal": "NORMAL", "exclusive": "EXCLUSIVE"}},
		{[]string{"_query_only"}, "query_only", nil},
		{[]string{"_recursive_triggers", "_rt"}, "recursive_triggers", nil},
		{[]string{"_secure_delete"}, "secure_delete", map[string]string{"0": "OFF", "off": "OFF", "false": "OFF", "1": "ON", "on": "ON", "true": "ON", "fast": "FAST"}},
		{[]string{"_synchronous", "_sync"}, "synchronous", map[string]string{"0": "OFF", "off": "OFF", "1": "NORMAL", "normal": "NORMAL", "2": "FULL", "full": "FULL", "3": "EXTRA", "extra": "EXTRA"}},
		{[]string{"_cache_size"}, "cache_size", nil},
	}
	for _, pr := range pragmas {
		v, ok := get(pr.keys...)
		if !ok {
			continue
		}
		val := v
		if pr.values != nil {
			if val, ok = pr.values[strings.ToLower(v)]; !ok {
				c.Close()
				return nil, fmt.Errorf("invalid %s: %v", pr.keys[0], v)
			}
		} else if pr.pragma != "cache_size" {
			switch strings.ToLower(v) {
			case "0", "no", "false", "off":
				val = "OFF"
			case "1", "yes", "true", "on":
				val = "ON"
			default:
				c.Close()
				return nil, fmt.Errorf("invalid %s: %v", pr.keys[0], v)
			}
		} else if _, err := strconv.Atoi(v); err != nil {
			c.Close()
			return nil, fmt.Errorf("invalid %s: %v", pr.keys[0], v)
		}
		if _, err := c.exec(context.Background(), "PRAGMA "+pr.pragma+" = "+val, nil); err != nil {
			c.Close()
			return nil, err
		}
	}
	return c, nil
}

// Close closes the database.
func (c *SQLiteConn) Close() error {
	if c.closed {
		return nil
	}
	c.closed = true
	rc := c_close(c.db)
	if rc != rcOK {
		return c.lastError(rc)
	}
	c.db = 0
	return nil
}

// AutoCommit reports whether the connection is outside a transaction.
func (c *SQLiteConn) AutoCommit() bool { return c_get_autocommit(c.db) != 0 }

// Ping checks the connection.
func (c *SQLiteConn) Ping(ctx context.Context) error {
	if c.closed {
		return driver.ErrBadConn
	}
	return nil
}

// Begin starts a transaction.
func (c *SQLiteConn) Begin() (driver.Tx, error) {
	return c.BeginTx(context.Background(), driver.TxOptions{})
}

// BeginTx starts a transaction.
func (c *SQLiteConn) BeginTx(ctx context.Context, opts driver.TxOptions) (driver.Tx, error) {
	if _, err := c.exec(ctx, c.txlock, nil); err != nil {
		return nil, err
	}
	return &SQLiteTx{c}, nil
}

// Commit commits the transaction.
func (tx *SQLiteTx) Commit() error {
	_, err := tx.c.exec(context.Background(), "COMMIT", nil)
	if err != nil && !tx.c.AutoCommit() {
		tx.c.exec(context.Background(), "ROLLBACK", nil)
	}
	return err
}

// Rollback rolls the transaction back.
func (tx *SQLiteTx) Rollback() error {
	_, err := tx.c.exec(context.Background(), "ROLLBACK", nil)
	return err
}

// Prepare prepares the first statement of query.
func (c *SQLiteConn) Prepare(query string) (driver.Stmt, error) {
	return c.PrepareContext(context.Background(), query)
}

// PrepareContext prepares the first statement of query.
func (c *SQLiteConn) PrepareContext(ctx context.Context, query string) (driver.Stmt, error) {
	s, _, err := c.prepare(query)
	if err != nil {
		return nil, err
	}
	if s == nil {
		return nil, errors.New("sqlite3: no statement")
	}
	return s, nil
}

// prepare prepares the first statement of query and returns the rest. A query
// of only comments and blanks gives no statement.
func (c *SQLiteConn) prepare(query string) (*SQLiteStmt, string, error) {
	var s uint32
	var tail int32
	p, n := cstring(query)
	rc := c_prepare(c.db, p, n, &s, &tail)
	if rc != rcOK {
		return nil, "", c.lastError(rc)
	}
	rest := ""
	if int(tail) < len(query) {
		rest = query[tail:]
	}
	if s == 0 {
		return nil, rest, nil
	}
	return &SQLiteStmt{c: c, s: s}, rest, nil
}

func (c *SQLiteConn) exec(ctx context.Context, query string, args []driver.NamedValue) (driver.Result, error) {
	start := 0
	var res driver.Result = &SQLiteResult{}
	for {
		s, rest, err := c.prepare(query)
		if err != nil {
			return nil, err
		}
		if s != nil {
			na := s.NumInput()
			if len(args)-start < na {
				s.Close()
				return nil, fmt.Errorf("not enough args to execute query: want %d got %d", na, len(args)-start)
			}
			r, err := s.exec(ctx, args[start:start+na])
			s.Close()
			if err != nil {
				return nil, err
			}
			res = r
			start += na
		}
		if strings.TrimSpace(rest) == "" {
			return res, nil
		}
		query = rest
	}
}

// ExecContext runs the statements of query, each taking the next arguments.
func (c *SQLiteConn) ExecContext(ctx context.Context, query string, args []driver.NamedValue) (driver.Result, error) {
	return c.exec(ctx, query, args)
}

// QueryContext runs the statements of query and returns the rows of the last.
func (c *SQLiteConn) QueryContext(ctx context.Context, query string, args []driver.NamedValue) (driver.Rows, error) {
	start := 0
	for {
		s, rest, err := c.prepare(query)
		if err != nil {
			return nil, err
		}
		if s == nil {
			if strings.TrimSpace(rest) == "" {
				return nil, errors.New("sqlite3: no statement")
			}
			query = rest
			continue
		}
		s.cls = true
		na := s.NumInput()
		if len(args)-start < na {
			s.Close()
			return nil, fmt.Errorf("not enough args to execute query: want %d got %d", na, len(args)-start)
		}
		rows, err := s.query(ctx, args[start:start+na])
		if err != nil {
			s.Close()
			return nil, err
		}
		start += na
		if strings.TrimSpace(rest) == "" {
			return rows, nil
		}
		rows.Close()
		query = rest
	}
}

// Close finalizes the statement.
func (s *SQLiteStmt) Close() error {
	if s.closed {
		return nil
	}
	s.closed = true
	rc := c_finalize(s.s)
	s.s = 0
	if rc != rcOK {
		return s.c.lastError(rc)
	}
	return nil
}

// NumInput is the number of parameters of the statement.
func (s *SQLiteStmt) NumInput() int { return int(c_bind_parameter_count(s.s)) }

func (s *SQLiteStmt) bind(args []driver.NamedValue) error {
	c_reset(s.s)
	c_clear_bindings(s.s)
	for i, a := range args {
		pos := int32(a.Ordinal)
		if a.Name != "" {
			pos = 0
			for _, prefix := range []string{":", "@", "$"} {
				p, n := cstring(prefix + a.Name)
				if pos = c_bind_parameter_index(s.s, p, n); pos > 0 {
					break
				}
			}
			if pos == 0 {
				continue
			}
		} else if pos == 0 {
			pos = int32(i + 1)
		}
		var rc int32
		switch v := a.Value.(type) {
		case nil:
			rc = c_bind_null(s.s, pos)
		case int64:
			rc = c_bind_int64(s.s, pos, v)
		case bool:
			b := int64(0)
			if v {
				b = 1
			}
			rc = c_bind_int64(s.s, pos, b)
		case float64:
			rc = c_bind_double(s.s, pos, v)
		case []byte:
			if v == nil {
				rc = c_bind_null(s.s, pos)
			} else if len(v) == 0 {
				rc = c_bind_blob(s.s, pos, unsafe.Pointer(&[1]byte{}), 0)
			} else {
				rc = c_bind_blob(s.s, pos, unsafe.Pointer(&v[0]), int32(len(v)))
			}
		case string:
			p, n := cstring(v)
			if p == nil {
				p = unsafe.Pointer(&[1]byte{})
			}
			rc = c_bind_text(s.s, pos, p, n)
		case time.Time:
			t := v.Format(SQLiteTimestampFormats[0])
			p, n := cstring(t)
			rc = c_bind_text(s.s, pos, p, n)
		default:
			return fmt.Errorf("sqlite3: unsupported type %T", a.Value)
		}
		if rc != rcOK {
			return s.c.lastError(rc)
		}
	}
	return nil
}

// step runs one step, with the context's deadline for SQLite's progress
// handler (runtime/sqlite.c), which interrupts a statement that runs past it.
func (s *SQLiteStmt) step(ctx context.Context) int32 {
	if d, ok := ctx.Deadline(); ok {
		c_set_deadline(s.c.db, d.UnixNano())
		defer c_set_deadline(s.c.db, 0)
	}
	return c_step(s.s)
}

// ctxErr gives an interrupted statement's error as its context's: past its
// deadline context.DeadlineExceeded, and a statement interrupted by SIGUSR1
// (`c-sql cancel`: the program cannot read its socket while SQLite runs)
// context.Canceled.
func ctxErr(ctx context.Context, err error) error {
	if e, ok := err.(Error); ok && e.Code == ErrInterrupt {
		if ctx.Err() != nil {
			return ctx.Err()
		}
		// SQLite's progress handler stops a statement at the context's
		// deadline, while Go's timers wait for SQLite to return: the context
		// may not say so yet
		if d, ok := ctx.Deadline(); ok && !time.Now().Before(d) {
			return context.DeadlineExceeded
		}
		return context.Canceled
	}
	return err
}

func (s *SQLiteStmt) exec(ctx context.Context, args []driver.NamedValue) (driver.Result, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	if err := s.bind(args); err != nil {
		return nil, err
	}
	for {
		rc := s.step(ctx)
		switch rc {
		case rcRow:
			continue
		case rcDone:
			return &SQLiteResult{id: c_last_insert_rowid(s.c.db), changes: c_changes64(s.c.db)}, nil
		default:
			err := s.c.lastError(rc)
			c_reset(s.s)
			return nil, ctxErr(ctx, err)
		}
	}
}

func (s *SQLiteStmt) query(ctx context.Context, args []driver.NamedValue) (driver.Rows, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	if err := s.bind(args); err != nil {
		return nil, err
	}
	n := int(c_column_count(s.s))
	r := &SQLiteRows{s: s, cols: make([]string, n), decltype: make([]string, n), ctx: ctx}
	var buf [512]byte
	for i := 0; i < n; i++ {
		k := c_column_name(s.s, int32(i), unsafe.Pointer(&buf[0]), int32(len(buf)))
		r.cols[i] = string(buf[:k])
		if k = c_column_decltype(s.s, int32(i), unsafe.Pointer(&buf[0]), int32(len(buf))); k > 0 {
			r.decltype[i] = strings.ToLower(string(buf[:k]))
		}
	}
	return r, nil
}

// Exec runs the statement.
func (s *SQLiteStmt) Exec(args []driver.Value) (driver.Result, error) {
	return s.exec(context.Background(), named(args))
}

// ExecContext runs the statement.
func (s *SQLiteStmt) ExecContext(ctx context.Context, args []driver.NamedValue) (driver.Result, error) {
	return s.exec(ctx, args)
}

// Query runs the statement and returns its rows.
func (s *SQLiteStmt) Query(args []driver.Value) (driver.Rows, error) {
	return s.query(context.Background(), named(args))
}

// QueryContext runs the statement and returns its rows.
func (s *SQLiteStmt) QueryContext(ctx context.Context, args []driver.NamedValue) (driver.Rows, error) {
	return s.query(ctx, args)
}

func named(args []driver.Value) []driver.NamedValue {
	v := make([]driver.NamedValue, len(args))
	for i, a := range args {
		v[i] = driver.NamedValue{Ordinal: i + 1, Value: a}
	}
	return v
}

// LastInsertId is the rowid of the last row inserted.
func (r *SQLiteResult) LastInsertId() (int64, error) { return r.id, nil }

// RowsAffected is the number of rows the statement changed.
func (r *SQLiteResult) RowsAffected() (int64, error) { return r.changes, nil }

// Columns are the names of the columns.
func (r *SQLiteRows) Columns() []string { return r.cols }

// ColumnTypeDatabaseTypeName is the declared type of a column, in upper case.
func (r *SQLiteRows) ColumnTypeDatabaseTypeName(i int) string { return strings.ToUpper(r.decltype[i]) }

// Close ends the rows (and the statement, for a query run on the connection).
func (r *SQLiteRows) Close() error {
	if r.s.closed {
		return nil
	}
	if r.s.cls {
		return r.s.Close()
	}
	c_reset(r.s.s)
	return nil
}

// Next reads the next row.
func (r *SQLiteRows) Next(dest []driver.Value) error {
	if r.done {
		return io.EOF
	}
	rc := r.s.step(r.ctx)
	switch rc {
	case rcDone:
		r.done = true
		return io.EOF
	case rcRow:
	default:
		r.done = true
		err := r.s.c.lastError(rc)
		c_reset(r.s.s)
		return ctxErr(r.ctx, err)
	}
	for i := range dest {
		if i >= len(r.cols) {
			break
		}
		dt := r.decltype[i]
		switch c_column_type(r.s.s, int32(i)) {
		case 1: // INTEGER
			v := c_column_int64(r.s.s, int32(i))
			switch dt {
			case "timestamp", "datetime", "date":
				var t time.Time
				if v > 1e12 || v < -1e12 {
					t = time.Unix(0, v*int64(time.Millisecond))
				} else {
					t = time.Unix(v, 0)
				}
				t = t.UTC()
				if r.s.c.loc != nil {
					t = t.In(r.s.c.loc)
				}
				dest[i] = t
			case "boolean":
				dest[i] = v > 0
			default:
				dest[i] = v
			}
		case 2: // FLOAT
			v := c_column_double(r.s.s, int32(i))
			if (dt == "timestamp" || dt == "datetime" || dt == "date") && !math.IsNaN(v) {
				sec, frac := math.Modf(v)
				t := time.Unix(int64(sec), int64(frac*1e9)).UTC()
				if r.s.c.loc != nil {
					t = t.In(r.s.c.loc)
				}
				dest[i] = t
			} else {
				dest[i] = v
			}
		case 4: // BLOB
			n := c_column_bytes(r.s.s, int32(i))
			b := make([]byte, n)
			if n > 0 {
				c_column_copy(r.s.s, int32(i), unsafe.Pointer(&b[0]), n)
			}
			dest[i] = b
		case 5: // NULL
			dest[i] = nil
		default: // TEXT
			n := c_column_bytes(r.s.s, int32(i))
			b := make([]byte, n)
			if n > 0 {
				c_column_copy(r.s.s, int32(i), unsafe.Pointer(&b[0]), n)
			}
			s := string(b)
			switch dt {
			case "timestamp", "datetime", "date":
				st := strings.TrimSuffix(s, "Z")
				var t time.Time
				var err error
				for _, f := range SQLiteTimestampFormats {
					if t, err = time.ParseInLocation(f, st, time.UTC); err == nil {
						break
					}
				}
				if err == nil {
					if r.s.c.loc != nil {
						t = t.In(r.s.c.loc)
					}
					dest[i] = t
				} else {
					dest[i] = s
				}
			default:
				dest[i] = s
			}
		}
	}
	return nil
}
