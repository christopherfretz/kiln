//! The options of GCC that a GCC driver's command may have and that kiln
//! reads and ignores (spec/driver.md "Options of a GCC driver's command",
//! WP-6144): those that only choose how code is generated.

use std::cell::LazyCell;

use crate::compiler_identity::CommandProgram;
use crate::env::Environment;
use kiln_source::WorkDir;

/// Every option GCC lists, classified; `scripts/gen-gcc-options.py` writes
/// it and its header explains the columns.
const TABLE: &str = include_str!("gcc_options.txt");

/// Whether `option`, one word (`--param=<name>=<value>` for a parameter),
/// is a spelling the table says to ignore. It is asked only for an option
/// kiln does not know, so the file is searched from its start.
fn is_code_generation(option: &str) -> bool {
    // The name ends with the first `=`, for a parameter with the second.
    let start = if option.starts_with("--param=") { "--param=".len() } else { 0 };
    let positive;
    let mut value = None;
    let (name, form) = match option[start..].find('=') {
        Some(at) if start + at + 1 == option.len() => return false,
        Some(at) => {
            value = Some(&option[start + at + 1..]);
            (&option[..=start + at], "value")
        }
        None if option.starts_with("-fno-") || option.starts_with("-mno-") => {
            positive = format!("{}{}", &option[..2], &option["-fno-".len()..]);
            (positive.as_str(), "no")
        }
        None => (option, "plain"),
    };
    // `value` is every value, `value=<v>` that one.
    let taken = |f: &str| f == form || value.is_some_and(|v| f.strip_prefix("value=") == Some(v));
    TABLE.lines().filter(|line| !line.starts_with('#')).any(|line| {
        let mut columns = line.split(' ');
        columns.next() == Some("ignored")
            && columns.nth(1).is_some_and(|forms| forms.split(',').any(taken))
            && columns.nth(2) == Some(name)
    })
}

/// Whether `option`, one that is ignored, is a spelling of GCC's promise to
/// keep the stores around an object's lifetime. It is the exception to the
/// rule that no program can tell: kiln does not keep the promise for a
/// replaced global `operator new` or `operator delete`
/// (`docs/KNOWN_ISSUES.md` "Flags and attributes").
pub(crate) fn has_limit(option: &str) -> bool {
    matches!(option, "-fno-lifetime-dse" | "-flifetime-dse=0" | "-flifetime-dse=1")
}

/// What a GCC driver's command means by an option kiln does not know.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum GccOption {
    /// Read and ignored, as written.
    Ignored(String),
    /// The same, and the next word was its value.
    IgnoredWithNext(String),
    /// `--param` at the end of the command.
    MissingValue,
}

/// The program of a command, looked at when the first option needs it.
pub(crate) struct GccOptions<F: FnOnce() -> bool> {
    is_gcc: LazyCell<bool, F>,
}

/// The options of the command of `argv0`, started in `directory` with the
/// environment `env`.
pub(crate) fn of_command<'a>(
    argv0: &'a str,
    directory: &'a WorkDir,
    env: &'a Environment,
) -> GccOptions<impl FnOnce() -> bool + 'a> {
    GccOptions {
        is_gcc: LazyCell::new(move || {
            let program = CommandProgram::new(argv0, directory, env);
            crate::gcc_selection::is_gcc_driver(argv0, &program)
        }),
    }
}

impl<F: FnOnce() -> bool> GccOptions<F> {
    /// The meaning of `option`, which kiln does not know, with `next` after
    /// it. `None`: it stays unknown.
    pub(crate) fn read(&self, option: &str, next: Option<&str>) -> Option<GccOption> {
        let read = if option != "--param" {
            is_code_generation(option).then(|| GccOption::Ignored(option.to_owned()))
        } else if let Some(value) = next {
            is_code_generation(&format!("--param={value}"))
                .then(|| GccOption::IgnoredWithNext(format!("--param {value}")))
        } else {
            Some(GccOption::MissingValue)
        };
        read.filter(|_| *self.is_gcc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> impl Iterator<Item = Vec<&'static str>> {
        TABLE.lines().filter(|line| !line.starts_with('#')).map(|line| line.split(' ').collect())
    }

    /// The file is what the script writes: six columns, sorted, each name
    /// once and in the form that is looked up.
    #[test]
    fn table_is_well_formed() {
        let mut last = "";
        for row in rows() {
            let [verdict, rule, forms, x86, arm, name] = row[..] else { panic!("{row:?}") };
            assert!(last < name, "{last} is before {name}");
            last = name;
            assert!(!rule.is_empty());
            assert!(!name.starts_with("-fno-") && !name.starts_with("-mno-"), "{name}");
            assert!(x86 != "-" || arm != "-", "{name}: no version lists it");
            for form in forms.split(',') {
                let known = match form {
                    "plain" | "no" => !name.ends_with('='),
                    "value" => name.ends_with('='),
                    "-" => verdict == "refused",
                    _ => {
                        name.ends_with('=')
                            && form.strip_prefix("value=").is_some_and(|value| !value.is_empty())
                    }
                };
                assert!(known && (verdict == "ignored") == (form != "-"), "{row:?}");
            }
            assert!(matches!(verdict, "ignored" | "refused"), "{row:?}");
        }
    }

    #[test]
    fn spellings() {
        for ignored in [
            "-flifetime-dse",
            "-fno-lifetime-dse",
            "-flifetime-dse=1",
            "--param=inline-unit-growth=40",
            "-mbranch-cost=3",
            "-ffinite-loops",
            "-fstack-reuse=all",
        ] {
            assert!(is_code_generation(ignored), "{ignored}");
        }
        for unknown in [
            "",
            "-",
            "-fno-",
            "-flifetime",
            "-flifetime-ds",
            "-flifetime-dse2",
            "-flifetime-dse=",
            "-fno-lifetime-dse=1",
            "-fno-no-lifetime-dse",
            "-f-lifetime-dse",
            "flifetime-dse",
            "--param",
            "--param=",
            "--param=inline-unit-growth",
            "--param=inline-unit-growth=",
            "--param=made-up=1",
            "inline-unit-growth=40",
            "-mno-branch-cost=3",
            "-fno-finite-loops",
            "-fstack-reuse",
            "-fstack-reuse=",
            "-fstack-reuse=al",
            "-fstack-reuse=all,",
            "-fstack-reuse=value=all",
            "-fstack-reuse=none",
            "ignored",
        ] {
            assert!(!is_code_generation(unknown), "{unknown}");
        }
    }
}
