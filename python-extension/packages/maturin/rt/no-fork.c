/* fork() for maturin's link: the guest's C library has none (WebAssembly Linux has no MMU), and
 * the shared toolchain's std names it on the paths of Command::spawn that posix_spawn cannot take
 * (a pre_exec closure, a uid or gid, a changed PATH with a relative program). maturin's commands
 * (cargo, rustc, the interpreter, pip) take posix_spawn; a stray one fails with ENOSYS here, as
 * the codex add-on's guest_libc.rs does it, rather than not linking. */
#include <errno.h>
#include <sys/types.h>

pid_t fork(void)
{
    errno = ENOSYS;
    return -1;
}
