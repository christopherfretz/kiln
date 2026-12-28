//! The options of GCC that only a GCC driver's command may have
//! (spec/driver.md "Options of a GCC driver's command", WP-6144): those that
//! kiln does what they ask for, and those that it reads and ignores.

use std::cell::LazyCell;

use crate::codegen_flags::{CodegenFlags, MAX_FUNCTION_ALIGN};
use crate::compiler_identity::CommandProgram;
use crate::env::Environment;
use kiln_codegen::{LifetimeDse, StackReuse};
use kiln_source::WorkDir;

/// Every option GCC lists, classified; `scripts/gen-gcc-options.py` writes
/// it and its header explains the columns.
const TABLE: &str = include_str!("gcc_options.txt");

/// Whether `option`, one word (`--param=<name>=<value>` for a parameter),
/// is a spelling the table says to ignore, and then whether with a limit. It
/// is asked only for an option kiln does not know, so the file is searched
/// from its start.
fn ignored(option: &str) -> Option<bool> {
    // The name ends with the first `=`, for a parameter with the second.
    let start = if option.starts_with("--param=") { "--param=".len() } else { 0 };
    let positive;
    let mut value = None;
    let (name, form) = match option[start..].find('=') {
        Some(at) if start + at + 1 == option.len() => return None,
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
    let row = TABLE.lines().find(|line| line.rsplit(' ').next() == Some(name))?;
    let mut forms = row.strip_prefix("ignored ")?.split(' ').nth(1)?.split(',');
    forms.find_map(|f| {
        let plain = f.strip_suffix(":limit");
        taken(plain.unwrap_or(f)).then_some(plain.is_some())
    })
}

/// Whether `option` is ignored with a limit that is named: a program can tell
/// that kiln does not do what it asks for (`docs/KNOWN_ISSUES.md` "Flags and
/// attributes"), but it stands on whole builds, which a refusal would stop.
pub(crate) fn has_limit(option: &str) -> bool {
    ignored(option) == Some(true)
}

/// An option of GCC's that kiln does what it asks for. The table has it as
/// `honoured`, with those that kiln has for every program
/// ([`CodegenFlags::parse_arg`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Honoured {
    /// `-falign-functions=<n>:<m>[:<n2>[:<m2>]]`, `<n>`. GCC aligns to it
    /// when that takes fewer than `<m>` bytes, kiln always.
    AlignFunctions(u32),
    /// `-f[no-]lifetime-dse[=<n>]`.
    LifetimeDse(LifetimeDse),
    /// `-malign-functions=<exponent>`, the alignment in bytes.
    MalignFunctions(u32),
    /// `-fstack-reuse=<v>`.
    StackReuse(StackReuse),
}

impl Honoured {
    pub(crate) fn new(option: &str) -> Option<Self> {
        if let Some(value) = option.strip_prefix("-falign-functions=") {
            let numbers: Option<Vec<u32>> = value.split(':').map(|n| n.parse().ok()).collect();
            let numbers = numbers?;
            let valid = (2..=4).contains(&numbers.len())
                && numbers.iter().all(|&n| n <= MAX_FUNCTION_ALIGN);
            return valid.then(|| Self::AlignFunctions(numbers[0]));
        }
        if let Some(value) = option.strip_prefix("-malign-functions=") {
            let exponent = value.parse::<u32>().ok().filter(|&exponent| exponent <= 16)?;
            return Some(Self::MalignFunctions(1 << exponent));
        }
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
            Self::AlignFunctions(bytes) => flags.align_functions = Some(bytes),
            Self::MalignFunctions(bytes) => flags.malign_functions = Some(bytes),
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
    /// A GCC-only warning setting is inert. A negative setting for an unknown
    /// name is inert too, but enabling an unknown warning is a driver error.
    pub(crate) fn ignore_warning(&self, warning: &str, compat: u32) -> Option<bool> {
        let negative = warning.starts_with("no-");
        let option = warning.strip_prefix("no-").unwrap_or(warning);
        // Policy switches and aliases are interpreted by kiln_diag.
        if matches!(
            option,
            "system-headers"
                | "everything"
                | "error"
                | "error-implicit-function-declaration"
                | "format=0"
        ) || option.starts_with("fatal-errors")
        {
            return None;
        }
        let name = option.strip_prefix("error=").unwrap_or(option);
        if name.is_empty() || kiln_diag::Group::is_known_name_at(name, compat) || !*self.is_gcc {
            return None;
        }
        let mut names = include_str!("gcc_warnings.txt").lines().skip(1);
        let known = |listed: &str| {
            if let Some(base) = listed.strip_suffix('=') {
                name == base || name.strip_prefix(listed).is_some_and(|value| !value.is_empty())
            } else {
                name == listed
            }
        };
        Some(negative || names.any(known))
    }

    /// The meaning of `option`, which kiln does not know, with `next` after
    /// it. `None`: it stays unknown.
    pub(crate) fn read(&self, option: &str, next: Option<&str>) -> Option<GccOption> {
        let read = if let Some(honoured) = Honoured::new(option) {
            Some(GccOption::Honoured(honoured))
        } else if option != "--param" {
            ignored(option).map(|_| GccOption::Ignored(option.to_owned()))
        } else if let Some(value) = next {
            ignored(&format!("--param={value}"))
                .map(|_| GccOption::IgnoredWithNext(format!("--param {value}")))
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
                        let form = form.strip_suffix(":limit").unwrap_or(form);
                        form == "no" && !name.ends_with('=')
                            || name.ends_with('=')
                                && form
                                    .strip_prefix("value=")
                                    .is_some_and(|value| !value.is_empty())
                    }
                };
                assert!(known && (verdict == "refused") == (form == "-"), "{row:?}");
            }
            assert!(matches!(verdict, "ignored" | "honoured" | "refused"), "{row:?}");
        }
    }

    /// The options as they are written that the row's forms take. `value`
    /// has the value 1.
    fn spellings_of(row: &[&str]) -> Vec<String> {
        let name = row[5];
        let form = |form: &str| match form.strip_suffix(":limit").unwrap_or(form) {
            "plain" => name.to_owned(),
            "no" => format!("{}no-{}", &name[..2], &name[2..]),
            "value" => format!("{name}1"),
            form => format!("{name}{}", form.strip_prefix("value=").unwrap()),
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
        let mut count = 0;
        for row in rows().filter(|row| row[0] != "refused") {
            for option in spellings_of(&row) {
                if row[0] == "honoured" {
                    assert!(done(&option) && ignored(&option).is_none(), "{option}");
                    count += 1;
                } else {
                    assert_eq!(Honoured::new(&option), None, "{option}");
                }
            }
        }
        assert_eq!(count, 14);
        for (option, bytes) in [
            ("-falign-functions=64:32", Some(64)),
            ("-falign-functions=20:0:8:4", Some(32)),
            ("-falign-functions=65536:65536", Some(65536)),
            ("-falign-functions=0:0", None),
            ("-malign-functions=0", None),
            ("-malign-functions=16", Some(65536)),
        ] {
            let mut flags = CodegenFlags::default();
            Honoured::new(option).unwrap().set(&mut flags);
            assert_eq!(flags.function_align(), bytes, "{option}");
        }
        for unknown in [
            "-falign-functions",
            "-falign-functions=",
            "-falign-functions=64:x",
            "-falign-functions=64:65537",
            "-falign-functions=8:7:6:5:4",
            "-malign-functions=17",
            "-malign-functions=-1",
            "-flifetime-dse=",
            "-flifetime-dse=3",
            "-fstack-reuse=",
            "-fno-stack-reuse",
        ] {
            assert_eq!(Honoured::new(unknown), None, "{unknown}");
        }
    }

    /// What `-v` points at a limit for.
    #[test]
    fn limits() {
        let taken = rows().filter(|row| row[0] != "refused");
        let limited: Vec<String> =
            taken.flat_map(|row| spellings_of(&row)).filter(|option| has_limit(option)).collect();
        assert_eq!(limited, ["-fno-aggressive-loop-optimizations"]);
    }

    #[test]
    fn spellings() {
        for option in
            ["-ftree-dse", "-fno-tree-dse", "--param=inline-unit-growth=40", "-mbranch-cost=3"]
        {
            assert!(ignored(option).is_some(), "{option}");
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
            assert!(ignored(unknown).is_none(), "{unknown}");
        }
    }
}
