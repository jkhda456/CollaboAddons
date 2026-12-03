/*
 * c-sql: SQL databases on the command line, a line at a time, with sessions that stay connected
 * between commands — the client of the c-sql add-on. The sessions live in a server, usql run as
 * `usql --c-sql-server SOCKET`, which this starts when there is none; this program only carries
 * its command line there and the answer back (the protocol is in csql/server.go), so that each
 * command starts in milliseconds.
 *
 *   C_SQL_DIR       the server's directory (socket, log, pid; default /tmp/c-sql-UID)
 *   C_SQL_USQL      the usql to start (default: usql beside this program, then /usr/bin/usql)
 *   C_SQL_IDLE      minutes the server stays without sessions (default 10; 0: until stopped)
 *   C_SQL_START_TIMEOUT  seconds to wait for a server to start (default 600)
 *   CSQL_MEMORY_MB  the server's memory reservation (default 1536)
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define VERSION "1.0"

extern char **environ;

static const char HELP[] =
"c-sql: SQL databases on the command line, a line at a time, with sessions that stay\n"
"connected between commands (usql's drivers, meta commands and output formats).\n"
"\n"
"  c-sql open NAME DSN [options]     connect, and keep the connection as session NAME\n"
"      --password-env VAR            the password from the variable VAR (never on the line)\n"
"      --password-stdin              the password from standard input\n"
"      --user USER                   the user, when the DSN has none\n"
"      --set NAME=VALUE              a usql variable (\\set); --pset NAME=VALUE a print setting\n"
"      --replace                     replace an open session of that name\n"
"      --timeout SECONDS             give up connecting after this long\n"
"  c-sql run NAME [SQL...] [options] run statements and meta commands (\\dt, \\d T, \\l, ...)\n"
"                                    on the session; with no SQL (or -), read them from stdin\n"
"      -f, --file FILE               run the file (repeatable; - is standard input)\n"
"      -F, --format FORMAT           aligned (default), csv, tsv, json, unaligned, vertical,\n"
"                                    wrapped, markdown, html, asciidoc, latex, troff-ms\n"
"      --csv, --json, --tsv          the same as --format csv/json/tsv\n"
"      -t, --tuples-only             rows only: no header, no footer\n"
"      -x, --expanded                one line per column\n"
"      --null TEXT                   how NULL looks\n"
"      -o, --output FILE             write the results to FILE\n"
"      --timeout SECONDS             cancel the statement after this long (exit 3)\n"
"      --on-error-stop               stop at the first statement that fails\n"
"      -1, --single-transaction      run it all in one transaction (BEGIN ... COMMIT)\n"
"      -v, --set NAME=VALUE          a usql variable, for :NAME in the SQL\n"
"      -P, --pset NAME=VALUE         a print setting for this run\n"
"      -q, --quiet                   no command tags (INSERT 0 1, ...)\n"
"  c-sql list [--json]               the sessions: name, driver, state, idle time, database\n"
"  c-sql info NAME [--json]          one session in full\n"
"  c-sql cancel NAME                 cancel what runs on the session\n"
"  c-sql close NAME... | --all       disconnect\n"
"  c-sql drivers [--json]            the databases this usql reaches, by URL scheme\n"
"  c-sql status                      the server: pid, uptime, sessions, memory\n"
"  c-sql stop                        stop the server (closes every session)\n"
"  c-sql help | version\n"
"\n"
"DSNs are usql's URLs: postgres://user@host:5432/db, mysql://user@host/db,\n"
"sqlserver://user@host/instance?database=db, oracle://user@host/service, sqlite3:path.db,\n"
"clickhouse://host:9000/db, cassandra://host/keyspace, csvq:dir, ... (c-sql drivers);\n"
"a named connection of usql's config.yaml works too.\n"
"\n"
"Exit status: 0 ok, 1 a statement failed, 2 usage, 3 timed out, 4 no such session,\n"
"5 cannot connect, 130 cancelled, 70 the server failed. The guide: /usr/share/doc/c-sql/AGENTS.md\n";

static char dir[PATH_MAX], sock_path[PATH_MAX + 32];
static volatile sig_atomic_t interrupts, terminated;
static int wake[2] = {-1, -1};

static void die(int code, const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    fputs("c-sql: ", stderr);
    vfprintf(stderr, fmt, ap);
    fputc('\n', stderr);
    va_end(ap);
    exit(code);
}

static int write_all(int fd, const void *p, size_t n) {
    const char *c = p;
    while (n > 0) {
        ssize_t w = write(fd, c, n);
        if (w < 0) {
            if (errno == EINTR) continue;
            if (errno == EAGAIN) {
                struct pollfd pf = {.fd = fd, .events = POLLOUT};
                poll(&pf, 1, 1000);
                continue;
            }
            return -1;
        }
        c += w;
        n -= (size_t)w;
    }
    return 0;
}

static int read_all(int fd, void *p, size_t n) {
    char *c = p;
    while (n > 0) {
        ssize_t r = read(fd, c, n);
        if (r < 0) {
            if (errno == EINTR) continue;
            return -1;
        }
        if (r == 0) return -1;
        c += r;
        n -= (size_t)r;
    }
    return 0;
}

static int send_frame(int fd, char kind, const void *p, size_t n) {
    unsigned char head[5] = {(unsigned char)kind, (unsigned char)(n >> 24), (unsigned char)(n >> 16),
                             (unsigned char)(n >> 8), (unsigned char)n};
    if (write_all(fd, head, 5) != 0) return -1;
    return n ? write_all(fd, p, n) : 0;
}

/* ---- the request: JSON ------------------------------------------------------------------- */

struct buf { char *p; size_t n, cap; };

static void put(struct buf *b, const char *s, size_t n) {
    if (b->n + n + 1 > b->cap) {
        b->cap = (b->n + n + 1) * 2;
        b->p = realloc(b->p, b->cap);
        if (!b->p) die(70, "out of memory");
    }
    memcpy(b->p + b->n, s, n);
    b->n += n;
    b->p[b->n] = 0;
}

static void put_json_string(struct buf *b, const char *s) {
    put(b, "\"", 1);
    for (; *s; s++) {
        unsigned char c = (unsigned char)*s;
        char esc[8];
        switch (c) {
        case '"': put(b, "\\\"", 2); break;
        case '\\': put(b, "\\\\", 2); break;
        case '\n': put(b, "\\n", 2); break;
        case '\r': put(b, "\\r", 2); break;
        case '\t': put(b, "\\t", 2); break;
        default:
            if (c < 0x20) {
                snprintf(esc, sizeof esc, "\\u%04x", c);
                put(b, esc, 6);
            } else {
                put(b, (const char *)&c, 1);
            }
        }
    }
    put(b, "\"", 1);
}

/* ---- the server -------------------------------------------------------------------------- */

static int connect_server(void) {
    int s = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (s < 0) die(70, "socket: %s", strerror(errno));
    struct sockaddr_un a = {.sun_family = AF_UNIX};
    if (strlen(sock_path) >= sizeof a.sun_path) die(70, "the socket path is too long: %s", sock_path);
    strcpy(a.sun_path, sock_path);
    if (connect(s, (struct sockaddr *)&a, sizeof a) == 0) return s;
    close(s);
    return -1;
}

static pid_t server_pid(void) {
    char path[PATH_MAX + 16], text[32] = {0};
    snprintf(path, sizeof path, "%s/server.pid", dir);
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return 0;
    ssize_t n = read(fd, text, sizeof text - 1);
    close(fd);
    if (n <= 0) return 0;
    pid_t p = (pid_t)atoi(text);
    return p > 0 && kill(p, 0) == 0 ? p : 0;
}

static const char *find_usql(char *out, size_t size) {
    const char *e = getenv("C_SQL_USQL");
    if (e && *e) return e;
    char self[PATH_MAX];
    ssize_t n = readlink("/proc/self/exe", self, sizeof self - 1);
    if (n > 0) {
        self[n] = 0;
        char *slash = strrchr(self, '/');
        if (slash) {
            *slash = 0;
            snprintf(out, size, "%s/usql", self);
            if (access(out, X_OK) == 0) return out;
        }
    }
    return "/usr/bin/usql";
}

static void show_log_tail(void) {
    char path[PATH_MAX + 16];
    snprintf(path, sizeof path, "%s/server.log", dir);
    FILE *f = fopen(path, "r");
    if (!f) return;
    char *lines[12] = {0};
    char line[1024];
    int k = 0;
    while (fgets(line, sizeof line, f)) {
        free(lines[k % 12]);
        lines[k % 12] = strdup(line);
        k++;
    }
    fclose(f);
    fprintf(stderr, "c-sql: the end of %s:\n", path);
    for (int i = k > 12 ? k - 12 : 0; i < k; i++) fprintf(stderr, "  %s", lines[i % 12]);
    for (int i = 0; i < 12; i++) free(lines[i]);
}

static int start_server(void) {
    char lock_path[PATH_MAX + 16];
    snprintf(lock_path, sizeof lock_path, "%s/lock", dir);
    int lock = open(lock_path, O_RDWR | O_CREAT | O_CLOEXEC, 0600);
    if (lock < 0) die(70, "%s: %s", lock_path, strerror(errno));
    if (flock(lock, LOCK_EX) != 0) die(70, "flock: %s", strerror(errno));
    int s = connect_server(); /* started by another client meanwhile? */
    if (s >= 0) {
        close(lock);
        return s;
    }
    char usql_buf[PATH_MAX];
    const char *usql = find_usql(usql_buf, sizeof usql_buf);
    if (access(usql, X_OK) != 0) die(70, "cannot run %s (C_SQL_USQL)", usql);
    char log_path[PATH_MAX + 16];
    snprintf(log_path, sizeof log_path, "%s/server.log", dir);
    posix_spawn_file_actions_t fa;
    posix_spawn_file_actions_init(&fa);
    posix_spawn_file_actions_addopen(&fa, 0, "/dev/null", O_RDONLY, 0);
    posix_spawn_file_actions_addopen(&fa, 1, log_path, O_WRONLY | O_CREAT | O_APPEND, 0600);
    posix_spawn_file_actions_adddup2(&fa, 1, 2);
    posix_spawnattr_t at;
    posix_spawnattr_init(&at);
    sigset_t none, all;
    sigemptyset(&none);
    sigfillset(&all);
    posix_spawnattr_setsigmask(&at, &none);
    posix_spawnattr_setsigdefault(&at, &all);
    posix_spawnattr_setflags(&at, POSIX_SPAWN_SETSID | POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETSIGDEF);
    const char *idle = getenv("C_SQL_IDLE");
    char *argv[] = {(char *)usql, "--c-sql-server", sock_path, "--idle", (char *)(idle && *idle ? idle : "10"), NULL};
    pid_t pid;
    int err = posix_spawn(&pid, usql, &fa, &at, argv, environ);
    posix_spawn_file_actions_destroy(&fa);
    posix_spawnattr_destroy(&at);
    if (err != 0) die(70, "cannot start %s: %s", usql, strerror(err));
    char pid_path[PATH_MAX + 16], text[32];
    snprintf(pid_path, sizeof pid_path, "%s/server.pid", dir);
    int fd = open(pid_path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
    if (fd >= 0) {
        int n = snprintf(text, sizeof text, "%d\n", (int)pid);
        (void)!write(fd, text, (size_t)n);
        close(fd);
    }
    const char *t = getenv("C_SQL_START_TIMEOUT");
    double limit = t && *t ? atof(t) : 600;
    struct timespec t0, now;
    clock_gettime(CLOCK_MONOTONIC, &t0);
    int told = 0;
    for (;;) {
        s = connect_server();
        if (s >= 0) break;
        int status;
        if (waitpid(pid, &status, WNOHANG) == pid) {
            show_log_tail();
            die(70, "the server (%s) ended before it listened", usql);
        }
        clock_gettime(CLOCK_MONOTONIC, &now);
        double el = (double)(now.tv_sec - t0.tv_sec) + (double)(now.tv_nsec - t0.tv_nsec) / 1e9;
        if (el > 3 && !told) {
            fprintf(stderr, "c-sql: starting the server (its first start in a machine compiles it: up to a few minutes)\n");
            told = 1;
        }
        if (el > limit) die(70, "the server did not start in %.0f s (C_SQL_START_TIMEOUT; log: %s)", limit, log_path);
        if (interrupts) die(130, "interrupted while the server starts (it goes on starting)");
        usleep(100000);
    }
    close(lock);
    return s;
}

/* ---- main -------------------------------------------------------------------------------- */

/* Ctrl-C cancels the request (a second one leaves); SIGTERM and SIGHUP (timeout, a closed
 * terminal) cancel it and leave at once */
static void on_signal(int sig) {
    if (sig == SIGINT) interrupts++;
    else terminated = sig;
    if (wake[1] >= 0) (void)!write(wake[1], "x", 1);
}

static void send_stdin(int s) {
    char b[65536];
    for (;;) {
        ssize_t n = read(0, b, sizeof b);
        if (n < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if (n == 0) break;
        if (send_frame(s, 'i', b, (size_t)n) != 0) return;
    }
    send_frame(s, 'j', NULL, 0);
}

int main(int argc, char **argv) {
    if (argc < 2 || !strcmp(argv[1], "help") || !strcmp(argv[1], "--help") || !strcmp(argv[1], "-h")) {
        fputs(HELP, stdout);
        return argc < 2 ? 2 : 0;
    }
    if (!strcmp(argv[1], "version") || !strcmp(argv[1], "--version")) {
        printf("c-sql %s\n", VERSION);
        return 0;
    }
    const char *d = getenv("C_SQL_DIR");
    if (d && *d) snprintf(dir, sizeof dir, "%s", d);
    else snprintf(dir, sizeof dir, "/tmp/c-sql-%d", (int)getuid());
    if (mkdir(dir, 0700) != 0 && errno != EEXIST) die(70, "%s: %s", dir, strerror(errno));
    snprintf(sock_path, sizeof sock_path, "%s/server.sock", dir);

    const char *cmd = argv[1];
    int s = connect_server();
    if (s < 0) {
        /* without a server, these need none */
        if (!strcmp(cmd, "list") || !strcmp(cmd, "ls")) {
            int json = argc > 2 && !strcmp(argv[2], "--json");
            puts(json ? "[]" : "no sessions");
            return 0;
        }
        if (!strcmp(cmd, "status")) { puts("no server running"); return 0; }
        if (!strcmp(cmd, "stop")) { puts("no server running"); return 0; }
        if (!strcmp(cmd, "close") && argc > 2 && !strcmp(argv[2], "--all")) return 0;
        if (!strcmp(cmd, "run") || !strcmp(cmd, "exec") || !strcmp(cmd, "sql") || !strcmp(cmd, "info") ||
            !strcmp(cmd, "close") || !strcmp(cmd, "cancel")) {
            die(4, "no session named %s (no server runs: c-sql open %s DSN)", argc > 2 ? argv[2] : "?", argc > 2 ? argv[2] : "NAME");
        }
        s = start_server();
    }
    /* `cancel` also signals the server: SQLite runs inside it and keeps it from reading */
    if (!strcmp(cmd, "cancel")) {
        pid_t p = server_pid();
        if (p > 0) kill(p, SIGUSR1);
    }

    struct buf req = {0};
    put(&req, "{\"args\":[", 9);
    for (int i = 1; i < argc; i++) {
        if (i > 1) put(&req, ",", 1);
        put_json_string(&req, argv[i]);
    }
    put(&req, "],\"cwd\":", 8);
    char cwd[PATH_MAX];
    put_json_string(&req, getcwd(cwd, sizeof cwd) ? cwd : "/");
    put(&req, "}", 1);
    if (send_frame(s, 'q', req.p, req.n) != 0) die(70, "the server went away (log: %s/server.log)", dir);
    free(req.p);

    if (pipe2(wake, O_CLOEXEC | O_NONBLOCK) != 0) die(70, "pipe: %s", strerror(errno));
    struct sigaction sa = {.sa_handler = on_signal};
    sigaction(SIGINT, &sa, NULL);
    sigaction(SIGTERM, &sa, NULL);
    sigaction(SIGHUP, &sa, NULL);
    signal(SIGPIPE, SIG_IGN);

    int sent_cancel = 0;
    char *payload = NULL;
    size_t cap = 0;
    for (;;) {
        struct pollfd pf[2] = {{.fd = s, .events = POLLIN}, {.fd = wake[0], .events = POLLIN}};
        if (poll(pf, 2, -1) < 0 && errno != EINTR) die(70, "poll: %s", strerror(errno));
        if (terminated) {
            send_frame(s, 'c', NULL, 0);
            pid_t p = server_pid();
            if (p > 0) kill(p, SIGUSR1);
            fprintf(stderr, "c-sql: terminated (the request was cancelled)\n");
            return 128 + terminated;
        }
        if (interrupts > sent_cancel) {
            char x[16];
            while (read(wake[0], x, sizeof x) > 0) {}
            if (sent_cancel >= 1) die(130, "interrupted");
            send_frame(s, 'c', NULL, 0);
            pid_t p = server_pid();
            if (p > 0) kill(p, SIGUSR1);
            sent_cancel = (int)interrupts;
            continue;
        }
        if (!(pf[0].revents & (POLLIN | POLLHUP | POLLERR))) continue;
        unsigned char head[5];
        if (read_all(s, head, 5) != 0) die(70, "the server went away (log: %s/server.log)", dir);
        size_t n = (size_t)head[1] << 24 | (size_t)head[2] << 16 | (size_t)head[3] << 8 | head[4];
        if (n + 1 > cap) {
            cap = n + 1;
            payload = realloc(payload, cap);
            if (!payload) die(70, "out of memory");
        }
        if (n && read_all(s, payload, n) != 0) die(70, "the server went away (log: %s/server.log)", dir);
        payload[n] = 0;
        switch (head[0]) {
        case 'o': write_all(1, payload, n); break;
        case 'e': write_all(2, payload, n); break;
        case 'I': send_stdin(s); break;
        case 'G': {
            const char *v = getenv(payload);
            if (v) send_frame(s, 'v', v, strlen(v));
            else send_frame(s, 'u', NULL, 0);
            break;
        }
        case 'x': return atoi(payload);
        default: break;
        }
    }
}
