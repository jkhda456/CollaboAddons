//! C functions the guest's libc does not have, which crates in codex call.
//!
//! WebAssembly Linux has no MMU: no `fork()` and no `mmap()` family. What codex's crates use them
//! for is done here the way the platform can:
//!
//! - `mmap` of a file for reading (memmap2, through gitoxide's pack, index and commit-graph
//!   readers; the backtrace crate's debug-info reader) reads the range into memory; an anonymous
//!   mapping is zeroed memory. A shared writable mapping, which would have to reach the file, is
//!   refused (`ENODEV`), as is a fixed address.
//! - `munmap` frees what `mmap` gave.
//! - `mlock` / `munlock` succeed: the guest has no swap, nothing it holds is ever paged out.
//! - `fork` fails with `ENOSYS`. std names it only on paths codex's spawns avoid in the guest
//!   (they start programs with `posix_spawn`); this makes a stray one an error, not a crash.

use std::alloc::Layout;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::OnceLock;

use libc::c_int;
use libc::c_void;
use libc::off_t;
use libc::size_t;

fn set_errno(code: c_int) {
    // SAFETY: errno is this thread's own.
    unsafe { *libc::__errno_location() = code };
}

/// Every mapping made here, by address, with the layout it was allocated with.
fn mappings() -> &'static Mutex<HashMap<usize, Layout>> {
    static MAPPINGS: OnceLock<Mutex<HashMap<usize, Layout>>> = OnceLock::new();
    MAPPINGS.get_or_init(Default::default)
}

fn page_size() -> usize {
    // SAFETY: sysconf has no preconditions.
    match unsafe { libc::sysconf(libc::_SC_PAGESIZE) } {
        size if size > 0 => size as usize,
        _ => 65536,
    }
}

/// See the module's documentation.
///
/// # Safety
///
/// As `mmap(2)`: `fd` is read from when the mapping is of a file.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mmap(
    addr: *mut c_void,
    len: size_t,
    prot: c_int,
    flags: c_int,
    fd: c_int,
    offset: off_t,
) -> *mut c_void {
    let _ = addr; // a hint only, without MAP_FIXED
    if len == 0 || offset < 0 {
        set_errno(libc::EINVAL);
        return libc::MAP_FAILED;
    }
    if flags & libc::MAP_FIXED != 0 {
        set_errno(libc::ENOSYS);
        return libc::MAP_FAILED;
    }
    let anonymous = flags & libc::MAP_ANONYMOUS != 0;
    if !anonymous && flags & libc::MAP_SHARED != 0 && prot & libc::PROT_WRITE != 0 {
        set_errno(libc::ENODEV);
        return libc::MAP_FAILED;
    }
    let Ok(layout) = Layout::from_size_align(len, page_size()) else {
        set_errno(libc::ENOMEM);
        return libc::MAP_FAILED;
    };
    // SAFETY: the layout has a non-zero size.
    let memory = unsafe { std::alloc::alloc_zeroed(layout) };
    if memory.is_null() {
        set_errno(libc::ENOMEM);
        return libc::MAP_FAILED;
    }
    if !anonymous {
        let mut filled = 0;
        while filled < len {
            // SAFETY: the destination is within the allocation.
            let read = unsafe {
                libc::pread(
                    fd,
                    memory.add(filled).cast(),
                    len - filled,
                    offset + filled as off_t,
                )
            };
            match read {
                0 => break, // past the end of the file: the rest stays zero, as a mapping's
                read if read > 0 => filled += read as usize,
                _ if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {}
                _ => {
                    let error = std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO);
                    // SAFETY: allocated just above with this layout.
                    unsafe { std::alloc::dealloc(memory, layout) };
                    set_errno(error);
                    return libc::MAP_FAILED;
                }
            }
        }
    }
    mappings()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(memory as usize, layout);
    memory.cast()
}

/// See the module's documentation.
///
/// # Safety
///
/// As `munmap(2)`: nothing may use the mapping afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn munmap(addr: *mut c_void, len: size_t) -> c_int {
    let _ = len;
    let layout = mappings()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&(addr as usize));
    match layout {
        Some(layout) => {
            // SAFETY: allocated by mmap above with this layout.
            unsafe { std::alloc::dealloc(addr.cast(), layout) };
            0
        }
        None => {
            set_errno(libc::EINVAL);
            -1
        }
    }
}

/// See the module's documentation.
#[unsafe(no_mangle)]
pub extern "C" fn mlock(_addr: *const c_void, _len: size_t) -> c_int {
    0
}

/// See the module's documentation.
#[unsafe(no_mangle)]
pub extern "C" fn munlock(_addr: *const c_void, _len: size_t) -> c_int {
    0
}

/// See the module's documentation.
#[unsafe(no_mangle)]
pub extern "C" fn fork() -> libc::pid_t {
    set_errno(libc::ENOSYS);
    -1
}
