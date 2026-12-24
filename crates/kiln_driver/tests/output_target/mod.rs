//! What a test puts at an output path that is not a regular file, and
//! how it runs a compiler that writes there. Everything lies in the
//! test's scratch directory: no test names a device.
#![allow(dead_code, reason = "each test program uses its own part")]

use std::fs::File;
use std::os::unix::fs::{FileTypeExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

/// A FIFO at a path, read by a thread from before the compile starts.
pub struct Fifo {
    path: PathBuf,
    /// Open for reading and writing, so that no writer waits for a reader
    /// and the reader sees no end between two writers.
    keep: File,
    reader: JoinHandle<Vec<u8>>,
}

impl Fifo {
    pub fn new(path: &Path) -> Fifo {
        let status = Command::new("mkfifo").arg(path).status().unwrap();
        assert!(status.success(), "mkfifo {}", path.display());
        let keep = File::options().read(true).write(true).open(path).unwrap();
        let from = path.to_owned();
        let (opened, wait) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut f = File::open(from).unwrap();
            opened.send(()).unwrap();
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut bytes).unwrap();
            bytes
        });
        wait.recv().unwrap();
        Fifo { path: path.to_owned(), keep, reader }
    }

    /// Everything written to the FIFO, which is still at its path.
    #[track_caller]
    pub fn finish(self) -> Vec<u8> {
        assert!(
            std::fs::symlink_metadata(&self.path).is_ok_and(|m| m.file_type().is_fifo()),
            "{} is no longer a FIFO",
            self.path.display()
        );
        drop(self.keep);
        self.reader.join().unwrap()
    }
}

/// Whether `path` itself is a symbolic link.
pub fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink())
}

/// Makes `path` a file that says OLD and that nobody may write; `false`
/// if this user may write it all the same, as root may. The part of a
/// test that needs the refusal is then skipped: it runs only as an
/// ordinary user.
pub fn read_only(path: &Path) -> bool {
    std::fs::write(path, "OLD").unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o444)).unwrap();
    let refused = File::options().write(true).open(path).is_err();
    if !refused {
        eprintln!("skipping: root may write a read-only file");
    }
    refused
}

/// Runs `cmd` for at most two minutes: a compiler that waits on a FIFO
/// fails the test, and is freed when the test program ends.
#[track_caller]
pub fn output(cmd: &mut Command) -> Output {
    let child =
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let (done, wait) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(child.wait_with_output());
    });
    let Ok(result) = wait.recv_timeout(Duration::from_mins(2)) else {
        panic!("still running after two minutes: {cmd:?}");
    };
    result.unwrap()
}
