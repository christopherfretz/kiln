//! Scratch directories for the driver integration tests.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Creates an empty scratch directory under Cargo's test output directory.
#[track_caller]
#[allow(dead_code, reason = "the module-cache tests choose their own base")]
pub fn scratch(name: &str) -> PathBuf {
    scratch_in(Path::new(env!("CARGO_TARGET_TMPDIR")), name)
}

/// Creates an empty scratch directory in an existing base directory.
#[track_caller]
pub fn scratch_in(base: &Path, name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let pid = std::process::id();
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("kiln-{name}-{pid}-{id}"));
        // Claim the directory atomically. A previous process with this PID
        // may have left it behind, or another process may be using it.
        match std::fs::create_dir(&dir) {
            Ok(()) => return dir,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => panic!("create scratch directory {}: {error}", dir.display()),
        }
    }
}
