/*
 * The entry of usql in the guest: a Go program for wasip1, translated to C by w2c2 (usql.c,
 * usql.h, and the functions in the other files of build/c). Before Go's _start runs:
 *
 *  - the program's memory is reserved in one piece with sbrk (fresh WebAssembly memory, so
 *    zeroed and not yet backed by the host), as large as CSQL_MEMORY_MB says (default 1536);
 *    Go's memory.grow then only moves its end. The memory never moves, so the C code may keep
 *    pointers into it.
 *  - Go's data (101 MB, its data segments laid out as they are in memory) is inflated into it
 *    from the zlib stream data.c holds (16 MB) — the data segments are not in usql.c.
 *  - SIGPIPE is ignored and SIGUSR1 sets csql_interrupted (sqlite.c);
 *  - fds 0-2 are made to exist, "/" is opened as the one preopened directory, and PWD is set
 *    to the working directory, which Go's os package takes as its own.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <zlib.h>

#include "csql.h"
#include "usql.h"

/* data.c (tools/godata.py) */
extern const unsigned char csql_data_z[];
extern const unsigned int csql_data_z_size, csql_data_base, csql_data_size;

wasmMemory *csql_memory;
static m4_usqlInstance instance;
volatile sig_atomic_t csql_interrupted;

static void on_sigusr1(int sig) {
    (void)sig;
    csql_interrupted = 1;
}

static void die(const char *what) NORETURN;
static void die(const char *what) {
    char buf[256];
    int n = snprintf(buf, sizeof buf, "usql: %s\n", what);
    if (n > 0) (void)!write(2, buf, (size_t)n);
    _exit(70);
}

void trap(Trap t) {
    char buf[128];
    snprintf(buf, sizeof buf, "WebAssembly trap: %s", trapDescription(t));
    die(buf);
}

void csql_exit(int code) {
    exit(code);
}

static wasmMemory memory;

wasmMemory *wasmMemoryAllocate(const U32 initialPages, const U32 maxPages, const bool shared) {
    (void)shared;
    if (csql_memory) die("a second memory");
    unsigned long mb = 1536;
    const char *s = getenv("CSQL_MEMORY_MB");
    if (s && *s) mb = strtoul(s, NULL, 10);
    U64 pages = (U64)mb * 16;
    if (pages > maxPages) pages = maxPages;
    if (pages < initialPages + 16) pages = initialPages + 16;
    uintptr_t brk0 = (uintptr_t)sbrk(0);
    uintptr_t pad = (16 - (brk0 & 15)) & 15;
    U64 bytes = pages * WASM_PAGE_SIZE + pad;
    if (bytes > 0xF0000000u) die("CSQL_MEMORY_MB is larger than the guest's address space");
    void *p = sbrk((intptr_t)bytes);
    if (p == (void *)-1) {
        char buf[160];
        snprintf(buf, sizeof buf, "cannot reserve %lu MB of memory (CSQL_MEMORY_MB)", mb);
        die(buf);
    }
    memory.data = (U8 *)p + pad;
    memory.pages = initialPages;
    memory.size = (U64)initialPages * WASM_PAGE_SIZE;
    memory.maxPages = (U32)pages;
    csql_memory = &memory;
    return &memory;
}

U32 wasmMemoryGrow(wasmMemory *m, const U32 delta) {
    U32 old = m->pages;
    if ((U64)old + delta > m->maxPages) return (U32)-1;
    m->pages = old + delta;
    m->size = (U64)m->pages * WASM_PAGE_SIZE;
    return old;
}

void wasmMemoryFree(wasmMemory *m) { (void)m; }

static void inflate_data(void) {
    if ((U64)csql_data_base + csql_data_size > memory.size) die("Go's data does not fit its memory");
    z_stream z;
    memset(&z, 0, sizeof z);
    if (inflateInit(&z) != Z_OK) die("inflateInit");
    z.next_in = (Bytef *)csql_data_z;
    z.avail_in = csql_data_z_size;
    z.next_out = memory.data + csql_data_base;
    z.avail_out = csql_data_size;
    int r = inflate(&z, Z_FINISH);
    if (r != Z_STREAM_END || z.avail_out != 0) die("Go's data does not inflate");
    inflateEnd(&z);
}

static void *resolve(WasmName module, WasmName name) {
    (void)module; (void)name;
    return NULL;
}

int main(int argc, char **argv, char **envp) {
    /* Go for wasip1 has no signals: a write to a closed socket or pipe must fail with EPIPE
     * rather than end the process (the c-sql server outlives its clients), and SIGUSR1 asks
     * SQLite to stop (sqlite.c), whether or not a database is open */
    signal(SIGPIPE, SIG_IGN);
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_handler = on_sigusr1;
    sigaction(SIGUSR1, &sa, NULL);
    /* fds 0-2 exist, so that "/" does not become one of them */
    for (int fd = 0; fd < 3; fd++)
        if (fcntl(fd, F_GETFD) < 0) open("/dev/null", fd == 0 ? O_RDONLY : O_WRONLY);
    csql_preopen_fd = open("/", O_RDONLY | O_DIRECTORY | O_CLOEXEC);
    if (csql_preopen_fd < 0) die("cannot open /");

    /* PWD is the working directory, for Go */
    char cwd[4096];
    if (getcwd(cwd, sizeof cwd)) {
        setenv("PWD", cwd, 1);
    }
    extern char **environ;
    (void)envp;
    csql_argc = argc;
    csql_argv = argv;
    csql_envp = environ;

    m4_usqlInstantiate(&instance, resolve);
    inflate_data();
    m4_usqlExport6_X5Fstart(&instance);
    return 0;
}
