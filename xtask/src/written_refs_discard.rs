//! `cargo xtask written-refs discard-check`: the two-pass check of the
//! discarded-only marks (spec/ast.md §18.14.14, WP-5127).
//!
//! Each input is compiled twice with `-fsyntax-only -fkiln-written-ref-keys
//! -fkiln-dump-written-refs`: first with `-fkiln-discard-trials-log=<log>`,
//! which records every overload trial as discarded or viable, then with
//! `-fkiln-discard-trials-skip=<log>`, which skips every trial that was
//! discarded and never viable. A key the first pass marks must be absent
//! from the second: one that is still there is an over-mark, and the check
//! fails. A key that vanishes without a mark is an under-mark, a loss of
//! precision only, and is counted.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use crate::util::process;
use crate::util::{Profile, build_kiln_with, isolate_caches, repo_root, target_dir};

pub(crate) const USAGE: &str = "\
Subcommand `discard-check`:
  The two-pass check of the discarded-only marks (spec/ast.md §18.14.14).
  Each input is compiled with `-fkiln-discard-trials-log=` and then with
  `-fkiln-discard-trials-skip=`; a key the first pass marks must be absent
  from the second. Fails on any over-mark or verifier error.

  <input>...             .cpp files or directories; a test's `//@ std:` and
                         `//@ args:` lines are honoured, a test with `pch:`,
                         `module:`, `aux-file:` or `requires:` is skipped
                         (default: tests/conformance/written_refs/discard-mark-*.cpp)
  --std <s>              standard of an input without `//@ std:` (default c++20)
  --compat <n>           adds `-fclang-compat=<n>` to every compile
  --stdcxx               adds a unit including <bits/stdc++.h>
  --llvm-support <rel>   adds an LLVM 19 lib/Support file (e.g.
                         lib/Support/FileOutputBuffer.cpp) with the census's
                         flags (KILN_LLVM19_SRC, KILN_LLVM19_BUILD)
  --flag <f>             adds <f> to every compile (repeatable)
  --compiler <path>      kiln++ binary (default: builds kiln_driver)
  --profile <p>          debug (default), harness or release
  --timeout <secs>       per-compile timeout in seconds (default: 600)
";

/// One unit to check: a display name, the file and its flags.
struct Unit {
    name: String,
    file: PathBuf,
    flags: Vec<String>,
}

/// The two-pass counts of one unit.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct PassCounts {
    pub keys1: usize,
    pub keys2: usize,
    pub marked: usize,
    pub over: Vec<String>,
    pub under: usize,
}

/// The key headers and the marked keys of a written-reference dump.
fn parse_dump(dump: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut keys = BTreeSet::new();
    let mut marked = BTreeSet::new();
    for line in dump.lines() {
        let Some(body) = line.strip_prefix("keys  key=") else { continue };
        if let Some((key, _)) = body.split_once(" discarded-only=") {
            marked.insert(key.to_owned());
        } else if body.contains(" unaccounted=")
            && let Some((key, _)) = body.rsplit_once(" rows=")
        {
            keys.insert(key.to_owned());
        }
    }
    (keys, marked)
}

/// Compares the first pass's dump with the second's.
pub(crate) fn compare(first: &str, second: &str) -> PassCounts {
    let (k1, m1) = parse_dump(first);
    let (k2, _) = parse_dump(second);
    let over = m1.intersection(&k2).cloned().collect();
    let under = k1.difference(&k2).filter(|k| !m1.contains(*k)).count();
    PassCounts { keys1: k1.len(), keys2: k2.len(), marked: m1.len(), over, under }
}

/// The flags of a conformance test from its `//@` lines, or `None` when
/// the test cannot be compiled alone.
fn test_flags(src: &str, default_std: &str) -> Option<Vec<String>> {
    let mut flags = Vec::new();
    let mut std = None;
    for line in src.lines().take(40) {
        let Some(rest) = line.trim().strip_prefix("//@") else { continue };
        let rest = rest.trim();
        if let Some(v) = rest.strip_prefix("expect:") {
            if v.trim() != "compile-ok" {
                return None;
            }
        } else if let Some(v) = rest.strip_prefix("std:") {
            std = Some(v.trim().to_owned());
        } else if let Some(v) = rest.strip_prefix("args:").or_else(|| rest.strip_prefix("flags:")) {
            for tok in v.split_whitespace() {
                if tok.contains("-fmodule") || tok.contains("-include-pch") || tok == "-verify" {
                    return None;
                }
                if !tok.starts_with("-fkiln-discard-") && tok != "-fkiln-dump-written-refs" {
                    flags.push(tok.to_owned());
                }
            }
        } else if ["aux-file:", "module:", "pch:", "requires:"].iter().any(|p| rest.starts_with(p))
        {
            return None;
        }
    }
    if !flags.iter().any(|f| f.starts_with("-std=")) {
        flags.push(format!("-std={}", std.as_deref().unwrap_or(default_std)));
    }
    Some(flags)
}

/// Runs one pass; `Err` names a failed compile or a verifier error.
fn run_pass(
    compiler: &Path,
    unit: &Unit,
    extra: &[String],
    pass: &str,
    timeout: Duration,
) -> Result<String, String> {
    let mut cmd = Command::new(compiler);
    isolate_caches(&mut cmd);
    cmd.args(["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-refs"]);
    cmd.args(&unit.flags).args(extra).arg(pass).arg(&unit.file);
    let out = process::run(&mut cmd, timeout)
        .map_err(|e| format!("{}: failed to run: {e}", unit.name))?;
    let stderr = out.stderr_str();
    if stderr.contains("kiln internal check failed") {
        return Err(format!("{}: verifier failed ({pass}):\n{stderr}", unit.name));
    }
    if !out.success() {
        return Err(format!("{}: compile failed ({pass}):\n{stderr}", unit.name));
    }
    Ok(out.stdout_str())
}

fn collect(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if !path.is_dir() {
        out.push(path.to_owned());
        return Ok(());
    }
    let rd = std::fs::read_dir(path).map_err(|e| format!("readdir {}: {e}", path.display()))?;
    for entry in rd {
        let p = entry.map_err(|e| format!("readdir entry: {e}"))?.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "Inputs") {
                collect(&p, out)?;
            }
        } else if p.extension().is_some_and(|e| e == "cpp") {
            out.push(p);
        }
    }
    Ok(())
}

struct Options {
    inputs: Vec<PathBuf>,
    std: String,
    compat: Option<String>,
    stdcxx: bool,
    llvm_support: Vec<String>,
    flags: Vec<String>,
    compiler: Option<PathBuf>,
    profile: Profile,
    timeout: Duration,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Option<Options>, String> {
    let mut o = Options {
        inputs: Vec::new(),
        std: "c++20".to_owned(),
        compat: None,
        stdcxx: false,
        llvm_support: Vec::new(),
        flags: Vec::new(),
        compiler: None,
        profile: Profile::Debug,
        timeout: Duration::from_secs(600),
    };
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} requires a value"));
        match a.as_str() {
            "-h" | "--help" => return Ok(None),
            "--std" => o.std = value("--std")?,
            "--compat" => o.compat = Some(value("--compat")?),
            "--stdcxx" => o.stdcxx = true,
            "--llvm-support" => o.llvm_support.push(value("--llvm-support")?),
            "--flag" => o.flags.push(value("--flag")?),
            "--compiler" => o.compiler = Some(PathBuf::from(value("--compiler")?)),
            "--profile" => o.profile = Profile::parse(&value("--profile")?)?,
            "--timeout" => {
                let v = value("--timeout")?;
                let secs: u64 = v.parse().map_err(|e| format!("bad --timeout `{v}`: {e}"))?;
                o.timeout = Duration::from_secs(secs);
            }
            s if s.starts_with('-') => return Err(format!("unknown option `{s}`")),
            _ => o.inputs.push(PathBuf::from(a)),
        }
    }
    Ok(Some(o))
}

fn units(o: &Options, root: &Path, scratch: &Path) -> Result<Vec<Unit>, String> {
    let mut files = Vec::new();
    if o.inputs.is_empty() && !o.stdcxx && o.llvm_support.is_empty() {
        let dir = root.join("tests/conformance/written_refs");
        collect(&dir, &mut files)?;
        files.retain(|f| {
            f.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("discard-mark-"))
        });
    }
    for p in &o.inputs {
        collect(p, &mut files)?;
    }
    files.sort();
    let mut out = Vec::new();
    for f in files {
        let src = std::fs::read_to_string(&f).map_err(|e| format!("read {}: {e}", f.display()))?;
        let Some(mut flags) = test_flags(&src, &o.std) else { continue };
        if let Some(parent) = f.parent() {
            flags.push(format!("-I{}", parent.display()));
        }
        let name = f.strip_prefix(root).unwrap_or(&f).display().to_string();
        out.push(Unit { name, file: f, flags });
    }
    if o.stdcxx {
        let file = scratch.join("stdcxx.cpp");
        std::fs::write(&file, "#include <bits/stdc++.h>\n")
            .map_err(|e| format!("write {}: {e}", file.display()))?;
        out.push(Unit {
            name: format!("<bits/stdc++.h> {}", o.std),
            file,
            flags: vec![format!("-std={}", o.std)],
        });
    }
    if !o.llvm_support.is_empty() {
        let Some((src, bld)) = crate::written_refs::llvm19_paths()? else {
            return Err("--llvm-support needs KILN_LLVM19_SRC and KILN_LLVM19_BUILD".to_owned());
        };
        for rel in &o.llvm_support {
            let mut flags = crate::written_refs::llvm_support_unit_flags(&src, &bld, rel);
            // The census's flags carry their own compat level.
            flags.retain(|f| !(o.compat.is_some() && f.starts_with("-fclang-compat=")));
            out.push(Unit { name: rel.clone(), file: src.join(rel), flags });
        }
    }
    Ok(out)
}

pub(crate) fn main(args: impl Iterator<Item = String>) -> ExitCode {
    let o = match parse_args(args) {
        Ok(Some(o)) => o,
        Ok(None) => {
            eprint!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("error: {e}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let root = repo_root();
    let compiler = match &o.compiler {
        Some(p) => p.clone(),
        None => match target_dir(&root)
            .and_then(|t| build_kiln_with(&root, &t, "written-refs discard-check", o.profile))
        {
            Ok(p) => p,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        },
    };
    let scratch = std::env::temp_dir().join(format!("kiln-discard-check-{}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&scratch) {
        eprintln!("error: mkdir {}: {e}", scratch.display());
        return ExitCode::FAILURE;
    }
    let code = run(&o, &root, &compiler, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    code
}

fn run(o: &Options, root: &Path, compiler: &Path, scratch: &Path) -> ExitCode {
    let units = match units(o, root, scratch) {
        Ok(u) => u,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut extra = o.flags.clone();
    if let Some(c) = &o.compat {
        extra.push(format!("-fclang-compat={c}"));
    }
    let log = scratch.join("trials.log");
    let log_flag = format!("-fkiln-discard-trials-log={}", log.display());
    let skip_flag = format!("-fkiln-discard-trials-skip={}", log.display());
    let (mut failed, mut total) = (false, PassCounts::default());
    for u in &units {
        let passes = run_pass(compiler, u, &extra, &log_flag, o.timeout)
            .and_then(|first| Ok((first, run_pass(compiler, u, &extra, &skip_flag, o.timeout)?)));
        let (first, second) = match passes {
            Ok(p) => p,
            Err(e) => {
                eprintln!("error: {e}");
                failed = true;
                continue;
            }
        };
        let c = compare(&first, &second);
        println!(
            "{}: keys={} keys-skipped={} marked={} over={} under={}",
            u.name,
            c.keys1,
            c.keys2,
            c.marked,
            c.over.len(),
            c.under
        );
        for k in &c.over {
            println!("  over-mark: {k}");
        }
        failed |= !c.over.is_empty();
        total.keys1 += c.keys1;
        total.keys2 += c.keys2;
        total.marked += c.marked;
        total.under += c.under;
        total.over.extend(c.over);
    }
    println!(
        "discard-check: {} units, keys={} keys-skipped={} marked={} over={} under={}",
        units.len(),
        total.keys1,
        total.keys2,
        total.marked,
        total.over.len(),
        total.under
    );
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

#[cfg(test)]
mod tests {
    use super::{compare, test_flags};

    #[test]
    fn compare_counts_over_and_under_marks() {
        let first = "\
keys  key=a rows=1 unaccounted=0 cert=1
keys  key=a discarded-only=candidate:f()@1:1 for=written:expr@2:2@2:2
keys  key=b rows=0 unaccounted=0 cert=1
keys  key=b discarded-only=candidate:f()@1:1 for=written:expr@2:2@2:2 more=1
keys  key=c rows=2 unaccounted=0 cert=1
keys  key=c place=written:expr@3:3
keys  key=d rows=1 unaccounted=? cert=0
";
        let second = "\
keys  key=b rows=0 unaccounted=0 cert=1
keys  key=d rows=1 unaccounted=? cert=0
";
        let c = compare(first, second);
        assert_eq!((c.keys1, c.keys2, c.marked, c.under), (4, 2, 2, 1));
        assert_eq!(c.over, vec!["b".to_owned()]);
    }

    #[test]
    fn test_flags_follow_the_test_lines() {
        let src = "//@ std: c++17\n//@ args: -fkiln-written-ref-keys -fkiln-discard-marks=off\n";
        assert_eq!(
            test_flags(src, "c++20"),
            Some(vec!["-fkiln-written-ref-keys".to_owned(), "-std=c++17".to_owned()])
        );
        assert_eq!(test_flags("//@ pch: Inputs/p.h\n", "c++20"), None);
        assert_eq!(test_flags("", "c++20"), Some(vec!["-std=c++20".to_owned()]));
    }
}
