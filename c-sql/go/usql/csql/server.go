// Copyright 2026 The collaboCore authors. Licensed under the MIT license, as usql.

// Package csql is the server of c-sql, collaboCore's command line for SQL
// databases: usql's sessions kept open in one process, between commands that
// each run one line (or one script) and end, as c-sh keeps terminal sessions.
//
// The client (c-sql, in C) connects to the server's Unix socket, starting the
// server when there is none (`usql --c-sql-server SOCKET`), and sends its
// command line. Frames go both ways: a kind byte, a big-endian uint32 length,
// the payload.
//
//	client → server  q  the request: JSON {"args":[...],"cwd":"..."}
//	                 i  standard input (what the server asked for), j its end
//	                 v  the value of an environment variable it asked for, u: unset
//	                 c  cancel the request (Ctrl-C at the client)
//	server → client  o  standard output, e  standard error
//	                 I  send standard input, G  send the variable named
//	                 x  the exit status (decimal), the last frame
//
// A request runs on its session's usql handler, as -c and -f run in usql. The
// requests run one at a time, because usql keeps its variables in the process
// (env.Vars): each session has its own and swaps them in for its request.
package csql

import (
	"bufio"
	"context"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/url"
	"os"
	"os/user"
	"path/filepath"
	"regexp"
	"runtime"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/go-git/go-billy/v5/memfs"
	"github.com/xo/dburl"
	"github.com/xo/rline"
	"github.com/xo/usql/drivers"
	"github.com/xo/usql/env"
	"github.com/xo/usql/feed"
	"github.com/xo/usql/handler"
	"github.com/xo/usql/metacmd"
	"github.com/xo/usql/text"
)

// Exit statuses, as c-sh has them where they mean the same.
const (
	exitOK        = 0
	exitFailed    = 1 // a statement failed
	exitUsage     = 2
	exitTimeout   = 3
	exitNoSession = 4
	exitConnect   = 5
	exitCancelled = 130
)

// Version is the version of c-sql's server and protocol.
const Version = "1"

type server struct {
	sock    string
	idle    time.Duration
	started time.Time

	mu       sync.Mutex // sessions, last
	sessions map[string]*session
	last     time.Time
	ln       net.Listener
	stopping bool

	run sync.Mutex // one request runs at a time
}

type session struct {
	name     string
	url      string // without its password
	scheme   string
	h        *handler.Handler
	l        *rline.Prompt
	vars     *env.Variables
	out, err switchWriter
	opened   time.Time
	used     time.Time
	requests int
	info     string // usql's "Connected with driver ..." line

	// the request that runs, if any
	busy   bool
	cancel context.CancelFunc
}

// Main runs the server: `usql --c-sql-server SOCKET [--idle MINUTES]`.
func Main(args []string) int {
	if len(args) < 1 {
		fmt.Fprintln(os.Stderr, "usage: usql --c-sql-server SOCKET [--idle MINUTES]")
		return exitUsage
	}
	s := &server{sock: args[0], idle: 10 * time.Minute, started: time.Now(), sessions: map[string]*session{}}
	for i := 1; i+1 < len(args); i += 2 {
		if args[i] == "--idle" {
			if m, err := strconv.ParseFloat(args[i+1], 64); err == nil {
				s.idle = time.Duration(m * float64(time.Minute))
			}
		}
	}
	s.last = time.Now()
	_ = os.Remove(s.sock)
	ln, err := net.Listen("unix", s.sock)
	if err != nil {
		fmt.Fprintln(os.Stderr, "c-sql server:", err)
		return 1
	}
	s.ln = ln
	fmt.Fprintf(os.Stderr, "c-sql server %s: listening on %s (pid %d)\n", Version, s.sock, pid())
	go s.watchIdle()
	for {
		c, err := ln.Accept()
		if err != nil {
			s.mu.Lock()
			stopping := s.stopping
			s.mu.Unlock()
			if stopping {
				return 0
			}
			fmt.Fprintln(os.Stderr, "c-sql server: accept:", err)
			time.Sleep(100 * time.Millisecond)
			continue
		}
		go s.serve(c)
	}
}

// watchIdle stops the server when it has had no session for s.idle.
func (s *server) watchIdle() {
	for range time.Tick(15 * time.Second) {
		s.mu.Lock()
		idle := len(s.sessions) == 0 && s.idle > 0 && time.Since(s.last) > s.idle
		s.mu.Unlock()
		if idle {
			fmt.Fprintln(os.Stderr, "c-sql server: no sessions, stopping")
			s.shutdown()
			os.Exit(0)
		}
	}
}

func (s *server) shutdown() {
	s.mu.Lock()
	s.stopping = true
	all := make([]*session, 0, len(s.sessions))
	for _, x := range s.sessions {
		all = append(all, x)
	}
	s.sessions = map[string]*session{}
	s.mu.Unlock()
	for _, x := range all {
		x.close()
	}
	s.ln.Close()
	_ = os.Remove(s.sock)
}

// ---- the connection of a client ----------------------------------------------------------

const maxFrame = 16 << 20

type client struct {
	c   net.Conn
	r   *bufio.Reader
	wmu sync.Mutex

	mu        sync.Mutex
	cancel    context.CancelFunc // of the request that runs
	cancelled bool
	gone      bool
	stdin     chan []byte // frames of standard input; closed at its end
	env       chan *string
}

func (c *client) write(kind byte, p []byte) error {
	c.wmu.Lock()
	defer c.wmu.Unlock()
	for first := true; first || len(p) > 0; first = false {
		n := len(p)
		if n > 1<<20 {
			n = 1 << 20
		}
		var head [5]byte
		head[0] = kind
		binary.BigEndian.PutUint32(head[1:], uint32(n))
		if _, err := c.c.Write(head[:]); err != nil {
			return err
		}
		if _, err := c.c.Write(p[:n]); err != nil {
			return err
		}
		p = p[n:]
	}
	return nil
}

func (c *client) read() (byte, []byte, error) {
	var head [5]byte
	if _, err := io.ReadFull(c.r, head[:]); err != nil {
		return 0, nil, err
	}
	n := binary.BigEndian.Uint32(head[1:])
	if n > maxFrame {
		return 0, nil, fmt.Errorf("frame of %d bytes", n)
	}
	p := make([]byte, n)
	if _, err := io.ReadFull(c.r, p); err != nil {
		return 0, nil, err
	}
	return head[0], p, nil
}

// reader takes the frames that follow the request.
func (c *client) reader() {
	for {
		kind, p, err := c.read()
		if err != nil {
			c.mu.Lock()
			c.gone = true
			if c.cancel != nil {
				c.cancel()
			}
			c.mu.Unlock()
			close(c.stdin)
			close(c.env)
			return
		}
		switch kind {
		case 'i':
			c.stdin <- p
		case 'j':
			c.stdin <- nil
		case 'v':
			s := string(p)
			c.env <- &s
		case 'u':
			c.env <- nil
		case 'c':
			c.mu.Lock()
			c.cancelled = true
			if c.cancel != nil {
				c.cancel()
			}
			c.mu.Unlock()
		}
	}
}

// Stdin asks the client for its standard input and reads all of it.
func (c *client) Stdin() ([]byte, error) {
	if err := c.write('I', nil); err != nil {
		return nil, err
	}
	var all []byte
	for p := range c.stdin {
		if p == nil {
			return all, nil
		}
		all = append(all, p...)
	}
	return all, errors.New("the client went away")
}

// Getenv asks the client for a variable of its environment.
func (c *client) Getenv(name string) (string, bool) {
	if err := c.write('G', []byte(name)); err != nil {
		return "", false
	}
	v, ok := <-c.env
	if !ok || v == nil {
		return "", false
	}
	return *v, true
}

type frameWriter struct {
	c    *client
	kind byte
}

func (w frameWriter) Write(p []byte) (int, error) {
	if len(p) == 0 {
		return 0, nil
	}
	if err := w.c.write(w.kind, p); err != nil {
		return 0, err
	}
	return len(p), nil
}

// switchWriter is where a session writes: the client of its request, or
// nowhere between requests.
type switchWriter struct {
	mu sync.Mutex
	w  io.Writer
}

func (s *switchWriter) set(w io.Writer) {
	s.mu.Lock()
	s.w = w
	s.mu.Unlock()
}

func (s *switchWriter) Write(p []byte) (int, error) {
	s.mu.Lock()
	w := s.w
	s.mu.Unlock()
	if w == nil {
		return len(p), nil
	}
	return w.Write(p)
}

// ---- requests ----------------------------------------------------------------------------

type request struct {
	Args []string `json:"args"`
	Cwd  string   `json:"cwd"`
}

// call is one request of one client.
type call struct {
	s      *server
	c      *client
	req    request
	stdout io.Writer
	stderr io.Writer
}

func (k *call) errorf(code int, format string, v ...any) int {
	fmt.Fprintf(k.stderr, "c-sql: "+format+"\n", v...)
	return code
}

func (s *server) serve(conn net.Conn) {
	defer conn.Close()
	c := &client{c: conn, r: bufio.NewReader(conn), stdin: make(chan []byte, 16), env: make(chan *string, 1)}
	kind, p, err := c.read()
	if err != nil || kind != 'q' {
		return
	}
	k := &call{s: s, c: c, stdout: frameWriter{c, 'o'}, stderr: frameWriter{c, 'e'}}
	code := exitUsage
	if err := json.Unmarshal(p, &k.req); err != nil {
		code = k.errorf(exitUsage, "bad request: %v", err)
	} else {
		go c.reader()
		code = k.dispatch()
	}
	s.mu.Lock()
	s.last = time.Now()
	s.mu.Unlock()
	_ = c.write('x', []byte(strconv.Itoa(code)))
}

func (k *call) dispatch() int {
	args := k.req.Args
	if len(args) == 0 {
		return k.errorf(exitUsage, "no command (c-sql help)")
	}
	switch args[0] {
	case "open", "connect":
		return k.open(args[1:])
	case "run", "exec", "sql":
		return k.runCmd(args[1:])
	case "list", "ls":
		return k.list(args[1:])
	case "info":
		return k.info(args[1:])
	case "close", "disconnect":
		return k.closeCmd(args[1:])
	case "cancel":
		return k.cancelCmd(args[1:])
	case "drivers":
		return k.drivers(args[1:])
	case "status":
		return k.status(args[1:])
	case "stop":
		return k.stop(args[1:])
	case "ping":
		fmt.Fprintln(k.stdout, "pong", Version)
		return exitOK
	}
	return k.errorf(exitUsage, "unknown command %q (c-sql help)", args[0])
}

// ---- options -----------------------------------------------------------------------------

// opts are the options of a command line: flags anywhere, "--" ends them.
type opts struct {
	pos   []string
	vals  map[string][]string
	bools map[string]bool
}

// parse reads args with the flags that take a value (takes) and those that do
// not (switches); each name lists its spellings, the first being the key.
func parse(args []string, takes, switches [][]string) (*opts, error) {
	o := &opts{vals: map[string][]string{}, bools: map[string]bool{}}
	key := func(list [][]string, name string) string {
		for _, names := range list {
			for _, n := range names {
				if n == name {
					return names[0]
				}
			}
		}
		return ""
	}
	for i := 0; i < len(args); i++ {
		a := args[i]
		if a == "--" {
			o.pos = append(o.pos, args[i+1:]...)
			break
		}
		if len(a) < 2 || a[0] != '-' || a == "-" {
			o.pos = append(o.pos, a)
			continue
		}
		name, val, hasVal := strings.Cut(a, "=")
		if k := key(takes, name); k != "" {
			if !hasVal {
				if i+1 >= len(args) {
					return nil, fmt.Errorf("%s needs a value", name)
				}
				i++
				val = args[i]
			}
			o.vals[k] = append(o.vals[k], val)
			continue
		}
		if k := key(switches, name); k != "" && !hasVal {
			o.bools[k] = true
			continue
		}
		return nil, fmt.Errorf("unknown option %s", name)
	}
	return o, nil
}

func (o *opts) get(name string) string {
	if v := o.vals[name]; len(v) > 0 {
		return v[len(v)-1]
	}
	return ""
}

func seconds(s string) (time.Duration, error) {
	if s == "" {
		return 0, nil
	}
	f, err := strconv.ParseFloat(s, 64)
	if err != nil || f < 0 {
		return 0, fmt.Errorf("--timeout takes seconds, not %q", s)
	}
	return time.Duration(f * float64(time.Second)), nil
}

var nameRE = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$`)

func (s *server) get(name string) *session {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.sessions[name]
}

// ---- open --------------------------------------------------------------------------------

func newVars() *env.Variables {
	v := env.NewDefaultVars()
	// the user's configuration, as usql reads it (named connections, settings)
	if dir, err := env.ConfigDir(); err == nil {
		for _, ext := range []string{".yaml", ".yml"} {
			name := filepath.Join(dir, text.ConfigName+ext)
			if _, err := os.Stat(name); err == nil {
				old := env.SwapVars(v)
				for _, err := range v.LoadConfig(name, metacmd.Has) {
					fmt.Fprintln(os.Stderr, "c-sql server: config:", err)
				}
				env.SwapVars(old)
				break
			}
		}
	}
	// no pager, colors or terminal graphics: the output goes to a program
	for k, val := range map[string]string{"pager": "", "syntax_hl": "false", "term_graphics": "none"} {
		_ = v.SetSetting(k, val)
	}
	_, _ = v.SetPrint("pager", "off")
	return v
}

func currentUser() *user.User {
	if u, err := user.Current(); err == nil && u.Username != "" {
		return u
	}
	home, _ := os.UserHomeDir()
	if home == "" {
		home = "/root"
	}
	name := os.Getenv("USER")
	if name == "" {
		name = "root"
	}
	return &user.User{Uid: "0", Gid: "0", Username: name, HomeDir: home}
}

// withPassword puts pass into the URL of dsn, with its user or the client's.
func withPassword(dsn, pass string, u *user.User) (string, error) {
	if c, ok := env.Vars().GetConn(dsn); ok && len(c) > 0 {
		dsn = c[0]
	}
	p, err := dburl.Parse(dsn)
	if err != nil {
		return "", err
	}
	name := u.Username
	if p.User != nil && p.User.Username() != "" {
		name = p.User.Username()
	}
	p.User = url.UserPassword(name, pass)
	return p.URL.String(), nil
}

// redact gives dsn without its password, as list and info show it.
func redact(dsn string) string {
	if p, err := dburl.Parse(dsn); err == nil && p.URL.Scheme != "" {
		return p.URL.Redacted()
	}
	return dsn
}

func (k *call) open(args []string) int {
	o, err := parse(args, [][]string{
		{"--password-env"}, {"--set", "-v", "--variable"}, {"--pset", "-P"}, {"--timeout"}, {"--user", "-U"},
	}, [][]string{{"--password-stdin"}, {"--replace"}, {"--quiet", "-q"}})
	if err != nil {
		return k.errorf(exitUsage, "open: %v", err)
	}
	if len(o.pos) != 2 {
		return k.errorf(exitUsage, "usage: c-sql open NAME DSN [--password-env VAR] [--set NAME=VALUE]...")
	}
	name, dsn := o.pos[0], o.pos[1]
	if !nameRE.MatchString(name) {
		return k.errorf(exitUsage, "open: a name is letters, digits, '_', '.', '-' (not %q)", name)
	}
	timeout, err := seconds(o.get("--timeout"))
	if err != nil {
		return k.errorf(exitUsage, "open: %v", err)
	}
	if old := k.s.get(name); old != nil {
		if !o.bools["--replace"] {
			return k.errorf(exitUsage, "open: a session named %s is open (c-sql close %s, or open --replace)", name, name)
		}
	}
	var pass *string
	switch {
	case o.get("--password-env") != "":
		v, ok := k.c.Getenv(o.get("--password-env"))
		if !ok {
			return k.errorf(exitUsage, "open: %s is not set", o.get("--password-env"))
		}
		pass = &v
	case o.bools["--password-stdin"]:
		b, err := k.c.Stdin()
		if err != nil {
			return k.errorf(exitUsage, "open: %v", err)
		}
		v := strings.TrimRight(string(b), "\r\n")
		pass = &v
	}

	k.s.run.Lock()
	defer k.s.run.Unlock()
	ctx, cancel := k.context(timeout)
	defer cancel()
	sess := &session{name: name, vars: newVars(), opened: time.Now()}
	sess.used = sess.opened
	oldVars := env.SwapVars(sess.vars)
	defer env.SwapVars(oldVars)
	oldCtx := env.SetContext(ctx)
	defer env.SetContext(oldCtx)
	k.chdir()
	sess.out.set(k.stdout)
	sess.err.set(k.stderr)
	defer sess.out.set(nil)
	defer sess.err.set(nil)
	for _, kv := range o.vals["--set"] {
		n, v, _ := strings.Cut(kv, "=")
		if err := sess.vars.Set(n, v); err != nil {
			return k.errorf(exitUsage, "open: --set %s: %v", kv, err)
		}
	}
	for _, kv := range o.vals["--pset"] {
		n, v, _ := strings.Cut(kv, "=")
		if _, err := sess.vars.SetPrint(n, v); err != nil {
			return k.errorf(exitUsage, "open: --pset %s: %v", kv, err)
		}
	}
	u := currentUser()
	if o.get("--user") != "" {
		u.Username = o.get("--user")
	}
	if pass != nil {
		if dsn, err = withPassword(dsn, *pass, u); err != nil {
			return k.errorf(exitUsage, "open: %v", err)
		}
	} else if o.get("--user") != "" {
		if p, err := dburl.Parse(dsn); err == nil && p.User == nil {
			p.User = url.User(u.Username)
			dsn = p.URL.String()
		}
	}
	sess.l, err = rline.New(
		rline.WithStdin(strings.NewReader("")),
		rline.WithStdout(&sess.out),
		rline.WithStderr(&sess.err),
		rline.WithHistory(false),
		rline.WithColor(false),
		rline.WithAppName(text.CommandName),
	)
	if err != nil {
		return k.errorf(exitConnect, "open %s: %v", name, err)
	}
	wd, _ := os.Getwd()
	if sess.h, err = handler.New(sess.l, feed.NewLines(strings.NewReader("")), u, wd, memfs.New(), true); err != nil {
		return k.errorf(exitConnect, "open %s: %v", name, err)
	}
	if err := sess.h.Open(ctx, dsn); err != nil {
		if ctx.Err() == context.DeadlineExceeded {
			return k.errorf(exitTimeout, "open %s: timed out after %s", name, timeout)
		}
		return k.errorf(exitConnect, "open %s: %v", name, err)
	}
	sess.url = redact(dsn)
	if hu := sess.h.URL(); hu != nil {
		sess.scheme = hu.SchemeName
	}
	sess.info = sess.h.ConnInfo(ctx)
	// replace the old session only now that the new one is open
	k.s.mu.Lock()
	old := k.s.sessions[name]
	k.s.sessions[name] = sess
	k.s.last = time.Now()
	k.s.mu.Unlock()
	if old != nil {
		old.close()
	}
	if !o.bools["--quiet"] {
		fmt.Fprintf(k.stdout, "%s: %s\n", name, sess.info)
	}
	return exitOK
}

// context is the context of a request: cancelled by the client, and after
// timeout when it is not 0.
func (k *call) context(timeout time.Duration) (context.Context, context.CancelFunc) {
	ctx, cancel := context.WithCancel(context.Background())
	if timeout > 0 {
		ctx, cancel = context.WithTimeout(context.Background(), timeout)
	}
	k.c.mu.Lock()
	k.c.cancel = cancel
	if k.c.cancelled || k.c.gone {
		cancel()
	}
	k.c.mu.Unlock()
	return ctx, cancel
}

func (k *call) chdir() {
	if k.req.Cwd != "" {
		_ = os.Chdir(k.req.Cwd)
	}
}

func (x *session) close() {
	if x.h == nil {
		return
	}
	if x.h.Close() == text.ErrPreviousTransactionExists {
		_ = x.h.Rollback()
		_ = x.h.Close()
	}
	if x.l != nil {
		x.l.Close()
	}
}

// ---- run ---------------------------------------------------------------------------------

// formats are the --format values, and the print settings each sets.
var formats = map[string][][2]string{
	"aligned":         {{"format", "aligned"}},
	"wrapped":         {{"format", "wrapped"}},
	"unaligned":       {{"format", "unaligned"}},
	"csv":             {{"format", "csv"}, {"csv_fieldsep", ","}},
	"tsv":             {{"format", "csv"}, {"csv_fieldsep", "\t"}},
	"json":            {{"format", "json"}},
	"vertical":        {{"format", "vertical"}},
	"html":            {{"format", "html"}},
	"markdown":        {{"format", "markdown"}},
	"asciidoc":        {{"format", "asciidoc"}},
	"latex":           {{"format", "latex"}},
	"latex-longtable": {{"format", "latex-longtable"}},
	"troff-ms":        {{"format", "troff-ms"}},
}

func (k *call) runCmd(args []string) int {
	o, err := parse(args, [][]string{
		{"--file", "-f"}, {"--format", "-F"}, {"--output", "-o"}, {"--timeout"}, {"--set", "-v", "--variable"},
		{"--pset", "-P"}, {"--null"},
	}, [][]string{
		{"--tuples-only", "-t"}, {"--expanded", "-x"}, {"--on-error-stop", "--stop"},
		{"--csv"}, {"--json"}, {"--tsv"}, {"--quiet", "-q"}, {"--stdin"}, {"--single-transaction", "-1"},
	})
	if err != nil {
		return k.errorf(exitUsage, "run: %v", err)
	}
	if len(o.pos) < 1 {
		return k.errorf(exitUsage, "usage: c-sql run NAME [SQL...] [-f FILE] [--format FORMAT] [--timeout SECONDS]")
	}
	name := o.pos[0]
	sess := k.s.get(name)
	if sess == nil {
		return k.errorf(exitNoSession, "no session named %s (c-sql list; c-sql open %s DSN)", name, name)
	}
	timeout, err := seconds(o.get("--timeout"))
	if err != nil {
		return k.errorf(exitUsage, "run: %v", err)
	}
	format := o.get("--format")
	for _, f := range []string{"csv", "json", "tsv"} {
		if o.bools["--"+f] {
			format = f
		}
	}
	if format != "" && formats[format] == nil {
		return k.errorf(exitUsage, "run: --format is one of aligned, csv, tsv, json, unaligned, vertical, wrapped, html, markdown, asciidoc, latex, latex-longtable, troff-ms (not %q)", format)
	}

	// the script: the SQL arguments, then the files, or standard input
	var parts []string
	stdin := o.bools["--stdin"]
	if len(o.pos) == 2 && o.pos[1] == "-" {
		stdin = true
	} else if len(o.pos) > 1 {
		parts = append(parts, strings.Join(o.pos[1:], " "))
	}
	k.chdir()
	for _, f := range o.vals["--file"] {
		var b []byte
		if f == "-" {
			b, err = k.c.Stdin()
		} else {
			b, err = os.ReadFile(f)
		}
		if err != nil {
			return k.errorf(exitUsage, "run: %v", err)
		}
		parts = append(parts, string(b))
	}
	if (len(parts) == 0 && len(o.vals["--file"]) == 0) || stdin {
		b, err := k.c.Stdin()
		if err != nil {
			return k.errorf(exitUsage, "run: %v", err)
		}
		parts = append(parts, string(b))
	}
	script := strings.Join(parts, "\n")
	single := o.bools["--single-transaction"]
	if single {
		// as psql -1: BEGIN, the script stopping at its first error, COMMIT; ROLLBACK after
		// an error (below)
		script = "BEGIN;\n" + script + "\nCOMMIT;\n"
	}

	var out io.Writer = k.stdout
	var outFile *os.File
	if f := o.get("--output"); f != "" {
		if outFile, err = os.OpenFile(f, os.O_CREATE|os.O_TRUNC|os.O_WRONLY, 0o644); err != nil {
			return k.errorf(exitUsage, "run: %v", err)
		}
		defer outFile.Close()
		out = outFile
	}

	k.s.run.Lock()
	defer k.s.run.Unlock()
	ctx, cancel := k.context(timeout)
	defer cancel()
	k.s.mu.Lock()
	if k.s.sessions[name] != sess {
		k.s.mu.Unlock()
		return k.errorf(exitNoSession, "session %s was closed", name)
	}
	sess.busy, sess.cancel = true, cancel
	k.s.mu.Unlock()
	defer func() {
		k.s.mu.Lock()
		sess.busy, sess.cancel = false, nil
		sess.used = time.Now()
		sess.requests++
		k.s.last = time.Now()
		k.s.mu.Unlock()
	}()

	oldVars := env.SwapVars(sess.vars)
	defer env.SwapVars(oldVars)
	oldCtx := env.SetContext(ctx)
	defer env.SetContext(oldCtx)
	k.chdir()
	sess.out.set(out)
	sess.err.set(k.stderr)
	defer sess.out.set(nil)
	defer sess.err.set(nil)

	// the print settings of this run, and the variables (which stay)
	var restore [][2]string
	setPrint := func(n, v string) error {
		old := sess.vars.Print()[n]
		if _, err := sess.vars.SetPrint(n, v); err != nil {
			return err
		}
		restore = append(restore, [2]string{n, old})
		return nil
	}
	defer func() {
		for i := len(restore) - 1; i >= 0; i-- {
			_, _ = sess.vars.SetPrint(restore[i][0], restore[i][1])
		}
	}()
	for _, kv := range formats[format] {
		_ = setPrint(kv[0], kv[1])
	}
	if o.bools["--tuples-only"] {
		_ = setPrint("tuples_only", "on")
	}
	if o.bools["--expanded"] {
		_ = setPrint("expanded", "on")
	}
	if v, ok := o.vals["--null"]; ok {
		_ = setPrint("null", v[len(v)-1])
	}
	for _, kv := range o.vals["--pset"] {
		n, v, _ := strings.Cut(kv, "=")
		if err := setPrint(n, v); err != nil {
			return k.errorf(exitUsage, "run: --pset %s: %v", kv, err)
		}
	}
	for _, kv := range o.vals["--set"] {
		n, v, _ := strings.Cut(kv, "=")
		if err := sess.vars.Set(n, v); err != nil {
			return k.errorf(exitUsage, "run: --set %s: %v", kv, err)
		}
	}
	var savedSettings [][2]string
	setSetting := func(n, v string) {
		old, _ := sess.vars.Setting(n)
		if sess.vars.SetSetting(n, v) == nil {
			savedSettings = append(savedSettings, [2]string{n, old})
		}
	}
	defer func() {
		for i := len(savedSettings) - 1; i >= 0; i-- {
			_ = sess.vars.SetSetting(savedSettings[i][0], savedSettings[i][1])
		}
	}()
	if o.bools["--on-error-stop"] || single {
		setSetting("on_error_stop", "on")
	}
	if o.bools["--quiet"] {
		setSetting("quiet", "on")
	}

	err = sess.h.RunScript(script)
	// past the deadline even when the context's timer has not run yet (it cannot while C code,
	// SQLite, runs)
	timedOut := ctx.Err() == context.DeadlineExceeded || errors.Is(err, context.DeadlineExceeded)
	if d, ok := ctx.Deadline(); ok && !time.Now().Before(d) {
		timedOut = true
	}
	if err != nil && single {
		sess.out.set(nil)
		_ = sess.h.RunScript("ROLLBACK;")
		sess.out.set(out)
		fmt.Fprintln(k.stderr, "ROLLBACK")
	}
	switch {
	case timedOut:
		return k.errorf(exitTimeout, "timed out after %s; the statement was cancelled", timeout)
	case ctx.Err() == context.Canceled || errors.Is(err, context.Canceled):
		return k.errorf(exitCancelled, "cancelled")
	case err != nil:
		return exitFailed
	}
	return exitOK
}

// ---- list, info, close, cancel -------------------------------------------------------------

type sessionInfo struct {
	Name        string `json:"name"`
	Driver      string `json:"driver"`
	URL         string `json:"url"`
	State       string `json:"state"`
	Database    string `json:"database,omitempty"`
	Server      string `json:"server,omitempty"`
	Opened      string `json:"opened"`
	Idle        string `json:"idle"`
	IdleSeconds int    `json:"idleSeconds"`
	Requests    int    `json:"requests"`
}

func (x *session) describe() sessionInfo {
	state := "idle"
	switch {
	case x.busy:
		state = "busy"
	case x.h.InTransaction():
		state = "transaction"
	}
	idle := time.Since(x.used)
	return sessionInfo{
		Name: x.name, Driver: x.scheme, URL: x.url, State: state, Database: x.h.Database(),
		Server: strings.TrimSuffix(strings.TrimPrefix(x.info, "Connected with driver "), ""),
		Opened: x.opened.Format(time.RFC3339), Idle: idle.Round(time.Second).String(),
		IdleSeconds: int(idle.Seconds()), Requests: x.requests,
	}
}

func (k *call) list(args []string) int {
	o, err := parse(args, nil, [][]string{{"--json"}})
	if err != nil {
		return k.errorf(exitUsage, "list: %v", err)
	}
	k.s.mu.Lock()
	all := make([]sessionInfo, 0, len(k.s.sessions))
	for _, x := range k.s.sessions {
		all = append(all, x.describe())
	}
	k.s.mu.Unlock()
	sort.Slice(all, func(i, j int) bool { return all[i].Name < all[j].Name })
	if o.bools["--json"] {
		b, _ := json.MarshalIndent(all, "", "  ")
		fmt.Fprintln(k.stdout, string(b))
		return exitOK
	}
	if len(all) == 0 {
		fmt.Fprintln(k.stdout, "no sessions")
		return exitOK
	}
	rows := [][]string{{"NAME", "DRIVER", "STATE", "IDLE", "DATABASE", "URL"}}
	for _, x := range all {
		rows = append(rows, []string{x.Name, x.Driver, x.State, x.Idle, x.Database, x.URL})
	}
	table(k.stdout, rows)
	return exitOK
}

func table(w io.Writer, rows [][]string) {
	width := make([]int, len(rows[0]))
	for _, r := range rows {
		for i, c := range r {
			if len(c) > width[i] {
				width[i] = len(c)
			}
		}
	}
	for _, r := range rows {
		var b strings.Builder
		for i, c := range r {
			if i == len(r)-1 {
				b.WriteString(c)
			} else {
				b.WriteString(c + strings.Repeat(" ", width[i]-len(c)+2))
			}
		}
		fmt.Fprintln(w, strings.TrimRight(b.String(), " "))
	}
}

func (k *call) info(args []string) int {
	o, err := parse(args, nil, [][]string{{"--json"}})
	if err != nil || len(o.pos) != 1 {
		return k.errorf(exitUsage, "usage: c-sql info NAME [--json]")
	}
	k.s.mu.Lock()
	x := k.s.sessions[o.pos[0]]
	var d sessionInfo
	if x != nil {
		d = x.describe()
	}
	k.s.mu.Unlock()
	if x == nil {
		return k.errorf(exitNoSession, "no session named %s", o.pos[0])
	}
	if o.bools["--json"] {
		b, _ := json.MarshalIndent(d, "", "  ")
		fmt.Fprintln(k.stdout, string(b))
		return exitOK
	}
	table(k.stdout, [][]string{
		{"name:", d.Name}, {"driver:", d.Driver}, {"server:", d.Server}, {"url:", d.URL},
		{"database:", d.Database}, {"state:", d.State}, {"opened:", d.Opened}, {"idle:", d.Idle},
		{"requests:", strconv.Itoa(d.Requests)},
	})
	return exitOK
}

func (k *call) closeCmd(args []string) int {
	o, err := parse(args, nil, [][]string{{"--all", "-a"}})
	if err != nil || (len(o.pos) == 0 && !o.bools["--all"]) {
		return k.errorf(exitUsage, "usage: c-sql close NAME... | --all")
	}
	k.s.mu.Lock()
	names := o.pos
	if o.bools["--all"] {
		names = names[:0:0]
		for n := range k.s.sessions {
			names = append(names, n)
		}
		sort.Strings(names)
	}
	var found []*session
	code := exitOK
	for _, n := range names {
		if x := k.s.sessions[n]; x != nil {
			found = append(found, x)
			delete(k.s.sessions, n)
			if x.cancel != nil {
				x.cancel()
			}
		} else {
			fmt.Fprintf(k.stderr, "c-sql: no session named %s\n", n)
			code = exitNoSession
		}
	}
	k.s.last = time.Now()
	k.s.mu.Unlock()
	// a request that runs on the session ends first
	k.s.run.Lock()
	for _, x := range found {
		old := env.SwapVars(x.vars)
		x.close()
		env.SwapVars(old)
		fmt.Fprintf(k.stdout, "closed %s\n", x.name)
	}
	k.s.run.Unlock()
	return code
}

func (k *call) cancelCmd(args []string) int {
	if len(args) != 1 {
		return k.errorf(exitUsage, "usage: c-sql cancel NAME")
	}
	k.s.mu.Lock()
	x := k.s.sessions[args[0]]
	var busy bool
	if x != nil && x.cancel != nil {
		x.cancel()
		busy = true
	}
	k.s.mu.Unlock()
	switch {
	case x == nil:
		return k.errorf(exitNoSession, "no session named %s", args[0])
	case !busy:
		fmt.Fprintf(k.stdout, "%s: nothing runs\n", args[0])
	default:
		fmt.Fprintf(k.stdout, "%s: cancelled\n", args[0])
	}
	return exitOK
}

// ---- drivers, status, stop -----------------------------------------------------------------

func (k *call) drivers(args []string) int {
	o, err := parse(args, nil, [][]string{{"--json"}})
	if err != nil {
		return k.errorf(exitUsage, "drivers: %v", err)
	}
	type driverInfo struct {
		Name    string   `json:"name"`
		Aliases []string `json:"aliases,omitempty"`
	}
	var all []driverInfo
	for name := range drivers.Available() {
		scheme, aliases := dburl.SchemeNameAndAliases(name)
		if scheme == "" {
			scheme = name
		}
		sort.Strings(aliases)
		all = append(all, driverInfo{Name: scheme, Aliases: aliases})
	}
	sort.Slice(all, func(i, j int) bool { return all[i].Name < all[j].Name })
	if o.bools["--json"] {
		b, _ := json.MarshalIndent(all, "", "  ")
		fmt.Fprintln(k.stdout, string(b))
		return exitOK
	}
	rows := [][]string{{"SCHEME", "ALIASES"}}
	for _, d := range all {
		rows = append(rows, []string{d.Name, strings.Join(d.Aliases, ", ")})
	}
	table(k.stdout, rows)
	return exitOK
}

func (k *call) status(args []string) int {
	var m runtime.MemStats
	runtime.ReadMemStats(&m)
	k.s.mu.Lock()
	n := len(k.s.sessions)
	k.s.mu.Unlock()
	table(k.stdout, [][]string{
		{"server:", fmt.Sprintf("c-sql %s, %s", Version, text.CommandVersion)},
		{"pid:", strconv.Itoa(pid())},
		{"socket:", k.s.sock},
		{"uptime:", time.Since(k.s.started).Round(time.Second).String()},
		{"sessions:", strconv.Itoa(n)},
		{"memory:", fmt.Sprintf("%d MB in use, %d MB from the system", m.HeapInuse>>20, m.Sys>>20)},
		{"idle stop:", k.s.idle.String() + " without sessions"},
	})
	return exitOK
}

func (k *call) stop(args []string) int {
	k.s.mu.Lock()
	n := len(k.s.sessions)
	k.s.mu.Unlock()
	fmt.Fprintf(k.stdout, "stopping the server (%d sessions closed)\n", n)
	go func() {
		k.s.run.Lock()
		k.s.shutdown()
		time.Sleep(100 * time.Millisecond)
		os.Exit(0)
	}()
	return exitOK
}
