//! Scratch directories for the driver integration tests.

use std::ffi::OsStr;
use std::io::ErrorKind;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Owns a scratch directory until the test finishes. A panic preserves
/// the directory for inspection.
#[derive(Debug)]
pub struct ScratchDir(PathBuf);

impl Deref for ScratchDir {
    type Target = PathBuf;

    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

// Borrow the guard when passing its path to filesystem or process APIs.
impl AsRef<Path> for &ScratchDir {
    fn as_ref(&self) -> &Path {
        self.0.as_path()
    }
}

impl AsRef<OsStr> for &ScratchDir {
    fn as_ref(&self) -> &OsStr {
        self.0.as_os_str()
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        if !std::thread::panicking()
            && let Err(error) = std::fs::remove_dir_all(&self.0)
            && error.kind() != ErrorKind::NotFound
        {
            panic!("remove scratch directory {}: {error}", self.0.display());
        }
    }
}

/// Creates an empty scratch directory under Cargo's test output directory.
#[track_caller]
#[must_use = "keep the scratch directory alive while using its paths"]
#[allow(dead_code, reason = "the module-cache tests choose their own base")]
pub fn scratch(name: &str) -> ScratchDir {
    scratch_in(Path::new(env!("CARGO_TARGET_TMPDIR")), name)
}

/// Creates an empty scratch directory in an existing base directory.
#[track_caller]
#[must_use = "keep the scratch directory alive while using its paths"]
pub fn scratch_in(base: &Path, name: &str) -> ScratchDir {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let pid = std::process::id();
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("kiln-{name}-{pid}-{id}"));
        // Claim the directory atomically. A previous process with this PID
        // may have left it behind, or another process may be using it.
        match std::fs::create_dir(&dir) {
            Ok(()) => return ScratchDir(dir),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => panic!("create scratch directory {}: {error}", dir.display()),
        }
    }
}
