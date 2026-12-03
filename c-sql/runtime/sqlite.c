/*
 * SQLite for the Go program: the "sqlite3" import module, which the c-sql add-on's
 * replacement of github.com/mattn/go-sqlite3 (go/go-sqlite3/wasm.go) calls. Handles are the C
 * pointers (32-bit in the guest); strings and buffers are a pointer and a length into the
 * program's memory, checked against it. A "copy" call writes at most the buffer's length and
 * returns how much it wrote.
 *
 * A statement can be interrupted: set_deadline gives the time (CLOCK_REALTIME, ns) after which
 * the progress handler stops it (SQLITE_INTERRUPT), and SIGUSR1 to the process stops the
 * statement that runs (`c-sql cancel` sends it, as the program cannot read its socket while
 * SQLite runs; main.c's handler sets csql_interrupted).
 */
#define _GNU_SOURCE
#include <signal.h>
#include <string.h>
#include <time.h>

#include "csql.h"
#include "sqlite3.h"

#define MEMOK(a, n) ((U64)(U32)(a) + (U32)(n) <= csql_memory->size)
#define PTR(a) ((void *)(csql_memory->data + (U32)(a)))
#define DB(h) ((sqlite3 *)(uintptr_t)(h))
#define ST(h) ((sqlite3_stmt *)(uintptr_t)(h))

static long long deadline_ns;

static int progress(void *arg) {
    (void)arg;
    if (csql_interrupted) return 1;
    if (deadline_ns) {
        struct timespec ts;
        clock_gettime(CLOCK_REALTIME, &ts);
        if ((long long)ts.tv_sec * 1000000000ll + ts.tv_nsec > deadline_ns) return 1;
    }
    return 0;
}

static U32 copy_out(const char *s, int n, U32 buf, U32 len) {
    if (!s || n <= 0) return 0;
    if ((U32)n > len) n = (int)len;
    if (!MEMOK(buf, n)) return 0;
    memcpy(PTR(buf), s, (size_t)n);
    return (U32)n;
}

/* A string from the program as a NUL-terminated copy, or NULL. */
static char *dup_in(U32 p, U32 n) {
    if (!MEMOK(p, n)) return NULL;
    char *s = sqlite3_malloc((int)n + 1);
    if (!s) return NULL;
    memcpy(s, PTR(p), n);
    s[n] = 0;
    return s;
}

U32 i7_sqlite34_open(wasmModuleInstance *m, U32 name, U32 n, U32 flags, U32 out) {
    (void)m;
    if (!MEMOK(out, 4)) return SQLITE_MISUSE;
    char *path = dup_in(name, n);
    if (!path) return SQLITE_NOMEM;
    sqlite3 *db = NULL;
    int rc = sqlite3_open_v2(path, &db, (int)flags, NULL);
    sqlite3_free(path);
    U32 h = (U32)(uintptr_t)db;
    memcpy(PTR(out), &h, 4);
    if (db) {
        sqlite3_extended_result_codes(db, 1);
        sqlite3_progress_handler(db, 1000, progress, NULL);
    }
    return (U32)rc;
}

U32 i7_sqlite35_close(wasmModuleInstance *m, U32 db) {
    (void)m;
    return (U32)sqlite3_close_v2(DB(db));
}

U32 i7_sqlite36_errmsg(wasmModuleInstance *m, U32 db, U32 buf, U32 len) {
    (void)m;
    const char *s = sqlite3_errmsg(DB(db));
    return copy_out(s, s ? (int)strlen(s) : 0, buf, len);
}

U32 i7_sqlite36_errstr(wasmModuleInstance *m, U32 rc, U32 buf, U32 len) {
    (void)m;
    const char *s = sqlite3_errstr((int)rc);
    return copy_out(s, s ? (int)strlen(s) : 0, buf, len);
}

U32 i7_sqlite316_extendedX5Ferrcode(wasmModuleInstance *m, U32 db) {
    (void)m;
    return (U32)sqlite3_extended_errcode(DB(db));
}

U32 i7_sqlite312_busyX5Ftimeout(wasmModuleInstance *m, U32 db, U32 ms) {
    (void)m;
    return (U32)sqlite3_busy_timeout(DB(db), (int)ms);
}

U32 i7_sqlite37_prepare(wasmModuleInstance *m, U32 db, U32 sql, U32 n, U32 out, U32 tail) {
    (void)m;
    if (!MEMOK(sql, n) || !MEMOK(out, 4) || !MEMOK(tail, 4)) return SQLITE_MISUSE;
    sqlite3_stmt *st = NULL;
    const char *start = (const char *)PTR(sql), *rest = start;
    csql_interrupted = 0;
    int rc = sqlite3_prepare_v3(DB(db), start, (int)n, 0, &st, &rest);
    U32 h = (U32)(uintptr_t)st, t = rest ? (U32)(rest - start) : n;
    memcpy(PTR(out), &h, 4);
    memcpy(PTR(tail), &t, 4);
    return (U32)rc;
}

U32 i7_sqlite38_finalize(wasmModuleInstance *m, U32 st) {
    (void)m;
    return (U32)sqlite3_finalize(ST(st));
}

U32 i7_sqlite35_reset(wasmModuleInstance *m, U32 st) {
    (void)m;
    return (U32)sqlite3_reset(ST(st));
}

U32 i7_sqlite314_clearX5Fbindings(wasmModuleInstance *m, U32 st) {
    (void)m;
    return (U32)sqlite3_clear_bindings(ST(st));
}

U32 i7_sqlite320_bindX5FparameterX5Fcount(wasmModuleInstance *m, U32 st) {
    (void)m;
    return (U32)sqlite3_bind_parameter_count(ST(st));
}

U32 i7_sqlite320_bindX5FparameterX5Findex(wasmModuleInstance *m, U32 st, U32 name, U32 n) {
    (void)m;
    char *s = dup_in(name, n);
    if (!s) return 0;
    int i = sqlite3_bind_parameter_index(ST(st), s);
    sqlite3_free(s);
    return (U32)i;
}

U32 i7_sqlite39_bindX5Fnull(wasmModuleInstance *m, U32 st, U32 i) {
    (void)m;
    return (U32)sqlite3_bind_null(ST(st), (int)i);
}

U32 i7_sqlite310_bindX5Fint64(wasmModuleInstance *m, U32 st, U32 i, U64 v) {
    (void)m;
    return (U32)sqlite3_bind_int64(ST(st), (int)i, (sqlite3_int64)v);
}

U32 i7_sqlite311_bindX5Fdouble(wasmModuleInstance *m, U32 st, U32 i, F64 v) {
    (void)m;
    return (U32)sqlite3_bind_double(ST(st), (int)i, v);
}

U32 i7_sqlite39_bindX5Ftext(wasmModuleInstance *m, U32 st, U32 i, U32 p, U32 n) {
    (void)m;
    if (!MEMOK(p, n)) return SQLITE_MISUSE;
    return (U32)sqlite3_bind_text(ST(st), (int)i, (const char *)PTR(p), (int)n, SQLITE_TRANSIENT);
}

U32 i7_sqlite39_bindX5Fblob(wasmModuleInstance *m, U32 st, U32 i, U32 p, U32 n) {
    (void)m;
    if (!MEMOK(p, n)) return SQLITE_MISUSE;
    return (U32)sqlite3_bind_blob(ST(st), (int)i, PTR(p), (int)n, SQLITE_TRANSIENT);
}

U32 i7_sqlite34_step(wasmModuleInstance *m, U32 st) {
    (void)m;
    csql_interrupted = 0;
    return (U32)sqlite3_step(ST(st));
}

U32 i7_sqlite312_columnX5Fcount(wasmModuleInstance *m, U32 st) {
    (void)m;
    return (U32)sqlite3_column_count(ST(st));
}

U32 i7_sqlite311_columnX5Fname(wasmModuleInstance *m, U32 st, U32 i, U32 buf, U32 len) {
    (void)m;
    const char *s = sqlite3_column_name(ST(st), (int)i);
    return copy_out(s, s ? (int)strlen(s) : 0, buf, len);
}

U32 i7_sqlite315_columnX5Fdecltype(wasmModuleInstance *m, U32 st, U32 i, U32 buf, U32 len) {
    (void)m;
    const char *s = sqlite3_column_decltype(ST(st), (int)i);
    return copy_out(s, s ? (int)strlen(s) : 0, buf, len);
}

U32 i7_sqlite311_columnX5Ftype(wasmModuleInstance *m, U32 st, U32 i) {
    (void)m;
    return (U32)sqlite3_column_type(ST(st), (int)i);
}

U64 i7_sqlite312_columnX5Fint64(wasmModuleInstance *m, U32 st, U32 i) {
    (void)m;
    return (U64)sqlite3_column_int64(ST(st), (int)i);
}

F64 i7_sqlite313_columnX5Fdouble(wasmModuleInstance *m, U32 st, U32 i) {
    (void)m;
    return sqlite3_column_double(ST(st), (int)i);
}

U32 i7_sqlite312_columnX5Fbytes(wasmModuleInstance *m, U32 st, U32 i) {
    (void)m;
    /* text or blob as the type says, so that column_copy reads the same form */
    if (sqlite3_column_type(ST(st), (int)i) == SQLITE_BLOB) sqlite3_column_blob(ST(st), (int)i);
    else sqlite3_column_text(ST(st), (int)i);
    return (U32)sqlite3_column_bytes(ST(st), (int)i);
}

U32 i7_sqlite311_columnX5Fcopy(wasmModuleInstance *m, U32 st, U32 i, U32 buf, U32 len) {
    (void)m;
    const void *p = sqlite3_column_type(ST(st), (int)i) == SQLITE_BLOB ? sqlite3_column_blob(ST(st), (int)i)
                                                                      : (const void *)sqlite3_column_text(ST(st), (int)i);
    return copy_out(p, sqlite3_column_bytes(ST(st), (int)i), buf, len);
}

U64 i7_sqlite39_changes64(wasmModuleInstance *m, U32 db) {
    (void)m;
    return (U64)sqlite3_changes64(DB(db));
}

U64 i7_sqlite317_lastX5FinsertX5Frowid(wasmModuleInstance *m, U32 db) {
    (void)m;
    return (U64)sqlite3_last_insert_rowid(DB(db));
}

U32 i7_sqlite314_getX5Fautocommit(wasmModuleInstance *m, U32 db) {
    (void)m;
    return (U32)sqlite3_get_autocommit(DB(db));
}

U32 i7_sqlite310_libversion(wasmModuleInstance *m, U32 buf, U32 len) {
    (void)m;
    const char *s = sqlite3_libversion();
    return copy_out(s, (int)strlen(s), buf, len);
}

void i7_sqlite312_setX5Fdeadline(wasmModuleInstance *m, U32 db, U64 ns) {
    (void)m; (void)db;
    deadline_ns = (long long)ns;
}

U32 i7_sqlite39_stmtX5Fbusy(wasmModuleInstance *m, U32 st) {
    (void)m;
    return (U32)sqlite3_stmt_busy(ST(st));
}
