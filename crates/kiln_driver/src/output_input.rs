//! An output that is an input of the same run, by its name or through a
//! link (WP-6019, WP-6287; spec/driver.md "Output, diagnostics, exit
//! status"). Every writer of an output asks [`InputFiles::check`] with the
//! path it is about to open, and the driver asks it for a child process
//! ([`crate::link::Command::outputs`]): no list of the names the jobs will
//! choose is made anywhere, since such a list can differ from them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kiln_diag::{Diag, DiagEngine, DiagId};
use kiln_source::Span;

use crate::args::{Action, Args, AsmKind, HeaderUnitLookup, Input};
use crate::toolchain::Toolchain;
use crate::{pch_snapshot, pp_cmd};

/// What tells two files apart: a regular file's device and inode.
#[cfg(unix)]
type FileId = (u64, u64);
/// What tells two files apart: a regular file's canonical path.
#[cfg(not(unix))]
type FileId = std::path::PathBuf;

/// The regular file at `path`, through links; `None` for anything else: a
/// device (`-x c++ /dev/null -o /dev/null` is a usual probe), a FIFO, a
/// directory, no file.
fn regular_file(path: &Path) -> Option<FileId> {
    let m = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        Some((m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = m;
        std::fs::canonicalize(path).ok()
    }
}

/// The regular files among the command line's inputs, each with the name
/// an error gives it. Shared by every copy of the run's [`Args`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputFiles(Arc<Vec<(FileId, String)>>);

impl InputFiles {
    /// The input files of `args`: all of them, whichever job reads them (a
    /// `-fmodule-header` run has its jobs in groups). A header that is
    /// looked up is compared as the file its job finds. Costs one `stat`
    /// per input.
    pub(crate) fn of(args: &Args, tc: &Toolchain) -> InputFiles {
        let mut files = Vec::new();
        for input in args.inputs.iter().filter(|i| i.path != "-") {
            let angled = match args.header_unit_of(input) {
                Some(HeaderUnitLookup::User) => Some(false),
                Some(HeaderUnitLookup::System) => Some(true),
                _ => None,
            };
            let found = match angled {
                Some(angled) => pp_cmd::module_header_path(args, tc, &input.path, angled),
                None => Some(input.path.clone()),
            };
            // A header that is not found is its own job's error.
            let Some(path) = found else { continue };
            if let Some(id) = regular_file(&args.fs_path(&path)) {
                files.push((id, path));
            }
        }
        InputFiles(Arc::new(files))
    }

    /// The file `path`, named from the process's working directory.
    pub(crate) fn one(path: &str) -> InputFiles {
        let id = regular_file(Path::new(path));
        InputFiles(Arc::new(id.map(|id| (id, path.to_owned())).into_iter().collect()))
    }

    /// The files of every one of `sets`: the commands of a scan.
    pub(crate) fn all(sets: impl IntoIterator<Item = InputFiles>) -> InputFiles {
        InputFiles(Arc::new(sets.into_iter().flat_map(|s| s.0.to_vec()).collect()))
    }

    /// Whether `path`, as the caller is about to open it for writing (or
    /// to remove it), may be: `Err` with the reason when it is an input.
    /// Costs one `stat` when there are inputs.
    pub(crate) fn check(&self, path: &Path) -> Result<(), String> {
        if self.0.is_empty() {
            return Ok(());
        }
        let Some(id) = regular_file(path) else { return Ok(()) };
        match self.0.iter().find(|(i, _)| *i == id) {
            Some((_, input)) => Err(format!("it is the input file {input}")),
            None => Ok(()),
        }
    }
}

impl Args {
    /// [`InputFiles::check`] of `path`, a path of the command line or
    /// derived from it.
    pub(crate) fn check_output(&self, path: &str) -> Result<(), String> {
        self.input_files.check(&self.fs_path(path))
    }

    /// Writes the trial log of `-fkiln-discard-trials-log=`: its path as
    /// named (this switch has no working directory) and its text. An error
    /// if that is an input.
    pub(crate) fn write_discard_log(
        &self,
        log: Option<&(PathBuf, String)>,
        engine: &DiagEngine<'_>,
    ) {
        let Some((path, text)) = log else { return };
        if let Err(why) = self.input_files.check(path) {
            Diag::new(DiagId::drv_cannot_open_output, Span::INVALID)
                .arg(path.display())
                .arg(why)
                .emit(engine);
            return;
        }
        let _ = std::fs::write(path, text);
    }
}

/// Whether a run that is not compiled (`-E`, `-M`, `-fsyntax-only`, ...)
/// writes to `-o`: `-fsyntax-only` only a dump or the text of a `.S`. A
/// plain one leaves the path alone, as clang.
pub(crate) fn writes_output(args: &Args, inputs: &[&Input]) -> bool {
    args.action != Action::SyntaxOnly
        || args.deps.only.is_some()
        || pch_snapshot::dump_option(args).is_some()
        || inputs.iter().any(|i| i.asm == Some(AsmKind::Cpp))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Configure scripts compile the null device onto itself: it is no
    /// input that an output could overwrite.
    #[test]
    fn only_regular_files_are_compared() {
        assert_eq!(regular_file(Path::new("/dev/null")), None);
        assert_eq!(regular_file(Path::new(env!("CARGO_MANIFEST_DIR"))), None);
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert!(regular_file(&file).is_some());
        let again = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/../Cargo.toml");
        assert_eq!(regular_file(&file), regular_file(&again));
    }
}
