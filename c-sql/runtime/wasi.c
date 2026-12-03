/*
 * WASI preview 1 on Linux, for a Go program (GOOS=wasip1) that w2c2 has translated to C and
 * that runs as an ordinary program of the guest (wasm32 Linux, musl): the c-sql add-on's usql.
 *
 * The program's file descriptors are the process's own: fd N of the program is fd N here, so
 * what the program opens, the C code beside it (sqlite.c) and the kernel see alike. One
 * directory is preopened, "/", which Go resolves every path against (its working directory is
 * $PWD, which main.c sets). Errors are WASI's numbers (wasi_errno), as Go's syscall package
 * has them.
 *
 * Two things differ from a plain passthrough:
 *  - fds 0-2 are shared with the shell that started the program, so the O_NONBLOCK that Go
 *    sets on them at start is kept here (vnonblock) instead of on the open file description,
 *    which would make the shell's next read fail with EAGAIN after the program exits. A read
 *    or write on them first polls, and answers EAGAIN when it would block.
 *  - the "collabo" module adds sockets (sock_open, sock_bind, sock_connect, sock_listen,
 *    sock_getopt, sock_setopt, sock_name), which Go's net package uses through
 *    syscall/net_collabo_wasip1.go (patches/go). Addresses are struct sockaddr bytes.
 *
 * Function names are w2c2's for the imports: i<len>_<module><len>_<name>, '_' as X5F.
 */
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/random.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/uio.h>
#include <time.h>
#include <unistd.h>

#include "csql.h"

/* ---- WASI's numbers ---------------------------------------------------------------------- */

enum {
    W_SUCCESS = 0, W_2BIG = 1, W_ACCES = 2, W_ADDRINUSE = 3, W_ADDRNOTAVAIL = 4,
    W_AFNOSUPPORT = 5, W_AGAIN = 6, W_ALREADY = 7, W_BADF = 8, W_BADMSG = 9, W_BUSY = 10,
    W_CANCELED = 11, W_CHILD = 12, W_CONNABORTED = 13, W_CONNREFUSED = 14, W_CONNRESET = 15,
    W_DEADLK = 16, W_DESTADDRREQ = 17, W_DOM = 18, W_DQUOT = 19, W_EXIST = 20, W_FAULT = 21,
    W_FBIG = 22, W_HOSTUNREACH = 23, W_IDRM = 24, W_ILSEQ = 25, W_INPROGRESS = 26, W_INTR = 27,
    W_INVAL = 28, W_IO = 29, W_ISCONN = 30, W_ISDIR = 31, W_LOOP = 32, W_MFILE = 33,
    W_MLINK = 34, W_MSGSIZE = 35, W_MULTIHOP = 36, W_NAMETOOLONG = 37, W_NETDOWN = 38,
    W_NETRESET = 39, W_NETUNREACH = 40, W_NFILE = 41, W_NOBUFS = 42, W_NODEV = 43,
    W_NOENT = 44, W_NOEXEC = 45, W_NOLCK = 46, W_NOLINK = 47, W_NOMEM = 48, W_NOMSG = 49,
    W_NOPROTOOPT = 50, W_NOSPC = 51, W_NOSYS = 52, W_NOTCONN = 53, W_NOTDIR = 54,
    W_NOTEMPTY = 55, W_NOTRECOVERABLE = 56, W_NOTSOCK = 57, W_NOTSUP = 58, W_NOTTY = 59,
    W_NXIO = 60, W_OVERFLOW = 61, W_OWNERDEAD = 62, W_PERM = 63, W_PIPE = 64, W_PROTO = 65,
    W_PROTONOSUPPORT = 66, W_PROTOTYPE = 67, W_RANGE = 68, W_ROFS = 69, W_SPIPE = 70,
    W_SRCH = 71, W_STALE = 72, W_TIMEDOUT = 73, W_TXTBSY = 74, W_XDEV = 75,
};

U32 wasi_errno(int e) {
    switch (e) {
    case 0: return W_SUCCESS;
    case E2BIG: return W_2BIG;
    case EACCES: return W_ACCES;
    case EADDRINUSE: return W_ADDRINUSE;
    case EADDRNOTAVAIL: return W_ADDRNOTAVAIL;
    case EAFNOSUPPORT: return W_AFNOSUPPORT;
    case EAGAIN: return W_AGAIN;
    case EALREADY: return W_ALREADY;
    case EBADF: return W_BADF;
    case EBADMSG: return W_BADMSG;
    case EBUSY: return W_BUSY;
    case ECANCELED: return W_CANCELED;
    case ECHILD: return W_CHILD;
    case ECONNABORTED: return W_CONNABORTED;
    case ECONNREFUSED: return W_CONNREFUSED;
    case ECONNRESET: return W_CONNRESET;
    case EDEADLK: return W_DEADLK;
    case EDESTADDRREQ: return W_DESTADDRREQ;
    case EDOM: return W_DOM;
    case EDQUOT: return W_DQUOT;
    case EEXIST: return W_EXIST;
    case EFAULT: return W_FAULT;
    case EFBIG: return W_FBIG;
    case EHOSTUNREACH: return W_HOSTUNREACH;
    case EHOSTDOWN: return W_HOSTUNREACH;
    case EIDRM: return W_IDRM;
    case EILSEQ: return W_ILSEQ;
    case EINPROGRESS: return W_INPROGRESS;
    case EINTR: return W_INTR;
    case EINVAL: return W_INVAL;
    case EIO: return W_IO;
    case EISCONN: return W_ISCONN;
    case EISDIR: return W_ISDIR;
    case ELOOP: return W_LOOP;
    case EMFILE: return W_MFILE;
    case EMLINK: return W_MLINK;
    case EMSGSIZE: return W_MSGSIZE;
    case EMULTIHOP: return W_MULTIHOP;
    case ENAMETOOLONG: return W_NAMETOOLONG;
    case ENETDOWN: return W_NETDOWN;
    case ENETRESET: return W_NETRESET;
    case ENETUNREACH: return W_NETUNREACH;
    case ENFILE: return W_NFILE;
    case ENOBUFS: return W_NOBUFS;
    case ENODEV: return W_NODEV;
    case ENOENT: return W_NOENT;
    case ENOEXEC: return W_NOEXEC;
    case ENOLCK: return W_NOLCK;
    case ENOLINK: return W_NOLINK;
    case ENOMEM: return W_NOMEM;
    case ENOMSG: return W_NOMSG;
    case ENOPROTOOPT: return W_NOPROTOOPT;
    case ENOSPC: return W_NOSPC;
    case ENOSYS: return W_NOSYS;
    case ENOTCONN: return W_NOTCONN;
    case ENOTDIR: return W_NOTDIR;
    case ENOTEMPTY: return W_NOTEMPTY;
    case ENOTRECOVERABLE: return W_NOTRECOVERABLE;
    case ENOTSOCK: return W_NOTSOCK;
    case EOPNOTSUPP: return W_NOTSUP;
    case ENOTTY: return W_NOTTY;
    case ENXIO: return W_NXIO;
    case EOVERFLOW: return W_OVERFLOW;
    case EOWNERDEAD: return W_OWNERDEAD;
    case EPERM: return W_PERM;
    case EPIPE: return W_PIPE;
    case EPROTO: return W_PROTO;
    case EPROTONOSUPPORT: return W_PROTONOSUPPORT;
    case EPROTOTYPE: return W_PROTOTYPE;
    case ERANGE: return W_RANGE;
    case EROFS: return W_ROFS;
    case ESPIPE: return W_SPIPE;
    case ESRCH: return W_SRCH;
    case ESTALE: return W_STALE;
    case ETIMEDOUT: return W_TIMEDOUT;
    case ETXTBSY: return W_TXTBSY;
    case EXDEV: return W_XDEV;
    default: return W_IO;
    }
}

#define FAIL() return wasi_errno(errno)

/* ---- the program's memory ---------------------------------------------------------------- */

/* Bounds: every pointer the program hands over is checked against its memory's size. */
static int in_mem(U32 addr, U32 len) {
    U64 end = (U64)addr + len;
    return end <= csql_memory->size;
}
#define CHECK(a, n) do { if (!in_mem((a), (n))) return W_FAULT; } while (0)
#define PTR(a) ((void*)(csql_memory->data + (U32)(a)))

static void put_u8(U32 a, U8 v) { csql_memory->data[a] = v; }
static void put_u16(U32 a, uint16_t v) { memcpy(PTR(a), &v, 2); }
static void put_u32(U32 a, U32 v) { memcpy(PTR(a), &v, 4); }
static void put_u64(U32 a, U64 v) { memcpy(PTR(a), &v, 8); }
static U32 get_u32(U32 a) { U32 v; memcpy(&v, PTR(a), 4); return v; }
static U64 get_u64(U32 a) { U64 v; memcpy(&v, PTR(a), 8); return v; }
static uint16_t get_u16(U32 a) { uint16_t v; memcpy(&v, PTR(a), 2); return v; }

/* A path from the program, NUL-terminated in buf (PATH_MAX). */
static U32 get_path(U32 addr, U32 len, char *buf) {
    CHECK(addr, len);
    if (len >= PATH_MAX) return W_NAMETOOLONG;
    memcpy(buf, PTR(addr), len);
    buf[len] = 0;
    if (memchr(buf, 0, len)) return W_INVAL;
    /* Go hands "" for the preopen itself; the kernel wants "." */
    if (len == 0) strcpy(buf, ".");
    return 0;
}

/* An iovec list from the program as host iovecs (at most IOV_MAX). */
static U32 get_iovs(U32 iovs, U32 n, struct iovec *out, int *count) {
    if (n > 64) n = 64;
    CHECK(iovs, n * 8);
    for (U32 i = 0; i < n; i++) {
        U32 base = get_u32(iovs + i * 8), len = get_u32(iovs + i * 8 + 4);
        CHECK(base, len);
        out[i].iov_base = PTR(base);
        out[i].iov_len = len;
    }
    *count = (int)n;
    return 0;
}

/* ---- arguments and environment ----------------------------------------------------------- */

int csql_argc;
char **csql_argv;
char **csql_envp;

static U32 strings_sizes(char **list, int n, U32 out_count, U32 out_size) {
    CHECK(out_count, 4);
    CHECK(out_size, 4);
    U32 size = 0;
    for (int i = 0; i < n; i++) size += (U32)strlen(list[i]) + 1;
    put_u32(out_count, (U32)n);
    put_u32(out_size, size);
    return 0;
}

static U32 strings_get(char **list, int n, U32 ptrs, U32 buf) {
    CHECK(ptrs, (U32)n * 4);
    for (int i = 0; i < n; i++) {
        U32 len = (U32)strlen(list[i]) + 1;
        CHECK(buf, len);
        memcpy(PTR(buf), list[i], len);
        put_u32(ptrs + (U32)i * 4, buf);
        buf += len;
    }
    return 0;
}

static int env_count(void) { int n = 0; while (csql_envp[n]) n++; return n; }

U32 i22_wasiX5FsnapshotX5Fpreview114_argsX5FsizesX5Fget(wasmModuleInstance *m, U32 count, U32 size) {
    (void)m; return strings_sizes(csql_argv, csql_argc, count, size);
}
U32 i22_wasiX5FsnapshotX5Fpreview18_argsX5Fget(wasmModuleInstance *m, U32 ptrs, U32 buf) {
    (void)m; return strings_get(csql_argv, csql_argc, ptrs, buf);
}
U32 i22_wasiX5FsnapshotX5Fpreview117_environX5FsizesX5Fget(wasmModuleInstance *m, U32 count, U32 size) {
    (void)m; return strings_sizes(csql_envp, env_count(), count, size);
}
U32 i22_wasiX5FsnapshotX5Fpreview111_environX5Fget(wasmModuleInstance *m, U32 ptrs, U32 buf) {
    (void)m; return strings_get(csql_envp, env_count(), ptrs, buf);
}

/* ---- clocks, randomness, the process ------------------------------------------------------ */

U32 i22_wasiX5FsnapshotX5Fpreview114_clockX5FtimeX5Fget(wasmModuleInstance *m, U32 id, U64 precision, U32 out) {
    (void)m; (void)precision;
    static const clockid_t ids[] = {CLOCK_REALTIME, CLOCK_MONOTONIC, CLOCK_PROCESS_CPUTIME_ID, CLOCK_THREAD_CPUTIME_ID};
    if (id > 3) return W_INVAL;
    CHECK(out, 8);
    struct timespec ts;
    if (clock_gettime(ids[id], &ts) != 0) FAIL();
    put_u64(out, (U64)ts.tv_sec * 1000000000ull + (U64)ts.tv_nsec);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview113_clockX5FresX5Fget(wasmModuleInstance *m, U32 id, U32 out) {
    (void)m; (void)id;
    CHECK(out, 8);
    put_u64(out, 1000);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview110_randomX5Fget(wasmModuleInstance *m, U32 buf, U32 len) {
    (void)m;
    CHECK(buf, len);
    U8 *p = PTR(buf);
    while (len > 0) {
        ssize_t n = getrandom(p, len > 65536 ? 65536 : len, 0);
        if (n < 0) {
            if (errno == EINTR) continue;
            FAIL();
        }
        p += n;
        len -= (U32)n;
    }
    return 0;
}

void i22_wasiX5FsnapshotX5Fpreview19_procX5Fexit(wasmModuleInstance *m, U32 code) {
    (void)m;
    csql_exit((int)code);
}

U32 i22_wasiX5FsnapshotX5Fpreview110_procX5Fraise(wasmModuleInstance *m, U32 sig) {
    (void)m; (void)sig;
    return W_NOSYS;
}

U32 i22_wasiX5FsnapshotX5Fpreview111_schedX5Fyield(wasmModuleInstance *m) {
    (void)m;
    sched_yield();
    return 0;
}

/* ---- file descriptors --------------------------------------------------------------------- */

/* The O_NONBLOCK Go asked for on fds 0-2, kept here (see the top of the file). */
static int vnonblock[3];
/* The preopened "/" (main.c opens it before the program starts). */
int csql_preopen_fd = -1;

/* For a virtually non-blocking fd: would an operation block? */
static int would_block(int fd, short events) {
    if (fd < 0 || fd > 2 || !vnonblock[fd]) return 0;
    struct pollfd p = {.fd = fd, .events = events};
    int n;
    do n = poll(&p, 1, 0); while (n < 0 && errno == EINTR);
    return n == 0;
}

static U8 filetype_of(mode_t mode, int fd) {
    switch (mode & S_IFMT) {
    case S_IFBLK: return 1;
    case S_IFCHR: return 2;
    case S_IFDIR: return 3;
    case S_IFREG: return 4;
    case S_IFLNK: return 7;
    case S_IFSOCK: {
        int type = 0;
        socklen_t len = sizeof type;
        if (fd >= 0 && getsockopt(fd, SOL_SOCKET, SO_TYPE, &type, &len) == 0 && type == SOCK_DGRAM) return 5;
        return 6;
    }
    case S_IFIFO: return 0; /* WASI has no FIFO type: unknown, as wasmtime answers */
    default: return 0;
    }
}

static U64 ts_ns(struct timespec ts) { return (U64)ts.tv_sec * 1000000000ull + (U64)ts.tv_nsec; }

static void put_filestat(U32 out, const struct stat *st, int fd) {
    memset(PTR(out), 0, 64);
    put_u64(out + 0, (U64)st->st_dev);
    put_u64(out + 8, (U64)st->st_ino);
    put_u8(out + 16, filetype_of(st->st_mode, fd));
    put_u64(out + 24, (U64)st->st_nlink);
    put_u64(out + 32, (U64)st->st_size);
    put_u64(out + 40, ts_ns(st->st_atim));
    put_u64(out + 48, ts_ns(st->st_mtim));
    put_u64(out + 56, ts_ns(st->st_ctim));
}

U32 i22_wasiX5FsnapshotX5Fpreview17_fdX5Fread(wasmModuleInstance *m, U32 fd, U32 iovs, U32 n, U32 out) {
    (void)m;
    struct iovec v[64];
    int count;
    U32 e = get_iovs(iovs, n, v, &count);
    if (e) return e;
    CHECK(out, 4);
    if (would_block((int)fd, POLLIN)) return W_AGAIN;
    ssize_t r = readv((int)fd, v, count);
    if (r < 0) FAIL();
    put_u32(out, (U32)r);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview18_fdX5Fwrite(wasmModuleInstance *m, U32 fd, U32 iovs, U32 n, U32 out) {
    (void)m;
    struct iovec v[64];
    int count;
    U32 e = get_iovs(iovs, n, v, &count);
    if (e) return e;
    CHECK(out, 4);
    if (would_block((int)fd, POLLOUT)) return W_AGAIN;
    ssize_t r = writev((int)fd, v, count);
    if (r < 0) FAIL();
    put_u32(out, (U32)r);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview18_fdX5Fpread(wasmModuleInstance *m, U32 fd, U32 iovs, U32 n, U64 off, U32 out) {
    (void)m;
    struct iovec v[64];
    int count;
    U32 e = get_iovs(iovs, n, v, &count);
    if (e) return e;
    CHECK(out, 4);
    ssize_t r = preadv((int)fd, v, count, (off_t)off);
    if (r < 0) FAIL();
    put_u32(out, (U32)r);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview19_fdX5Fpwrite(wasmModuleInstance *m, U32 fd, U32 iovs, U32 n, U64 off, U32 out) {
    (void)m;
    struct iovec v[64];
    int count;
    U32 e = get_iovs(iovs, n, v, &count);
    if (e) return e;
    CHECK(out, 4);
    ssize_t r = pwritev((int)fd, v, count, (off_t)off);
    if (r < 0) FAIL();
    put_u32(out, (U32)r);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview18_fdX5Fclose(wasmModuleInstance *m, U32 fd) {
    (void)m;
    if ((int)fd == csql_preopen_fd) return W_BADF;
    if (close((int)fd) != 0 && errno != EINTR) FAIL();
    if (fd < 3) vnonblock[fd] = 0;
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview17_fdX5Fseek(wasmModuleInstance *m, U32 fd, U64 off, U32 whence, U32 out) {
    (void)m;
    static const int w[] = {SEEK_SET, SEEK_CUR, SEEK_END};
    if (whence > 2) return W_INVAL;
    CHECK(out, 8);
    off_t r = lseek((int)fd, (off_t)off, w[whence]);
    if (r < 0) FAIL();
    put_u64(out, (U64)r);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview17_fdX5Ftell(wasmModuleInstance *m, U32 fd, U32 out) {
    (void)m;
    CHECK(out, 8);
    off_t r = lseek((int)fd, 0, SEEK_CUR);
    if (r < 0) FAIL();
    put_u64(out, (U64)r);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview17_fdX5Fsync(wasmModuleInstance *m, U32 fd) {
    (void)m;
    if (fsync((int)fd) != 0 && errno != EINVAL && errno != EROFS) FAIL();
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview111_fdX5Fdatasync(wasmModuleInstance *m, U32 fd) {
    (void)m;
    if (fdatasync((int)fd) != 0 && errno != EINVAL && errno != EROFS) FAIL();
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview19_fdX5Fadvise(wasmModuleInstance *m, U32 fd, U64 off, U64 len, U32 advice) {
    (void)m; (void)fd; (void)off; (void)len; (void)advice;
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview111_fdX5Fallocate(wasmModuleInstance *m, U32 fd, U64 off, U64 len) {
    (void)m;
    struct stat st;
    if (fstat((int)fd, &st) != 0) FAIL();
    if ((U64)st.st_size < off + len && ftruncate((int)fd, (off_t)(off + len)) != 0) FAIL();
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview115_fdX5FfilestatX5Fget(wasmModuleInstance *m, U32 fd, U32 out) {
    (void)m;
    CHECK(out, 64);
    struct stat st;
    if (fstat((int)fd, &st) != 0) FAIL();
    put_filestat(out, &st, (int)fd);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview120_fdX5FfilestatX5FsetX5Fsize(wasmModuleInstance *m, U32 fd, U64 size) {
    (void)m;
    if (ftruncate((int)fd, (off_t)size) != 0) FAIL();
    return 0;
}

/* fst_flags: ATIM 1, ATIM_NOW 2, MTIM 4, MTIM_NOW 8 */
static void times_of(U64 atim, U64 mtim, U32 flags, struct timespec ts[2]) {
    ts[0].tv_sec = (time_t)(atim / 1000000000ull); ts[0].tv_nsec = (long)(atim % 1000000000ull);
    ts[1].tv_sec = (time_t)(mtim / 1000000000ull); ts[1].tv_nsec = (long)(mtim % 1000000000ull);
    if (flags & 2) ts[0].tv_nsec = UTIME_NOW; else if (!(flags & 1)) ts[0].tv_nsec = UTIME_OMIT;
    if (flags & 8) ts[1].tv_nsec = UTIME_NOW; else if (!(flags & 4)) ts[1].tv_nsec = UTIME_OMIT;
}

U32 i22_wasiX5FsnapshotX5Fpreview124_fdX5FfilestatX5FsetX5Ftimes(wasmModuleInstance *m, U32 fd, U64 atim, U64 mtim, U32 flags) {
    (void)m;
    struct timespec ts[2];
    times_of(atim, mtim, flags, ts);
    if (futimens((int)fd, ts) != 0) FAIL();
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview113_fdX5FfdstatX5Fget(wasmModuleInstance *m, U32 fd, U32 out) {
    (void)m;
    CHECK(out, 24);
    struct stat st;
    if (fstat((int)fd, &st) != 0) FAIL();
    int fl = fcntl((int)fd, F_GETFL);
    if (fl < 0) FAIL();
    uint16_t flags = 0;
    if (fl & O_APPEND) flags |= 1;
    if (fl & O_DSYNC) flags |= 2;
    if (fd < 3 ? vnonblock[fd] : (fl & O_NONBLOCK)) flags |= 4;
    if ((fl & O_SYNC) == O_SYNC) flags |= 16;
    memset(PTR(out), 0, 24);
    put_u8(out, filetype_of(st.st_mode, (int)fd));
    put_u16(out + 2, flags);
    put_u64(out + 8, 0x1FFFFFFFull);
    put_u64(out + 16, 0x1FFFFFFFull);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview119_fdX5FfdstatX5FsetX5Fflags(wasmModuleInstance *m, U32 fd, U32 flags) {
    (void)m;
    int fl = fcntl((int)fd, F_GETFL);
    if (fl < 0) FAIL();
    if (fd < 3) {
        /* only the program's own view changes (see the top of the file) */
        vnonblock[fd] = (flags & 4) != 0;
        return 0;
    }
    fl = (fl & ~O_NONBLOCK) | ((flags & 4) ? O_NONBLOCK : 0);
    fl = (fl & ~O_APPEND) | ((flags & 1) ? O_APPEND : 0);
    if (fcntl((int)fd, F_SETFL, fl) != 0) FAIL();
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview120_fdX5FfdstatX5FsetX5Frights(wasmModuleInstance *m, U32 fd, U64 a, U64 b) {
    (void)m; (void)fd; (void)a; (void)b;
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview114_fdX5FprestatX5Fget(wasmModuleInstance *m, U32 fd, U32 out) {
    (void)m;
    CHECK(out, 8);
    if ((int)fd == csql_preopen_fd) {
        memset(PTR(out), 0, 8);
        put_u32(out + 4, 1); /* "/" */
        return 0;
    }
    if (fcntl((int)fd, F_GETFD) < 0) return W_BADF;
    return W_NOTDIR;
}

U32 i22_wasiX5FsnapshotX5Fpreview119_fdX5FprestatX5FdirX5Fname(wasmModuleInstance *m, U32 fd, U32 buf, U32 len) {
    (void)m;
    if ((int)fd != csql_preopen_fd) return W_BADF;
    if (len < 1) return W_INVAL;
    CHECK(buf, 1);
    put_u8(buf, '/');
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview111_fdX5Frenumber(wasmModuleInstance *m, U32 from, U32 to) {
    (void)m;
    if (dup3((int)from, (int)to, O_CLOEXEC) < 0) FAIL();
    close((int)from);
    return 0;
}

/* Entries from `cookie` on (a cookie is the position after an entry, d_off), as WASI dirents:
 * d_next u64, d_ino u64, d_namlen u32, d_type u8, then the name. The last one may be cut. */
U32 i22_wasiX5FsnapshotX5Fpreview110_fdX5Freaddir(wasmModuleInstance *m, U32 fd, U32 buf, U32 len, U64 cookie, U32 out) {
    (void)m;
    CHECK(buf, len);
    CHECK(out, 4);
    if (lseek((int)fd, (off_t)cookie, SEEK_SET) < 0) FAIL();
    char tmp[16384];
    U32 used = 0;
    while (used < len) {
        long n = syscall(SYS_getdents64, (int)fd, tmp, sizeof tmp);
        if (n < 0) FAIL();
        if (n == 0) break;
        for (long pos = 0; pos < n && used < len;) {
            struct dirent64_raw { uint64_t ino; int64_t off; unsigned short reclen; unsigned char type; char name[]; } *d = (void*)(tmp + pos);
            U32 namlen = (U32)strlen(d->name);
            U8 head[24];
            U64 next = (U64)d->off, ino = d->ino;
            U8 type;
            switch (d->type) {
            case DT_BLK: type = 1; break;
            case DT_CHR: type = 2; break;
            case DT_DIR: type = 3; break;
            case DT_REG: type = 4; break;
            case DT_SOCK: type = 6; break;
            case DT_LNK: type = 7; break;
            default: type = 0;
            }
            memset(head, 0, sizeof head);
            memcpy(head, &next, 8);
            memcpy(head + 8, &ino, 8);
            memcpy(head + 16, &namlen, 4);
            head[20] = type;
            U32 k = len - used < 24 ? len - used : 24;
            memcpy(PTR(buf + used), head, k);
            used += k;
            k = len - used < namlen ? len - used : namlen;
            memcpy(PTR(buf + used), d->name, k);
            used += k;
            pos += d->reclen;
        }
    }
    put_u32(out, used);
    return 0;
}

/* ---- paths ------------------------------------------------------------------------------- */

U32 i22_wasiX5FsnapshotX5Fpreview19_pathX5Fopen(wasmModuleInstance *m, U32 dirfd, U32 lookup, U32 path, U32 len,
                                                  U32 oflags, U64 rights, U64 inherit, U32 fdflags, U32 out) {
    (void)m; (void)inherit;
    char p[PATH_MAX];
    U32 e = get_path(path, len, p);
    if (e) return e;
    CHECK(out, 4);
    int read = (rights & 0x2) != 0 || (rights & 0x4000) != 0; /* FD_READ, FD_READDIR */
    int write = (rights & 0x40) != 0 || (rights & 0x400000) != 0; /* FD_WRITE, FD_FILESTAT_SET_SIZE */
    int flags = O_CLOEXEC;
    if (oflags & 2) { flags |= O_DIRECTORY; write = 0; }
    flags |= write ? (read ? O_RDWR : O_WRONLY) : O_RDONLY;
    if (oflags & 1) flags |= O_CREAT;
    if (oflags & 4) flags |= O_EXCL;
    if (oflags & 8) flags |= O_TRUNC;
    if (fdflags & 1) flags |= O_APPEND;
    if (fdflags & 2) flags |= O_DSYNC;
    if (fdflags & 4) flags |= O_NONBLOCK;
    if (fdflags & 16) flags |= O_SYNC;
    if (!(lookup & 1)) flags |= O_NOFOLLOW;
    int fd = openat((int)dirfd, p, flags, 0666);
    if (fd < 0 && errno == EISDIR && (flags & O_ACCMODE) != O_RDONLY && !(oflags & 1)) {
        /* Go opens with write rights first for some files; a directory can only be read */
        fd = openat((int)dirfd, p, (flags & ~O_ACCMODE & ~O_TRUNC) | O_RDONLY, 0666);
    }
    if (fd < 0) FAIL();
    put_u32(out, (U32)fd);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview121_pathX5FcreateX5Fdirectory(wasmModuleInstance *m, U32 fd, U32 path, U32 len) {
    (void)m;
    char p[PATH_MAX];
    U32 e = get_path(path, len, p);
    if (e) return e;
    if (mkdirat((int)fd, p, 0777) != 0) FAIL();
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview117_pathX5FfilestatX5Fget(wasmModuleInstance *m, U32 fd, U32 lookup, U32 path, U32 len, U32 out) {
    (void)m;
    char p[PATH_MAX];
    U32 e = get_path(path, len, p);
    if (e) return e;
    CHECK(out, 64);
    struct stat st;
    if (fstatat((int)fd, p, &st, (lookup & 1) ? 0 : AT_SYMLINK_NOFOLLOW) != 0) FAIL();
    put_filestat(out, &st, -1);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview123_pathX5FfilestatX5FsetX5Ftimes(wasmModuleInstance *m, U32 fd, U32 lookup, U32 path, U32 len,
                                                                     U64 atim, U64 mtim, U32 flags) {
    (void)m;
    char p[PATH_MAX];
    U32 e = get_path(path, len, p);
    if (e) return e;
    struct timespec ts[2];
    times_of(atim, mtim, flags, ts);
    if (utimensat((int)fd, p, ts, (lookup & 1) ? 0 : AT_SYMLINK_NOFOLLOW) != 0) FAIL();
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview19_pathX5Flink(wasmModuleInstance *m, U32 oldfd, U32 lookup, U32 oldpath, U32 oldlen,
                                                  U32 newfd, U32 newpath, U32 newlen) {
    (void)m;
    char a[PATH_MAX], b[PATH_MAX];
    U32 e = get_path(oldpath, oldlen, a);
    if (e || (e = get_path(newpath, newlen, b))) return e;
    if (linkat((int)oldfd, a, (int)newfd, b, (lookup & 1) ? AT_SYMLINK_FOLLOW : 0) != 0) FAIL();
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview113_pathX5Freadlink(wasmModuleInstance *m, U32 fd, U32 path, U32 len, U32 buf, U32 buflen, U32 out) {
    (void)m;
    char p[PATH_MAX];
    U32 e = get_path(path, len, p);
    if (e) return e;
    CHECK(buf, buflen);
    CHECK(out, 4);
    ssize_t n = readlinkat((int)fd, p, PTR(buf), buflen);
    if (n < 0) FAIL();
    put_u32(out, (U32)n);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview121_pathX5FremoveX5Fdirectory(wasmModuleInstance *m, U32 fd, U32 path, U32 len) {
    (void)m;
    char p[PATH_MAX];
    U32 e = get_path(path, len, p);
    if (e) return e;
    if (unlinkat((int)fd, p, AT_REMOVEDIR) != 0) FAIL();
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview111_pathX5Frename(wasmModuleInstance *m, U32 fd, U32 oldpath, U32 oldlen, U32 newfd, U32 newpath, U32 newlen) {
    (void)m;
    char a[PATH_MAX], b[PATH_MAX];
    U32 e = get_path(oldpath, oldlen, a);
    if (e || (e = get_path(newpath, newlen, b))) return e;
    if (renameat((int)fd, a, (int)newfd, b) != 0) FAIL();
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview112_pathX5Fsymlink(wasmModuleInstance *m, U32 oldpath, U32 oldlen, U32 fd, U32 newpath, U32 newlen) {
    (void)m;
    char a[PATH_MAX], b[PATH_MAX];
    U32 e = get_path(oldpath, oldlen, a);
    if (e || (e = get_path(newpath, newlen, b))) return e;
    if (symlinkat(a, (int)fd, b) != 0) FAIL();
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview116_pathX5FunlinkX5Ffile(wasmModuleInstance *m, U32 fd, U32 path, U32 len) {
    (void)m;
    char p[PATH_MAX];
    U32 e = get_path(path, len, p);
    if (e) return e;
    if (unlinkat((int)fd, p, 0) != 0) FAIL();
    return 0;
}

/* ---- poll_oneoff ------------------------------------------------------------------------- */

/* subscription (48 bytes): userdata u64, tag u8 @8; clock: id u32 @16, timeout u64 @24,
 * precision u64 @32, flags u16 @40 (ABSTIME 1); fd_read/fd_write: fd u32 @16.
 * event (32 bytes): userdata u64, error u16 @8, type u8 @10, nbytes u64 @16, flags u16 @24. */
U32 i22_wasiX5FsnapshotX5Fpreview111_pollX5Foneoff(wasmModuleInstance *m, U32 in, U32 out, U32 nsubs, U32 nevents) {
    (void)m;
    if (nsubs == 0) return W_INVAL;
    if (nsubs > 4096) return W_INVAL;
    CHECK(in, nsubs * 48);
    CHECK(out, nsubs * 32);
    CHECK(nevents, 4);

    struct pollfd fds[nsubs];
    U32 fdsub[nsubs];
    U32 nfds = 0;
    long long timeout = -1; /* ns */
    U32 clocksub = (U32)-1;
    struct timespec now;
    for (U32 i = 0; i < nsubs; i++) {
        U32 s = in + i * 48;
        U8 tag = csql_memory->data[s + 8];
        if (tag == 0) {
            U32 id = get_u32(s + 16);
            U64 t = get_u64(s + 24);
            uint16_t flags = get_u16(s + 40);
            long long rel;
            if (flags & 1) {
                clock_gettime(id == 1 ? CLOCK_MONOTONIC : CLOCK_REALTIME, &now);
                U64 n = ts_ns(now);
                rel = t > n ? (long long)(t - n) : 0;
            } else {
                rel = t > (U64)LLONG_MAX ? LLONG_MAX : (long long)t;
            }
            if (timeout < 0 || rel < timeout) {
                timeout = rel;
                clocksub = i;
            }
        } else if (tag == 1 || tag == 2) {
            fds[nfds].fd = (int)get_u32(s + 16);
            fds[nfds].events = tag == 1 ? POLLIN : POLLOUT;
            fds[nfds].revents = 0;
            fdsub[nfds] = i;
            nfds++;
        } else {
            return W_INVAL;
        }
    }

    int r;
    if (timeout >= 0) {
        struct timespec ts = {.tv_sec = (time_t)(timeout / 1000000000ll), .tv_nsec = (long)(timeout % 1000000000ll)};
        r = ppoll(fds, nfds, &ts, NULL);
    } else {
        r = ppoll(fds, nfds, NULL, NULL);
    }
    U32 count = 0;
    if (r < 0) {
        if (errno != EINTR) FAIL();
        r = 0;
    }
    for (U32 k = 0; k < nfds && r > 0; k++) {
        if (!fds[k].revents) continue;
        U32 s = in + fdsub[k] * 48, e = out + count * 32;
        memset(PTR(e), 0, 32);
        put_u64(e, get_u64(s));
        put_u8(e + 10, csql_memory->data[s + 8]);
        if (fds[k].revents & POLLNVAL) {
            put_u16(e + 8, W_BADF);
        } else {
            int avail = 0;
            if (fds[k].events == POLLIN && ioctl(fds[k].fd, FIONREAD, &avail) != 0) avail = 0;
            put_u64(e + 16, avail > 0 ? (U64)avail : 1);
            if (fds[k].revents & (POLLHUP | POLLERR)) put_u16(e + 24, 1); /* HANGUP */
        }
        count++;
    }
    if (count == 0 && clocksub != (U32)-1) {
        U32 s = in + clocksub * 48, e = out;
        memset(PTR(e), 0, 32);
        put_u64(e, get_u64(s));
        put_u8(e + 10, 0);
        count = 1;
    }
    put_u32(nevents, count);
    return 0;
}

/* ---- sockets ----------------------------------------------------------------------------- */

U32 i22_wasiX5FsnapshotX5Fpreview111_sockX5Faccept(wasmModuleInstance *m, U32 fd, U32 flags, U32 out) {
    (void)m;
    CHECK(out, 4);
    int s = accept4((int)fd, NULL, NULL, SOCK_CLOEXEC | ((flags & 4) ? SOCK_NONBLOCK : 0));
    if (s < 0) FAIL();
    put_u32(out, (U32)s);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview113_sockX5Fshutdown(wasmModuleInstance *m, U32 fd, U32 how) {
    (void)m;
    int h = how == 1 ? SHUT_RD : how == 2 ? SHUT_WR : SHUT_RDWR;
    if (shutdown((int)fd, h) != 0) FAIL();
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview19_sockX5Frecv(wasmModuleInstance *m, U32 fd, U32 iovs, U32 n, U32 flags, U32 out, U32 outflags) {
    (void)m;
    struct iovec v[64];
    int count;
    U32 e = get_iovs(iovs, n, v, &count);
    if (e) return e;
    CHECK(out, 4);
    CHECK(outflags, 2);
    struct msghdr msg = {.msg_iov = v, .msg_iovlen = count};
    ssize_t r = recvmsg((int)fd, &msg, ((flags & 1) ? MSG_PEEK : 0) | ((flags & 2) ? MSG_WAITALL : 0));
    if (r < 0) FAIL();
    put_u32(out, (U32)r);
    put_u16(outflags, (msg.msg_flags & MSG_TRUNC) ? 1 : 0);
    return 0;
}

U32 i22_wasiX5FsnapshotX5Fpreview19_sockX5Fsend(wasmModuleInstance *m, U32 fd, U32 iovs, U32 n, U32 flags, U32 out) {
    (void)m; (void)flags;
    struct iovec v[64];
    int count;
    U32 e = get_iovs(iovs, n, v, &count);
    if (e) return e;
    CHECK(out, 4);
    struct msghdr msg = {.msg_iov = v, .msg_iovlen = count};
    ssize_t r = sendmsg((int)fd, &msg, MSG_NOSIGNAL);
    if (r < 0) FAIL();
    put_u32(out, (U32)r);
    return 0;
}

/* Go's wasip1 numbering (syscall/net_fake.go, net_collabo_wasip1.go) to Linux's. */
static int linux_family(U32 f) {
    switch (f) {
    case 1: return AF_UNIX;
    case 2: return AF_INET;
    case 3: return AF_INET6;
    default: return -1;
    }
}

static int linux_sotype(U32 t) {
    switch (t) {
    case 1: return SOCK_STREAM;
    case 2: return SOCK_DGRAM;
    case 3: return SOCK_RAW;
    case 4: return SOCK_SEQPACKET;
    default: return -1;
    }
}

static int linux_option(U32 level, U32 name, int *lvl, int *nm) {
    switch (name) {
    case 1: *lvl = IPPROTO_IPV6; *nm = IPV6_V6ONLY; return 0;
    case 2: *lvl = SOL_SOCKET; *nm = SO_ERROR; return 0;
    case 3: *lvl = SOL_SOCKET; *nm = SO_REUSEADDR; return 0;
    case 4: *lvl = SOL_SOCKET; *nm = SO_KEEPALIVE; return 0;
    case 5: *lvl = SOL_SOCKET; *nm = SO_BROADCAST; return 0;
    case 6: *lvl = SOL_SOCKET; *nm = SO_RCVBUF; return 0;
    case 7: *lvl = SOL_SOCKET; *nm = SO_SNDBUF; return 0;
    case 8: *lvl = IPPROTO_TCP; *nm = TCP_NODELAY; return 0;
    case 9: *lvl = IPPROTO_TCP; *nm = TCP_KEEPIDLE; return 0;
    case 10: *lvl = IPPROTO_TCP; *nm = TCP_KEEPINTVL; return 0;
    case 11: *lvl = IPPROTO_TCP; *nm = TCP_KEEPCNT; return 0;
    case 12: *lvl = SOL_SOCKET; *nm = SO_LINGER; return 0;
    default: (void)level; return -1;
    }
}

U32 i7_collabo9_sockX5Fopen(wasmModuleInstance *m, U32 family, U32 type, U32 proto, U32 out) {
    (void)m;
    CHECK(out, 4);
    int f = linux_family(family), t = linux_sotype(type);
    if (f < 0) return W_AFNOSUPPORT;
    if (t < 0) return W_PROTOTYPE;
    int s = socket(f, t | SOCK_NONBLOCK | SOCK_CLOEXEC, (int)proto);
    if (s < 0) FAIL();
    put_u32(out, (U32)s);
    return 0;
}

static U32 sockaddr_in_mem(U32 addr, U32 len, struct sockaddr_storage *sa) {
    if (len > sizeof *sa || len < 2) return W_INVAL;
    CHECK(addr, len);
    memset(sa, 0, sizeof *sa);
    memcpy(sa, PTR(addr), len);
    return 0;
}

U32 i7_collabo9_sockX5Fbind(wasmModuleInstance *m, U32 fd, U32 addr, U32 len) {
    (void)m;
    struct sockaddr_storage sa;
    U32 e = sockaddr_in_mem(addr, len, &sa);
    if (e) return e;
    if (bind((int)fd, (struct sockaddr*)&sa, len) != 0) FAIL();
    return 0;
}

U32 i7_collabo12_sockX5Fconnect(wasmModuleInstance *m, U32 fd, U32 addr, U32 len) {
    (void)m;
    struct sockaddr_storage sa;
    U32 e = sockaddr_in_mem(addr, len, &sa);
    if (e) return e;
    if (connect((int)fd, (struct sockaddr*)&sa, len) != 0) FAIL();
    return 0;
}

U32 i7_collabo11_sockX5Flisten(wasmModuleInstance *m, U32 fd, U32 backlog) {
    (void)m;
    if (listen((int)fd, (int)backlog) != 0) FAIL();
    return 0;
}

U32 i7_collabo11_sockX5Fgetopt(wasmModuleInstance *m, U32 fd, U32 level, U32 name, U32 out) {
    (void)m;
    CHECK(out, 4);
    int lvl, nm;
    if (linux_option(level, name, &lvl, &nm) != 0) return W_NOPROTOOPT;
    if (nm == SO_LINGER) {
        struct linger l;
        socklen_t len = sizeof l;
        if (getsockopt((int)fd, lvl, nm, &l, &len) != 0) FAIL();
        put_u32(out, l.l_onoff ? (U32)l.l_linger : (U32)-1);
        return 0;
    }
    int v = 0;
    socklen_t len = sizeof v;
    if (getsockopt((int)fd, lvl, nm, &v, &len) != 0) FAIL();
    /* SO_ERROR is an errno: WASI's, as Go compares it with its Errno values */
    put_u32(out, nm == SO_ERROR && lvl == SOL_SOCKET ? wasi_errno(v) : (U32)v);
    return 0;
}

U32 i7_collabo11_sockX5Fsetopt(wasmModuleInstance *m, U32 fd, U32 level, U32 name, U32 value) {
    (void)m;
    int lvl, nm;
    if (linux_option(level, name, &lvl, &nm) != 0) return W_NOPROTOOPT;
    if (nm == SO_LINGER) {
        struct linger l = {.l_onoff = (int)value >= 0, .l_linger = (int)value >= 0 ? (int)value : 0};
        if (setsockopt((int)fd, lvl, nm, &l, sizeof l) != 0) FAIL();
        return 0;
    }
    int v = (int)value;
    if (setsockopt((int)fd, lvl, nm, &v, sizeof v) != 0) FAIL();
    return 0;
}

U32 i7_collabo9_sockX5Fname(wasmModuleInstance *m, U32 fd, U32 peer, U32 buf, U32 buflen, U32 out) {
    (void)m;
    CHECK(buf, buflen);
    CHECK(out, 4);
    struct sockaddr_storage sa;
    socklen_t len = sizeof sa;
    memset(&sa, 0, sizeof sa);
    int r = peer ? getpeername((int)fd, (struct sockaddr*)&sa, &len) : getsockname((int)fd, (struct sockaddr*)&sa, &len);
    if (r != 0) FAIL();
    if (len > buflen) len = buflen;
    memcpy(PTR(buf), &sa, len);
    put_u32(out, len);
    return 0;
}

/* ---- the terminal ------------------------------------------------------------------------ */

/* The size of the terminal on fd, or 0 x 0 (consolesize-go, patches/mod). */
U32 i7_collabo8_ttyX5Fsize(wasmModuleInstance *m, U32 fd, U32 cols, U32 rows) {
    (void)m;
    CHECK(cols, 4);
    CHECK(rows, 4);
    struct winsize ws;
    memset(&ws, 0, sizeof ws);
    if (ioctl((int)fd, TIOCGWINSZ, &ws) != 0) FAIL();
    put_u32(cols, ws.ws_col);
    put_u32(rows, ws.ws_row);
    return 0;
}

/* The process ID (WASI has none): the c-sql server reports it. */
U32 i7_collabo6_getpid(wasmModuleInstance *m) {
    (void)m;
    return (U32)getpid();
}

/* Go's Chdir (patches/go/0003): the process's working directory follows Go's, for SQLite. */
U32 i7_collabo5_chdir(wasmModuleInstance *m, U32 path, U32 len) {
    (void)m;
    char p[PATH_MAX];
    U32 e = get_path(path, len, p);
    if (e) return e;
    if (chdir(p) != 0) FAIL();
    return 0;
}
