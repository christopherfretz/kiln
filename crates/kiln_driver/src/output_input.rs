//! An output that is an input of the same run, by its name or through a
//! link (WP-6019; spec/driver.md "Output, diagnostics, exit status"):
//! found before any output is opened, for every kind of output, so that no
//! source is overwritten by what is made from it.

use std::path::Path;

use crate::args::{Action, Args, AsmKind, HeaderUnitLookup, Input};
use crate::codegen_cmd::{self, Phase};
use crate::constexpr_opts::ProfileOut;
use crate::deps::{DepDest, dep_destination};
use crate::toolchain::Toolchain;
use crate::{pch, pch_snapshot, pp_cmd, time_trace};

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

/// The first output of the run's jobs that is one of the command line's
/// input files, as (output, input), both as the command line names them.
/// `inputs` are the inputs of these jobs. Costs one `stat` per output, and
/// one per input only where an output is there already.
pub(crate) fn clash(args: &Args, tc: &Toolchain, inputs: &[&Input]) -> Option<(String, String)> {
    let outputs: Vec<(String, FileId)> = outputs(args, inputs)
        .into_iter()
        .filter_map(|o| regular_file(&args.fs_path(&o)).map(|id| (o, id)))
        .collect();
    if outputs.is_empty() {
        return None;
    }
    // Every input, not only those of these jobs: a `-fmodule-header` run
    // has its jobs in groups.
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
        let Some(path) = found else { continue };
        let Some(id) = regular_file(&args.fs_path(&path)) else { continue };
        if let Some((output, _)) = outputs.iter().find(|(_, o)| *o == id) {
            return Some((output.clone(), path));
        }
    }
    None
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

/// The paths the jobs of `inputs` write to, named on the command line or
/// derived from it.
fn outputs(args: &Args, inputs: &[&Input]) -> Vec<String> {
    let compiles =
        matches!(args.action, Action::Compile | Action::Link) && args.deps.only.is_none();
    // `-MJ -` is a file of that name; elsewhere `-` is standard output.
    let mut out: Vec<String> = args.deps.cdb_fragment.iter().cloned().collect();
    let mut add = |path: String| {
        if path != "-" {
            out.push(path);
        }
    };
    if args.deps.only.is_some() {
        if let Some(path) = args.deps.file.as_ref().or(args.output.as_ref()) {
            add(path.clone());
        }
    } else if let Some(path) = args.output.as_ref().filter(|_| !compiles)
        && writes_output(args, inputs)
    {
        // `-c` and a link: below.
        add(path.clone());
    }
    if let Some(path) = &args.constexpr.report {
        add(path.clone());
    }
    if let Some(ProfileOut::File(path)) = &args.constexpr.profile {
        add(path.clone());
    }
    let phase = Phase::of(args);
    let is_unit = |i: &Input| compiles && args.header_unit_of(i).is_some();
    let links = compiles
        && phase == Phase::Link
        && inputs.iter().any(|i| !is_unit(i) && !pch::is_producer(args, i));
    if links {
        add(args.output.clone().unwrap_or_else(|| "a.out".to_owned()));
    }
    let traces = time_trace::settings(args).ok().flatten().is_some();
    for input in inputs {
        let unit = is_unit(input);
        let producer = !unit && pch::is_producer(args, input);
        let source = compiles && !unit && !producer;
        if source && !codegen_cmd::is_source(input) {
            // `-c a.o -o a.o`: unused, nothing is written.
            continue;
        }
        // The job's main output, as `time_trace::path` wants it; written
        // under this name except by a link, which makes a temporary.
        let main = if args.deps.only.is_some() {
            None
        } else if args.action == Action::Precompile || unit {
            // A module file given as input writes none.
            (!is_module_file(args, input)).then(|| pp_cmd::precompile_output(args, &input.path))
        } else if producer {
            Some(pch::output_path(args, input, links))
        } else if !source {
            None
        } else if input.asm.is_some() && matches!(phase, Phase::IrText | Phase::Assembly) {
            // Preprocessed (`.S`) or unused (`.s`).
            args.output.clone().filter(|_| input.asm == Some(AsmKind::Cpp))
        } else if phase == Phase::Link {
            Some(codegen_cmd::default_output(&input.path, Phase::Object))
        } else {
            Some(
                args.output
                    .clone()
                    .unwrap_or_else(|| codegen_cmd::default_output(&input.path, phase)),
            )
        };
        if traces && !unit && input.asm != Some(AsmKind::Plain) {
            let phase = compiles.then_some(phase);
            let main = main.as_ref().or(args.output.as_ref()).map_or("-", String::as_str);
            add(time_trace::path(args, phase, &input.path, main));
        }
        if let Some(main) = main.filter(|_| !source || phase != Phase::Link) {
            add(main);
        }
        if args.deps.side.is_some()
            && let DepDest::File(path) = dep_destination(args, &input.path)
        {
            add(path);
        }
        if source && input.asm.is_none() {
            if args.module_output.is_some()
                && !is_module_file(args, input)
                && let Some(path) = pp_cmd::module_output_path(args, &input.path)
            {
                add(path);
            }
            if args.debug.split() {
                add(codegen_cmd::dwo_name(args, &input.path));
            }
            if args.coverage.gcov_notes() {
                add(codegen_cmd::gcov_notes_file(args, &input.path));
            }
        }
    }
    out
}

/// A module file as input, which `-fmodule-output` leaves alone
/// (`m.pcm -fmodule-output` names it again).
fn is_module_file(args: &Args, input: &Input) -> bool {
    Path::new(&input.path).extension().is_some_and(|e| e == "pcm")
        && crate::is_module_file_input(args, input)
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
