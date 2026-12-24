//! The options of GCC that only a GCC driver's command may have
//! (spec/driver.md "Options of a GCC driver's command"): those that kiln does
//! what they ask for (WP-6267), and those that only choose how code is
//! generated, which it reads and ignores (WP-6144).

use std::cell::LazyCell;

use crate::codegen_flags::CodegenFlags;
use crate::compiler_identity::CommandProgram;
use crate::env::Environment;
use kiln_codegen::{LifetimeDse, StackReuse};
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

/// An option of GCC's that kiln does what it asks for. The table has it as
/// `honoured`, in these forms and values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Honoured {
    LifetimeDse(LifetimeDse),
    StackReuse(StackReuse),
}

impl Honoured {
    pub(crate) fn new(option: &str) -> Option<Self> {
        Some(match option {
            "-flifetime-dse" | "-flifetime-dse=2" => Self::LifetimeDse(LifetimeDse::BothEnds),
            "-flifetime-dse=1" => Self::LifetimeDse(LifetimeDse::AfterDestructor),
            "-fno-lifetime-dse" | "-flifetime-dse=0" => Self::LifetimeDse(LifetimeDse::Off),
            "-fstack-reuse=all" => Self::StackReuse(StackReuse::All),
            "-fstack-reuse=named_vars" => Self::StackReuse(StackReuse::NamedVars),
            "-fstack-reuse=none" => Self::StackReuse(StackReuse::None),
            _ => return None,
        })
    }

    /// The last one of a command wins.
    pub(crate) fn set(self, flags: &mut CodegenFlags) {
        match self {
            Self::LifetimeDse(value) => flags.lifetime_dse = value,
            Self::StackReuse(value) => flags.stack_reuse = value,
        }
    }
}

/// What a GCC driver's command means by an option kiln does not know.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum GccOption {
    /// Read, and done.
    Honoured(Honoured),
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
        let read = if let Some(honoured) = Honoured::new(option) {
            Some(GccOption::Honoured(honoured))
        } else if option != "--param" {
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

    /// The options as they are written that the row's forms take. `value`
    /// has the value 1.
    fn spellings_of(row: &[&str]) -> Vec<String> {
        let name = row[5];
        let form = |form: &str| match form {
            "plain" => name.to_owned(),
            "no" => format!("{}no-{}", &name[..2], &name[2..]),
            "value" => format!("{name}1"),
            _ => format!("{name}{}", form.strip_prefix("value=").unwrap()),
        };
        row[2].split(',').map(form).collect()
    }

    /// Every form that the table has as `honoured` is done, and nothing else.
    #[test]
    fn honoured_options() {
        let done = |option: &str| {
            Honoured::new(option).is_some()
                || CodegenFlags::default().parse_arg(option).is_some_and(|read| read.is_ok())
        };
        let (mut count, mut others) = (0, Vec::new());
        for row in rows() {
            match row[0] {
                "honoured" => {
                    for option in spellings_of(&row) {
                        assert!(done(&option) && !is_code_generation(&option), "{option}");
                        count += 1;
                    }
                }
                "ignored" => {
                    others.extend(
                        spellings_of(&row).into_iter().filter(|o| Honoured::new(o).is_some()),
                    );
                }
                _ => {}
            }
        }
        assert_eq!((count, others), (10, Vec::new()));
        for unknown in ["-flifetime-dse=", "-flifetime-dse=3", "-fstack-reuse=", "-fno-stack-reuse"]
        {
            assert_eq!(Honoured::new(unknown), None);
        }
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
                assert!(known && (verdict == "refused") == (form == "-"), "{row:?}");
            }
            assert!(matches!(verdict, "ignored" | "honoured" | "refused"), "{row:?}");
        }
    }

    #[test]
    fn spellings() {
        for ignored in
            ["-ftree-dse", "-fno-tree-dse", "--param=inline-unit-growth=40", "-mbranch-cost=3"]
        {
            assert!(is_code_generation(ignored), "{ignored}");
        }
        for unknown in [
            "",
            "-",
            "-fno-",
            "-ftree",
            "-ftree-ds",
            "-ftree-dse2",
            "-ftree-dse=1",
            "-fno-tree-dse=1",
            "-fno-no-tree-dse",
            "-f-tree-dse",
            "ftree-dse",
            "--param",
            "--param=",
            "--param=inline-unit-growth",
            "--param=inline-unit-growth=",
            "--param=made-up=1",
            "inline-unit-growth=40",
            "-mno-branch-cost=3",
            "-fmalloc-dce=",
            "-fmalloc-dce=1",
            "-fmalloc-dce=22",
            "-fmalloc-dce=2,",
            "-fmalloc-dce=value=2",
            // Done, so not ignored.
            "-ffinite-loops",
            "-fno-lifetime-dse",
            "-fstack-reuse=all",
            "ignored",
        ] {
            assert!(!is_code_generation(unknown), "{unknown}");
        }
    }
}
