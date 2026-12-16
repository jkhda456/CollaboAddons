//! Starting programs in the guest, which has `posix_spawn` but no `fork`.
//!
//! std starts a program with `posix_spawn` unless something has to run in the child before exec
//! (`pre_exec`, which the spawns in codex do without in the guest) or the program is a bare name
//! while the child's `PATH` differs from the parent's: `posix_spawnp` would search the parent's,
//! so std forks and searches in the child instead. [`resolve_program`] does that search first.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;

/// `program` as std can start it with `posix_spawn`: a bare name is looked up in `path` (the
/// child's PATH) as execvp would. A name found nowhere becomes a path under the first directory,
/// so that starting it fails with "No such file or directory", as it would have.
pub fn resolve_program(program: PathBuf, path: Option<&str>) -> PathBuf {
    let Some(path) = path else { return program };
    let name = program.as_os_str().as_encoded_bytes();
    if name.is_empty() || name.contains(&b'/') {
        return program;
    }
    let directories: Vec<PathBuf> = std::env::split_paths(path)
        .map(|directory| {
            if directory.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                directory
            }
        })
        .collect();
    for directory in &directories {
        let candidate = directory.join(&program);
        if is_executable(&candidate) {
            return candidate;
        }
    }
    directories
        .first()
        .map_or(program.clone(), |directory| directory.join(&program))
}

fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn a_bare_name_is_looked_up_in_the_childs_path() {
        assert_eq!(
            resolve_program(PathBuf::from("sh"), Some("/nonexistent:/bin")),
            PathBuf::from("/bin/sh")
        );
        assert_eq!(
            resolve_program(PathBuf::from("no-such-program"), Some("/nonexistent:/bin")),
            PathBuf::from("/nonexistent/no-such-program")
        );
        assert_eq!(resolve_program(PathBuf::from("sh"), None), PathBuf::from("sh"));
        assert_eq!(
            resolve_program(PathBuf::from("./run.sh"), Some("/bin")),
            PathBuf::from("./run.sh")
        );
    }
}
