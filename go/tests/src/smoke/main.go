// The port's system calls, in one program (tests/guest.sh runs it): files, permissions, the
// working directory, processes, pipes, signals, timers, sockets. Each line is "what: result".
package main

import (
	"bufio"
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"net"
	"net/http"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"syscall"
	"time"
)

func main() {
	if len(os.Args) > 1 && os.Args[1] == "child" {
		child(os.Args[2:])
		return
	}
	fmt.Println("platform:", runtime.GOOS, runtime.GOARCH, runtime.Version())
	fmt.Println("cpus > 0:", runtime.NumCPU() > 0, "gomaxprocs:", runtime.GOMAXPROCS(0))
	exe, err := os.Executable()
	fmt.Println("executable:", filepath.Base(exe), err)
	files()
	processes()
	pipes()
	timers()
	signals()
	sockets()
}

func files() {
	dir, err := os.MkdirTemp("", "smoke")
	must(err)
	defer os.RemoveAll(dir)
	f := filepath.Join(dir, "a.txt")
	must(os.WriteFile(f, []byte("hello"), 0o640))
	fi, _ := os.Stat(f)
	fmt.Println("mode:", fi.Mode())
	must(os.Chmod(f, 0o755))
	fi, _ = os.Stat(f)
	fmt.Println("chmod:", fi.Mode())
	old := syscall.Umask(0o077)
	must(os.WriteFile(filepath.Join(dir, "u"), nil, 0o666))
	syscall.Umask(old)
	fi, _ = os.Stat(filepath.Join(dir, "u"))
	fmt.Println("umask:", fi.Mode())
	must(os.Symlink("a.txt", filepath.Join(dir, "l")))
	t, _ := os.Readlink(filepath.Join(dir, "l"))
	li, _ := os.Lstat(filepath.Join(dir, "l"))
	fmt.Println("symlink:", t, li.Mode()&fs.ModeSymlink != 0)
	must(os.Link(f, filepath.Join(dir, "h")))
	st, _ := os.Stat(f)
	fmt.Println("nlink:", st.Sys().(*syscall.Stat_t).Nlink)
	must(os.Rename(filepath.Join(dir, "h"), filepath.Join(dir, "h2")))
	mt := time.Date(2020, 1, 2, 3, 4, 5, 0, time.UTC)
	must(os.Chtimes(f, mt, mt))
	fi, _ = os.Stat(f)
	fmt.Println("mtime:", fi.ModTime().UTC().Format(time.RFC3339))
	must(os.Truncate(f, 2))
	b, _ := os.ReadFile(f)
	fmt.Printf("truncate: %q\n", b)
	h, _ := os.OpenFile(f, os.O_RDWR|os.O_APPEND, 0)
	h.WriteString("XY")
	h.Seek(0, io.SeekStart)
	b, _ = io.ReadAll(h)
	h.Close()
	fmt.Printf("append: %q\n", b)
	must(os.MkdirAll(filepath.Join(dir, "d/e"), 0o755))
	_, err = os.Stat(filepath.Join(dir, "nope"))
	fmt.Println("not exist:", errors.Is(err, fs.ErrNotExist))
	err = os.Mkdir(filepath.Join(dir, "d"), 0o755)
	fmt.Println("exist:", errors.Is(err, fs.ErrExist))
	ents, _ := os.ReadDir(dir)
	var names []string
	for _, e := range ents {
		names = append(names, e.Name()+map[bool]string{true: "/", false: ""}[e.IsDir()])
	}
	fmt.Println("readdir:", strings.Join(names, " "))
	var walked []string
	filepath.WalkDir(dir, func(p string, d fs.DirEntry, err error) error {
		r, _ := filepath.Rel(dir, p)
		walked = append(walked, r)
		return nil
	})
	fmt.Println("walk:", strings.Join(walked, " "))
	must(os.Chdir(filepath.Join(dir, "d")))
	wd, _ := os.Getwd()
	fmt.Println("chdir:", strings.TrimPrefix(wd, dir))
	b, err = os.ReadFile("../a.txt")
	fmt.Printf("relative: %q %v\n", b, err)
	d, _ := os.Open("e")
	must(d.Chdir())
	d.Close()
	wd, _ = os.Getwd()
	fmt.Println("fchdir:", strings.TrimPrefix(wd, dir))
	root, err := os.OpenRoot(dir)
	must(err)
	_, err = root.Open("../../etc/passwd")
	fmt.Println("root escape refused:", err != nil)
	root.Close()
	must(os.Chdir("/"))
	_, err = os.ReadFile("/etc/shadow-nope")
	var pe *fs.PathError
	fmt.Println("path error:", errors.As(err, &pe), pe.Err == syscall.ENOENT, err)
}

func processes() {
	out, err := exec.Command("sh", "-c", "echo out; echo err >&2; exit 3").CombinedOutput()
	var ee *exec.ExitError
	fmt.Printf("exec: %q exit %v %v\n", out, errors.As(err, &ee) && ee.ExitCode() == 3, err)
	p, err := exec.LookPath("sh")
	fmt.Println("lookpath:", p != "", err)
	cmd := exec.Command("cat")
	cmd.Stdin = strings.NewReader("in\n")
	var buf bytes.Buffer
	cmd.Stdout = &buf
	err = cmd.Run()
	fmt.Printf("stdin: %q %v\n", buf.String(), err)
	cmd = exec.Command("sh", "-c", "pwd; echo $FOO")
	cmd.Dir = "/tmp"
	cmd.Env = []string{"FOO=bar", "PATH=/usr/bin:/bin"}
	out, err = cmd.Output()
	fmt.Printf("dir env: %q %v\n", out, err)
	err = exec.Command("/nonexistent").Run()
	fmt.Println("missing:", errors.Is(err, fs.ErrNotExist), err)
	self, _ := os.Executable()
	r, w, _ := os.Pipe()
	cmd = exec.Command(self, "child", "extrafile")
	cmd.ExtraFiles = []*os.File{w}
	must(cmd.Start())
	w.Close()
	b, _ := io.ReadAll(r)
	cmd.Wait()
	fmt.Printf("extra file: %q\n", b)
	cmd = exec.Command(self, "child", "signal")
	cmd.Stdout = &buf
	buf.Reset()
	must(cmd.Start())
	time.Sleep(300 * time.Millisecond)
	cmd.Process.Signal(syscall.SIGTERM)
	err = cmd.Wait()
	fmt.Printf("child signal: %q %v\n", strings.TrimSpace(buf.String()), err)
	cmd = exec.Command("sleep", "10")
	must(cmd.Start())
	cmd.Process.Kill()
	err = cmd.Wait()
	ws := cmd.ProcessState.Sys().(syscall.WaitStatus)
	fmt.Println("killed:", ws.Signaled(), ws.Signal(), err)
	ctx, cancel := context.WithTimeout(context.Background(), 200*time.Millisecond)
	err = exec.CommandContext(ctx, "sleep", "10").Run()
	cancel()
	fmt.Println("context:", err)
	cmd = exec.Command("sleep", "10")
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	must(cmd.Start())
	pgid, err := syscall.Getpgid(cmd.Process.Pid)
	fmt.Println("setpgid:", pgid == cmd.Process.Pid, pgid != syscall.Getpid(), err)
	cmd.Process.Kill()
	cmd.Wait()
}

func child(args []string) {
	switch args[0] {
	case "extrafile":
		f := os.NewFile(3, "extra")
		fmt.Fprint(f, "via fd 3")
	case "tz":
		fmt.Print(time.Date(2020, 1, 2, 3, 4, 5, 0, time.UTC).Local().Format("15:04 MST"))
	case "signal":
		c := make(chan os.Signal, 1)
		signal.Notify(c, syscall.SIGTERM)
		s := <-c
		fmt.Println("child got", s)
		os.Exit(7)
	}
}

func pipes() {
	r, w, err := os.Pipe()
	must(err)
	go func() {
		bw := bufio.NewWriter(w)
		for i := 0; i < 100000; i++ {
			fmt.Fprintf(bw, "line %d\n", i)
		}
		bw.Flush()
		w.Close()
	}()
	n := 0
	sc := bufio.NewScanner(r)
	for sc.Scan() {
		n++
	}
	fmt.Println("pipe lines:", n)
	r.SetReadDeadline(time.Now())
	r2, w2, _ := os.Pipe()
	r2.SetReadDeadline(time.Now().Add(50 * time.Millisecond))
	_, err = r2.Read(make([]byte, 1))
	fmt.Println("pipe deadline:", errors.Is(err, os.ErrDeadlineExceeded))
	w2.Close()
	r2.Close()
}

func timers() {
	start := time.Now()
	var wg sync.WaitGroup
	for i := 0; i < 100; i++ {
		wg.Add(1)
		go func() { defer wg.Done(); time.Sleep(100 * time.Millisecond) }()
	}
	wg.Wait()
	el := time.Since(start)
	fmt.Println("100 sleeps of 100ms in parallel:", el >= 100*time.Millisecond && el < 2*time.Second)
	tk := time.NewTicker(10 * time.Millisecond)
	for i := 0; i < 5; i++ {
		<-tk.C
	}
	tk.Stop()
	fmt.Println("ticker: ok")
	// the tz database: the system's, else Go's own ($GOROOT/lib/time/zoneinfo.zip)
	loc, err := time.LoadLocation("Asia/Seoul")
	if err == nil {
		fmt.Println("zone:", time.Date(2020, 1, 2, 3, 4, 5, 0, time.UTC).In(loc).Format(time.RFC3339))
	} else {
		fmt.Println("zone:", err)
	}
	// the local zone from TZ, as on Linux
	var zones []string
	for _, tz := range []string{"America/New_York", "UTC", ""} {
		exe, _ := os.Executable()
		cmd := exec.Command(exe, "child", "tz")
		cmd.Env = append(os.Environ(), "TZ="+tz)
		out, err := cmd.Output()
		zones = append(zones, fmt.Sprintf("%q %v", out, err))
	}
	fmt.Println("TZ:", strings.Join(zones, ", "))
}

func signals() {
	c := make(chan os.Signal, 1)
	signal.Notify(c, syscall.SIGUSR1, syscall.SIGHUP)
	syscall.Kill(os.Getpid(), syscall.SIGUSR1)
	fmt.Println("self signal:", <-c)
	go exec.Command("sh", "-c", fmt.Sprintf("sleep 0.2; kill -HUP %d", os.Getpid())).Run()
	select {
	case s := <-c:
		fmt.Println("signal from another process:", s)
	case <-time.After(10 * time.Second):
		fmt.Println("signal from another process: none")
	}
	signal.Stop(c)
	signal.Ignore(syscall.SIGUSR2)
	syscall.Kill(os.Getpid(), syscall.SIGUSR2)
	time.Sleep(50 * time.Millisecond)
	fmt.Println("ignored signal: still here")
	signal.Reset(syscall.SIGUSR2)
}

func sockets() {
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	must(err)
	srv := &http.Server{Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		fmt.Fprintf(w, "%s %s", r.Method, r.URL.Path)
	})}
	go srv.Serve(ln)
	resp, err := http.Post("http://"+ln.Addr().String()+"/x", "text/plain", strings.NewReader("body"))
	if err == nil {
		b, _ := io.ReadAll(resp.Body)
		resp.Body.Close()
		fmt.Printf("http: %d %q\n", resp.StatusCode, b)
	} else {
		fmt.Println("http:", err)
	}
	srv.Close()
	_, err = net.DialTimeout("tcp", ln.Addr().String(), time.Second)
	fmt.Println("refused after close:", err != nil)

	uc, err := net.ListenPacket("udp", "127.0.0.1:0")
	must(err)
	cc, _ := net.Dial("udp", uc.LocalAddr().String())
	cc.Write([]byte("ping"))
	buf := make([]byte, 16)
	uc.SetReadDeadline(time.Now().Add(2 * time.Second))
	n, from, err := uc.ReadFrom(buf)
	if err == nil {
		uc.WriteTo([]byte("pong"), from)
		cc.SetReadDeadline(time.Now().Add(2 * time.Second))
		m, _ := cc.Read(buf[8:])
		fmt.Printf("udp: %q %q\n", buf[:n], buf[8:8+m])
	} else {
		fmt.Println("udp:", err)
	}
	uc.Close()
	cc.Close()

	sock := filepath.Join(os.TempDir(), fmt.Sprintf("smoke-%d.sock", os.Getpid()))
	ul, err := net.Listen("unix", sock)
	must(err)
	go func() {
		c, err := ul.Accept()
		if err == nil {
			io.Copy(c, c)
			c.Close()
		}
	}()
	c, err := net.Dial("unix", sock)
	must(err)
	c.Write([]byte("echo"))
	io.ReadFull(c, buf[:4])
	fmt.Printf("unix: %q\n", buf[:4])
	c.Close()
	ul.Close()
	_, err = os.Stat(sock)
	fmt.Println("unix socket removed:", errors.Is(err, fs.ErrNotExist))

	c1, err := net.DialTimeout("tcp", "127.0.0.1:1", time.Second)
	fmt.Println("connection refused:", c1 == nil && errors.Is(err, syscall.ECONNREFUSED))
	addrs, err := net.LookupHost("localhost")
	fmt.Println("localhost:", len(addrs) > 0, err)
}

func must(err error) {
	if err != nil {
		fmt.Println("error:", err)
		os.Exit(1)
	}
}
