//! The `kiln` and `kiln++` executables' `main` (one driver, two names, as
//! clang and clang++; spec/driver.md "Driver modes"), as a library
//! function so that a wrapper binary that registers an in-process back
//! end first (spec/driver.md "In-process back end": `kiln_hod`'s
//! `kiln++`) runs exactly what the stock binary runs.
use std::ffi::OsString;
use std::io::Write as _;

use kiln_sema::stack_guard::StackGuard;

/// Installs the internal-compiler-error hook first (spec/driver.md
/// "Internal compiler errors"), then runs the driver on the process's
/// command line and exits with its status; a panic anywhere unwinds back
/// here and becomes one report and its exit code.
pub fn main() -> ! {
    crate::process_started();
    crate::crash::install_hook();
    let (argv0, raw) = match decode_command_line(std::env::args_os()) {
        Ok(ok) => ok,
        Err((argv0, bad)) => {
            let prog = crate::args::program_basename(&argv0);
            let mut stderr = std::io::stderr().lock();
            for arg in bad {
                let _ = writeln!(
                    stderr,
                    "{prog}: error: command-line argument '{}' is not valid UTF-8",
                    arg.to_string_lossy()
                );
            }
            let _ = stderr.flush();
            crate::phase_report();
            std::process::exit(1);
        }
    };
    let code = match std::panic::catch_unwind(|| compile(&argv0, &raw)) {
        Ok(code) => code,
        Err(_) => crate::crash::report(&argv0, &raw),
    };
    crate::phase_report();
    std::process::exit(code);
}

/// Decodes the OS command line without panicking on non-UTF-8 bytes (WP-4728):
/// `argv[0]` is converted lossily (defaulting to `"kiln"` if absent) so
/// invocations through symlinks or directories with non-UTF-8 bytes still run;
/// any later non-UTF-8 argument is collected and returned as `Err`.
fn decode_command_line(
    mut args: impl Iterator<Item = OsString>,
) -> Result<(String, Vec<String>), (String, Vec<OsString>)> {
    let argv0 = args.next().map_or_else(|| "kiln".to_owned(), |s| s.to_string_lossy().into_owned());
    let mut raw = Vec::new();
    let mut bad = Vec::new();
    for arg in args {
        match arg.into_string() {
            Ok(s) => raw.push(s),
            Err(os) => bad.push(os),
        }
    }
    if bad.is_empty() { Ok((argv0, raw)) } else { Err((argv0, bad)) }
}

/// Compiles on a thread sized by `-fkiln-stack-size=` or the inherited
/// address-space limit (spec/sema-templates.md Q4). Template instantiation,
/// parsing and constant evaluation recurse with the program; the reservation is
/// virtual, so pages are touched only as deep as the program goes. The
/// stack guard installed first on that thread turns exhaustion into a
/// fatal diagnostic (§1 P4, §10.3). The program name (`argv[0]`) picks the
/// driver mode. A panic on the compile thread is re-raised here.
fn compile(argv0: &str, raw: &[String]) -> i32 {
    let prepared = crate::rsp::expand_cli_args(argv0, raw, &kiln_source::WorkDir::process());
    let size = crate::templ_opts::stack_size_of(prepared.as_ref().map_or(raw, |args| &args.words));
    let prog = std::path::Path::new(argv0)
        .file_name()
        .map_or_else(|| "kiln".to_owned(), |n| n.to_string_lossy().into_owned());
    let argv0 = argv0.to_owned();
    let spawned =
        std::thread::Builder::new().name("kiln".into()).stack_size(size).spawn(move || {
            StackGuard::install(size);
            crate::run_prepared_as(&argv0, prepared, crate::Io::std())
        });
    match spawned {
        Ok(h) => h.join().unwrap_or_else(|p| std::panic::resume_unwind(p)),
        // The stack is reserved up front, so a low address-space limit
        // (`ulimit -v`) fails here, before anything is compiled: say so
        // rather than exit silently (spec/driver.md "Compile thread").
        Err(e) => {
            eprintln!(
                "{prog}: error: cannot create the compile thread with a {size}-byte stack: {e} \
                 (lower it with -fkiln-stack-size=)"
            );
            70
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_empty_and_utf8() {
        assert_eq!(decode_command_line(std::iter::empty()), Ok(("kiln".to_owned(), Vec::new())));
        let args = ["clang++-19", "-c", "a.cpp"].into_iter().map(OsString::from);
        assert_eq!(
            decode_command_line(args),
            Ok(("clang++-19".to_owned(), vec!["-c".to_owned(), "a.cpp".to_owned()]))
        );
    }

    #[cfg(unix)]
    #[test]
    fn decode_non_utf8_argv0_and_later_args() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let os = |b: &[u8]| OsStr::from_bytes(b).to_os_string();
        assert_eq!(
            decode_command_line([os(b"/tmp/\xff/clang++-19"), os(b"--version")].into_iter()),
            Ok(("/tmp/\u{FFFD}/clang++-19".to_owned(), vec!["--version".to_owned()]))
        );
        assert_eq!(
            decode_command_line(
                [os(b"/tmp/\xff/clang++-19"), os(b"-c"), os(b"foo\xff.cpp"), os(b"-D\xfe")]
                    .into_iter()
            ),
            Err(("/tmp/\u{FFFD}/clang++-19".to_owned(), vec![os(b"foo\xff.cpp"), os(b"-D\xfe")]))
        );
    }
}
