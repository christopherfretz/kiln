//! The odr-use records through a precompiled header and through module
//! imports (WP-5141, spec/ast.md §29.6.11, spec/pch.md "Identity",
//! spec/modules.md): a PCH built recording carries the prefix's records,
//! so a consumer answers as for the header included as text; a consumer
//! that records refuses a PCH built without them and processes the header
//! again; and an imported entity the importing unit odr-uses never
//! answers `not-used` (an entity a module image owns answers `used` or
//! `unknown(not-recorded)`).
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::dump::AstNames;
use kiln_ast::odr_uses::{OdrUseState, is_entity};
use kiln_diag::SharedBuffer;
use kiln_driver::SharedWriter;
use kiln_driver::env::Environment;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use scratch::scratch;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
    restored: bool,
}

/// Runs `kiln++ -std=c++20 <args>` in `dir`, with `KILN_SNAP_TIMING` set
/// (`restored`: a consumer restored the snapshot) and `env` added.
fn kiln(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Out {
    let o = Command::new(kilnpp())
        .arg("-std=c++20")
        .args(args)
        .env("KILN_SNAP_TIMING", "1")
        .env_remove("KILN_VERIFY_ODR_USES")
        .envs(env.iter().copied())
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let all = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!all.contains("panicked"), "kiln++ {args:?} panicked:\n{all}");
    let restored = all.lines().any(|l| l.starts_with("snapshot-timing: restore "));
    let stderr: String =
        all.split_inclusive('\n').filter(|l| !l.starts_with("snapshot-timing:")).collect();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr,
        restored,
    }
}

fn ok(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Out {
    let o = kiln(dir, args, env);
    assert_eq!(o.code, 0, "kiln++ {args:?}:\n{}", o.stderr);
    o
}

/// The prefix: a use of a prefix entity in an inline function of the
/// prefix, an entity nothing uses, and a template the main file
/// instantiates.
const H: &str = "\
void pf();
inline void pu() { pf(); }
void pn();
template <class T> void pt(T t) { t.run(); }
";

/// The main file: it instantiates the prefix's template with a class of
/// its own, and uses the prefix's inline function. The first line stands
/// for the `#include` of [`USE_TEXT`], so the two dumps print the same
/// positions.
const USE: &str = "\
// the prefix
struct R { void run(); void idle(); };
void mu() { pt(R{}); pu(); }
";

/// [`USE`] with the prefix included as text.
const USE_TEXT: &str = "\
#include \"h.h\"
struct R { void run(); void idle(); };
void mu() { pt(R{}); pu(); }
";

/// The dump of the main file for the header as text, checked (V1) and
/// clean.
fn text_dump(dir: &Path) -> String {
    let text = ok(dir, &["-fsyntax-only", "-fkiln-dump-odr-uses", "use_text.cpp"], &[]);
    assert_eq!(text.stderr, "", "the header as text");
    assert!(
        text.stdout.contains("odr-use used named \"R::run()\" witness h.h:4:")
            && text.stdout.contains("in \"pt<R>(R)\"")
            && text.stdout.contains("odr-use not-used - \"R::idle()\""),
        "{}",
        text.stdout
    );
    text.stdout
}

fn pch_dir(name: &str) -> scratch::ScratchDir {
    let d = scratch(name);
    std::fs::write(d.join("h.h"), H).unwrap();
    std::fs::write(d.join("use.cpp"), USE).unwrap();
    std::fs::write(d.join("use_text.cpp"), USE_TEXT).unwrap();
    d
}

/// A PCH built recording carries the prefix's records: a consumer that
/// records restores it and answers as for the header included as text,
/// in the dump and under the verifier (V1 walks the prefix's `pu()`, V2
/// the module that declares `pf()`), which a prefix without its records
/// would fail: `pf()` would answer `not-used`.
#[test]
fn a_recorded_pch_answers_as_the_header_as_text() {
    let d = pch_dir("odr-pch-recorded");
    ok(&d, &["-fkiln-odr-uses", "-x", "c++-header", "h.h", "-o", "h.pch"], &[]);
    let pch =
        ok(&d, &["-fsyntax-only", "-fkiln-dump-odr-uses", "-include-pch", "h.pch", "use.cpp"], &[]);
    assert!(pch.restored, "the consumer restores the snapshot:\n{}", pch.stderr);
    assert_eq!(pch.stderr, "");
    assert_eq!(pch.stdout, text_dump(&d), "-include-pch vs the header as text");
    let verify = [("KILN_VERIFY_ODR_USES", "1")];
    for mode in [&["-fsyntax-only"][..], &["-S", "-emit-llvm", "-o", "use.ll"]] {
        let v = ok(&d, &[mode, &["-include-pch", "h.pch", "use.cpp"]].concat(), &verify);
        assert!(v.restored, "{mode:?}: the consumer restores the snapshot:\n{}", v.stderr);
        assert_eq!(v.stderr, "", "{mode:?}");
    }
}

/// A prefix that instantiates a template: the copy of its local `s` in
/// `loc<int>` is used through the pattern witness on `loc`'s `s` (a local
/// link, D3), and the members of the closure `loc<int>` rebuilt roll up
/// to the pattern closure's (closure links).
const HL: &str = "\
template <int *> struct TX {};
template <class T> int loc() {
  static int s;
  TX<&s> x;
  (void)x;
  return [] { return 1; }();
}
inline int prefix_inst = loc<int>();
";

/// A restored prefix keeps the records that link an instantiation to its
/// pattern (the local links, the closure links, the local pattern
/// witnesses; their round trip is pinned in `kiln_ast`): the consumer
/// answers as for the header included as text and the verifier is clean
/// on it, in a syntax-only compile and a compile to code.
#[test]
fn a_restored_prefix_keeps_local_and_closure_links() {
    let d = scratch("odr-pch-links");
    std::fs::write(d.join("hl.h"), HL).unwrap();
    std::fs::write(d.join("u.cpp"), "// the prefix\nint main_use() { return loc<int>(); }\n")
        .unwrap();
    std::fs::write(
        d.join("u_text.cpp"),
        "#include \"hl.h\"\nint main_use() { return loc<int>(); }\n",
    )
    .unwrap();
    ok(&d, &["-fkiln-odr-uses", "-x", "c++-header", "hl.h", "-o", "hl.pch"], &[]);
    let dump = ["-fsyntax-only", "-fkiln-dump-odr-uses"];
    let pch = ok(&d, &[&dump[..], &["-include-pch", "hl.pch", "u.cpp"]].concat(), &[]);
    assert!(pch.restored && pch.stderr.is_empty(), "{}", pch.stderr);
    let text = ok(&d, &[&dump[..], &["u_text.cpp"]].concat(), &[]);
    assert_eq!(pch.stdout, text.stdout, "-include-pch vs the header as text");
    let verify = [("KILN_VERIFY_ODR_USES", "1")];
    for mode in [&["-fsyntax-only"][..], &["-S", "-emit-llvm", "-o", "u.ll"]] {
        let v = ok(&d, &[mode, &["-include-pch", "hl.pch", "u.cpp"]].concat(), &verify);
        assert!(v.restored, "{mode:?}: the consumer restores the snapshot:\n{}", v.stderr);
        assert_eq!(v.stderr, "", "{mode:?}");
    }
}

/// A consumer that records refuses a PCH built without records
/// (`-Wpch-snapshot-unused`, "odr-use records differ") and processes the
/// header again, recording everything: the answers are those of the
/// header as text, with no `unknown(not-recorded)` for the main file.
#[test]
fn a_consumer_that_records_refuses_a_pch_without_records() {
    let d = pch_dir("odr-pch-unrecorded");
    ok(&d, &["-x", "c++-header", "h.h", "-o", "h.pch"], &[]);
    let pch =
        ok(&d, &["-fsyntax-only", "-fkiln-dump-odr-uses", "-include-pch", "h.pch", "use.cpp"], &[]);
    assert!(!pch.restored, "the snapshot is refused");
    assert!(
        pch.stderr.contains("was built with a different configuration (odr-use records differ)"),
        "{}",
        pch.stderr
    );
    assert_eq!(pch.stdout, text_dump(&d), "the header processed again vs as text");
    // A consumer that does not record uses the same PCH.
    let plain = ok(&d, &["-fsyntax-only", "-include-pch", "h.pch", "use.cpp"], &[]);
    assert!(plain.restored && plain.stderr.is_empty(), "{}", plain.stderr);
}

/// A consumer that does not record accepts a PCH built with records and
/// drops them.
#[test]
fn a_consumer_that_does_not_record_accepts_a_recorded_pch() {
    let d = pch_dir("odr-pch-dropped");
    ok(&d, &["-fkiln-odr-uses", "-x", "c++-header", "h.h", "-o", "h.pch"], &[]);
    let plain = ok(&d, &["-fsyntax-only", "-include-pch", "h.pch", "use.cpp"], &[]);
    assert!(plain.restored && plain.stderr.is_empty(), "{}", plain.stderr);
}

/// The interface of module `m`: a used and an unused function, an inline
/// function that uses one, and a template the importer instantiates.
const M: &str = "\
export module m;
export void mf();
export void mn();
export inline void mi() { mf(); }
export template <class T> void mt(T t) { t.go(); }
";

/// The importer of `m`.
const MU: &str = "\
import m;
struct G { void go(); };
void uu() { mf(); mt(G{}); }
";

/// The header unit `hu.h` and its importer.
const HU: &str = "\
void hf();
void hn();
inline void hi() { hf(); }
template <class T> void ht(T t) { t.go(); }
";
const HUU: &str = "\
import \"hu.h\";
struct G { void go(); };
void uu() { hf(); ht(G{}); }
";

/// An entity's key, whether it is declared outside the main file, and
/// its state.
type Table = Vec<(String, bool, OdrUseState)>;

/// The answers for every entity of the unit `args` compiles in `dir` (an
/// importer), with records on; the unit must have no errors.
fn answers(dir: &Path, args: &[&str]) -> Table {
    let buf = SharedBuffer::new();
    let mut o = FrontEndOptions::default();
    o.stderr = Some(SharedWriter::new(buf.clone()));
    o.working_directory = Some(dir.to_owned());
    o.odr_uses = true;
    o.environment = Environment::fixed(std::iter::empty::<(String, String)>());
    let words: Vec<String> =
        ["-std=c++20", "-fsyntax-only"].iter().chain(args).map(|&s| s.to_owned()).collect();
    let r = run_front_end("kiln++", &words, o, |fe| {
        let names = AstNames::for_keys(fe.ast, fe.sm);
        let mut out = Vec::new();
        for d in fe.ast.decls.ids() {
            if !is_entity(fe.ast, d)
                || fe.ast.first(d) != d
                || fe.ast.decls.builtin_id(d).is_some()
                || fe.ast.decls.lib_builtin(d).is_some()
            {
                continue;
            }
            let loc = fe.sm.expansion_loc(fe.ast.decls.get(d).loc());
            let outside = fe.sm.line_col(loc).is_none_or(|lc| Some(lc.file) != fe.main_file);
            if let Some(a) = fe.ast.odr_use(d) {
                out.push((names.decl_key(d), outside, a.state));
            }
        }
        out
    })
    .expect("front end");
    assert_eq!(r.errors, 0, "{args:?}:\n{}", buf.contents());
    r.value.expect("a parse")
}

fn state_of(table: &Table, key: &str) -> OdrUseState {
    table
        .iter()
        .find(|(k, _, _)| k == key)
        .unwrap_or_else(|| panic!("no entity {key:?} in {table:#?}"))
        .2
}

/// Checks the importer's answers for the imported entities `used` (the
/// importer names it), `unused`, `inline_fn` (an imported inline function
/// the importer does not use) and the importer's own `G::go()`, used by
/// the instantiation of an imported template. No imported entity answers
/// `not-used`.
fn check_import(table: &Table, used: &str, unused: &str, inline_fn: &str) {
    let not_recorded = OdrUseState::Unknown(kiln_ast::odr_uses::OdrUnknown::NotRecorded);
    assert_eq!(state_of(table, used), OdrUseState::Used, "{used}");
    assert_eq!(state_of(table, unused), not_recorded, "{unused}");
    assert_eq!(state_of(table, inline_fn), not_recorded, "{inline_fn}");
    assert_eq!(state_of(table, "G::go()"), OdrUseState::Used);
    let imported = table.iter().filter(|(_, outside, _)| *outside).count();
    assert!(imported >= 4, "{table:#?}");
    for (k, outside, s) in table {
        if *outside {
            assert_ne!(*s, OdrUseState::NotUsed, "{k} is imported:\n{table:#?}");
        }
    }
}

/// A named module, imported from its interface (built in process, which
/// records nothing) and from module files of each kind: the importer's
/// use of `mf()` is its own (`used`), and the module's other entities
/// answer `unknown(not-recorded)`, never `not-used`. The verifier is
/// clean on the importer, in a syntax-only compile (V1) and a compile to
/// code (V1 and V2).
#[test]
fn imported_module_entities_are_never_not_used() {
    let d = scratch("odr-import-module");
    std::fs::write(d.join("m.cppm"), M).unwrap();
    std::fs::write(d.join("u.cpp"), MU).unwrap();
    let verify = [("KILN_VERIFY_ODR_USES", "1")];
    check_import(&answers(&d, &["-fmodule-file=m=m.cppm", "u.cpp"]), "mf()", "mn()", "mi()");
    for pre in [
        &["-fkiln-bmi-kind=1"][..],
        &["-fkiln-bmi-kind=2", "-fno-kiln-bmi-image"],
        &["-fkiln-bmi-kind=2", "-fkiln-bmi-image"],
    ] {
        ok(&d, &[pre, &["--precompile", "m.cppm", "-o", "m.pcm"]].concat(), &[]);
        let use_args = [pre, &["-fmodule-file=m=m.pcm", "u.cpp"]].concat();
        check_import(&answers(&d, &use_args), "mf()", "mn()", "mi()");
        for mode in [&["-fsyntax-only"][..], &["-S", "-emit-llvm", "-o", "u.ll"]] {
            let v = ok(&d, &[&use_args[..], mode].concat(), &verify);
            assert_eq!(v.stderr, "", "{pre:?} {mode:?}");
        }
    }
}

/// A header unit: as for a named module.
#[test]
fn imported_header_unit_entities_are_never_not_used() {
    let d = scratch("odr-import-header-unit");
    std::fs::write(d.join("hu.h"), HU).unwrap();
    std::fs::write(d.join("u.cpp"), HUU).unwrap();
    ok(&d, &["-fmodule-header", "hu.h", "-o", "hu.pcm"], &[]);
    let use_args = ["-fmodule-file=hu.pcm", "u.cpp"];
    check_import(&answers(&d, &use_args), "hf()", "hn()", "hi()");
    let verify = [("KILN_VERIFY_ODR_USES", "1")];
    for mode in [&["-fsyntax-only"][..], &["-S", "-emit-llvm", "-o", "u.ll"]] {
        let v = ok(&d, &[&use_args[..], mode].concat(), &verify);
        assert_eq!(v.stderr, "", "{mode:?}");
    }
}

/// WP-5530: diagnosing a non-template static member function after `->template`
/// before member lookup does not odr-use the member in a potentially-evaluated
/// SFINAE context.
#[test]
fn template_kw_non_template_sfinae_not_odr_used() {
    let d = scratch("wp5530-template-kw-odr-use");
    std::fs::write(
        d.join("sfn.cpp"),
        "struct S { static int m(int); };\n\
         template<class T, int = sizeof(((T*)nullptr)->template m<int>(1))> int f(T*, int) { return 0; }\n\
         template<class T> long f(T*, long) { return 0; }\n\
         template<class T, int = (((T*)nullptr)->template m<int>(1), 0)> int h(T*, int) { return 0; }\n\
         template<class T> long h(T*, long) { return 0; }\n\
         int use(S* s) { return (int)f(s, 0) + (int)h(s, 0); }\n",
    )
    .unwrap();
    let out = ok(&d, &["-fsyntax-only", "-fkiln-dump-odr-uses", "sfn.cpp"], &[]);
    assert_eq!(out.stderr, "");
    assert!(
        out.stdout.contains("odr-use not-used - \"S::m(int)\""),
        "expected S::m(int) not-used, got:\n{}",
        out.stdout
    );
}

/// WP-5599: a defaulted constexpr member that a braced-init-list in an
/// unevaluated operand needs is defined for constant evaluation and not
/// odr-used; a trivial destructor is not defined for it.
#[test]
fn unevaluated_list_defines_for_constant_evaluation() {
    let d = scratch("wp5599-unevaluated-list-odr-use");
    std::fs::write(
        d.join("list.cpp"),
        "struct D { int x = 5; constexpr D() = default; constexpr D(const D &) = default;\n\
         constexpr ~D() = default; };\n\
         int a = sizeof(int{D(D{}).x});\n\
         struct U { int x = 5; constexpr U() = default; };\n\
         int b = sizeof(U{}.x);\n",
    )
    .unwrap();
    let out = ok(&d, &["-fsyntax-only", "-fkiln-dump-odr-uses", "list.cpp"], &[]);
    assert_eq!(out.stderr, "");
    let row = |name: &str| {
        let key = format!("\"{name}\"");
        out.stdout
            .lines()
            .find(|l| l.contains(&key))
            .unwrap_or_else(|| panic!("no row for {name} in:\n{}", out.stdout))
    };
    assert_eq!(row("D::D()"), "odr-use not-used const-eval-definition \"D::D()\"");
    assert_eq!(row("D::~D()"), "odr-use unknown(trivial-destructor) - \"D::~D()\"");
    assert_eq!(row("U::U()"), "odr-use not-used - \"U::U()\"");
}

/// WP-5599: a call uses the default argument of a closure whose
/// lambda-expression is in a `decltype`: the variable it reads is odr-used,
/// the constant variable it names is not.
#[test]
fn default_argument_in_an_unevaluated_operand_uses_no_constant() {
    let d = scratch("wp5599-operand-default-argument-odr-use");
    std::fs::write(
        d.join("arg.cpp"),
        "template <class T> constexpr int constant = 5;\n\
         template <class T> int variable = 5;\n\
         int f() {\n\
         decltype([](int x = constant<int> + variable<int>) { return x; }) l; return l(); }\n",
    )
    .unwrap();
    let out = ok(&d, &["-std=c++20", "-fsyntax-only", "-fkiln-dump-odr-uses", "arg.cpp"], &[]);
    assert_eq!(out.stderr, "");
    for row in [
        "odr-use not-used - \"constant<int>\"",
        "odr-use used default-arg \"variable<int>\" witness 4:37 in \"f()\"",
    ] {
        assert!(out.stdout.lines().any(|l| l == row), "no `{row}` in:\n{}", out.stdout);
    }
}
