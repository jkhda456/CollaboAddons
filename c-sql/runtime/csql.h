/* The c-sql add-on's runtime for usql: a Go program (GOOS=wasip1) translated to C by w2c2. */
#ifndef CSQL_H
#define CSQL_H

#include "w2c2_base.h"

/* The program's memory (one; main.c reserves it in one piece, so it never moves). */
extern wasmMemory *csql_memory;

/* main.c */
extern int csql_argc;
extern char **csql_argv;
extern char **csql_envp;
extern int csql_preopen_fd;
void csql_exit(int code) NORETURN;

/* Set by SIGUSR1 (`c-sql cancel`, Ctrl-C at the client): sqlite.c stops the statement that runs. */
#include <signal.h>
extern volatile sig_atomic_t csql_interrupted;

/* wasi.c */
U32 wasi_errno(int e);

#endif
