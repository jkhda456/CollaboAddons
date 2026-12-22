// net_locked (guest.sh): libc is the guest's (its ABI: a 64-bit time_t, musl's 140-byte sigaction,
// not crates.io's WALI layout), and rustix of both lines, from the patched trees, works.
fn main() {
    println!(
        "time_t {}, sigaction {}",
        std::mem::size_of::<libc::time_t>(),
        std::mem::size_of::<libc::sigaction>()
    );
    let st = rustix::fs::stat("/").expect("stat /");
    let st1 = rustix1::fs::stat("/").expect("stat / (rustix 1)");
    let dir = rustix1::fs::FileType::from_raw_mode(st1.st_mode as _) == rustix1::fs::FileType::Directory;
    println!("stat /: dir {dir}, same inode {}", st.st_ino as u64 == st1.st_ino as u64);
    let t = rustix1::time::clock_gettime(rustix1::time::ClockId::Monotonic);
    println!("clock: {}", t.tv_sec >= 0);
}
