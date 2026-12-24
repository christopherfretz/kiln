//! Variables of static and thread storage whose initializer clang folds but
//! does not call constant: it relied on an out-of-range enumeration value
//! (compat >= 22), a floating division by zero or a NaN (spec/ast.md §25.1,
//! WP-5584). They are initialized statically with the value of the fold
//! outside a constant context, where `__builtin_is_constant_evaluated()` is
//! false, and their recorded word is `early-static`.
//!
//! The programs are `static_init_rejected/*.cpp`; the output and the absence
//! of start-up functions are those of clang 22 and clang 19.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use kiln_ast::static_init::StaticInit;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

const LEVELS: [&str; 2] = ["-fclang-compat=22", "-fclang-compat=19"];

fn source(name: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/static_init_rejected");
    dir.join(name).to_str().unwrap().to_owned()
}

fn command(args: &[&str]) -> Command {
    let mut c = Command::new(PathBuf::from(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
    c.args(["-std=c++20", "-w"]).args(args);
    c
}

fn stdout(c: &mut Command) -> String {
    let o = c.output().unwrap();
    assert!(o.status.success(), "{c:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

/// What the program prints, optimized or not. It has no start-up function
/// and no guard variable, and the same IR with the facts recorded.
fn output(name: &str, level: &str) -> String {
    let src = source(name);
    let ir = |facts: &[&str]| {
        let args = [level, "-S", "-emit-llvm", "-o", "-", &src];
        stdout(command(&args).args(facts))
    };
    let plain = ir(&[]);
    assert_eq!(plain, ir(&["-fkiln-static-init-facts"]), "{name} {level}: the recorded facts");
    assert!(!plain.contains("@__cxx_global_var_init"), "{name} {level}: a start-up function");
    assert!(!plain.contains("@_ZGV"), "{name} {level}: a guard variable");
    let dir = scratch::scratch("static_init_rejected");
    let run = |opt: &str| {
        let exe = dir.join(opt).to_str().unwrap().to_owned();
        stdout(&mut command(&[level, opt, &src, "-o", &exe]));
        stdout(&mut Command::new(&exe)).trim_end().to_owned()
    };
    let out = run("-O0");
    assert_eq!(out, run("-O2"), "{name} {level}: -O0 and -O2");
    out
}

/// The recorded word of every variable.
fn words(name: &str, level: &str) -> BTreeMap<String, StaticInit> {
    let cl = ["-fsyntax-only", "-std=c++20", "-w", level, &source(name)].map(str::to_owned);
    let mut o = FrontEndOptions::default();
    o.static_init_facts = true;
    let r = run_front_end("kiln++", &cl, o, |fe| {
        let ast = fe.ast;
        let ident = |d| ast.decls.get(d).name().as_ident().map(|s| ast.symbols().as_str(s));
        ast.decls
            .ids()
            .filter_map(|d| Some((ident(d)?.to_owned(), ast.static_init_fact(d)?.init)))
            .collect()
    });
    r.unwrap().value.unwrap()
}

/// The words of the variables whose name starts with `prefix`, all `want`.
fn all_words(name: &str, level: &str, prefix: &str, count: usize, want: StaticInit) {
    let mut w = words(name, level);
    w.retain(|n, _| n.starts_with(prefix));
    assert_eq!(w.len(), count, "{name} {level}: {w:?}");
    assert!(w.values().all(|&x| x == want), "{name} {level}: {w:?}");
}

fn repeat(value: &str, n: usize) -> String {
    vec![value; n].join(" ")
}

#[test]
fn enum_range() {
    assert_eq!(output("enum_range.cpp", LEVELS[0]), repeat("5005", 18));
    assert_eq!(output("enum_range.cpp", LEVELS[1]), repeat("1005", 18));
    all_words("enum_range.cpp", LEVELS[0], "e_", 18, StaticInit::EarlyStatic);
    all_words("enum_range.cpp", LEVELS[1], "e_", 18, StaticInit::Constant);
}

/// Whether `-fsyntax-only` accepts `text`; a rejection must be a failed
/// `static_assert` or, for a `constexpr` variable, its own initializer.
fn accepts(dir: &Path, level: &str, text: &str) -> bool {
    let src = dir.join("t.cpp");
    std::fs::write(&src, text).unwrap();
    let o = command(&[level, "-fsyntax-only", src.to_str().unwrap()]).output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    let expected = [
        "static assertion expression is not an integral constant expression",
        "must be initialized by a constant expression",
        "is outside the valid range of values [0, 1] for the enumeration type 'E'",
    ];
    assert!(
        o.status.success() || expected.iter().any(|e| err.contains(e)),
        "{level} {text}: {err}"
    );
    o.status.success()
}

/// An automatic `const` variable follows the rule of a static one: at compat
/// 22 an initializer that relied on an out-of-range enumeration value is not
/// a constant. The answers are those of clang 22 and clang 19.
///
/// The fix of a build that lost this is tested by `automatic.cpp`, the forms
/// with a `const int` and `const E g`, and `e` of `automatic_siblings.cpp`;
/// the other forms were right in that build and keep the neighbours right.
#[test]
fn automatic() {
    assert_eq!(output("automatic.cpp", LEVELS[0]), "7 7 7 1 7 7 27");
    assert_eq!(output("automatic.cpp", LEVELS[1]), "99 99 99 99 99 99 199");
    assert_eq!(output("automatic_siblings.cpp", LEVELS[0]), "7 1 7 7");
    assert_eq!(output("automatic_siblings.cpp", LEVELS[1]), "7 99 7 7");
    let dir = scratch::scratch("static_init_rejected_automatic");
    let int = "const int g = via(5); static_assert(g == 5);";
    // Function, body, accepted at 22 and at 19.
    let forms = [
        ("void f()", int, [false, true]),
        ("constexpr void f()", int, [false, true]),
        ("template <int> void f()", int, [false, true]),
        ("void f()", "const E g = ve(5); static_assert(g == 5);", [false, true]),
        ("void f()", "static const int &g = via(5); static_assert(g == 5);", [false, true]),
        ("void f()", "const int &g = via(5); static_assert(g == 5);", [false, false]),
        ("void f()", "const E &g = ve(5); static_assert(g == 5);", [false, false]),
        ("void f()", "const auto [x, y] = S{via(5), 1}; static_assert(x == 5);", [false, false]),
        ("void f()", "constexpr int g = via(5); static_assert(g == 5);", [false, false]),
        ("void f()", "constexpr E g = ve(5); static_assert(g == 5);", [false, false]),
        ("void f()", "constexpr S g{via(5), 1}; static_assert(g.a == 5);", [false, false]),
    ];
    for (function, body, want) in forms {
        let call = if function.starts_with("template") { "f<0>" } else { "f" };
        let text = format!(
            "enum E {{ A, B }};\nconstexpr int via(int v) {{ return E(v); }}\n\
             constexpr E ve(int v) {{ return E(v); }}\nstruct S {{ int a, b; }};\n\
             {function} {{ {body} }}\nvoid h() {{ {call}(); }}\n"
        );
        assert_eq!(LEVELS.map(|l| accepts(&dir, l, &text)), want, "{function} {{ {body} }}");
    }
}

#[test]
fn float_ub() {
    for level in LEVELS {
        assert_eq!(output("float_ub.cpp", level), repeat("5005", 19));
        all_words("float_ub.cpp", level, "f_", 19, StaticInit::EarlyStatic);
    }
}

/// The emitted object, not only the value a read by name folds.
#[test]
fn through_address() {
    for level in LEVELS {
        assert_eq!(output("through_address.cpp", level), repeat("5000", 5));
        let ir = stdout(
            command(&["-S", "-emit-llvm", "-o", "-", level]).arg(source("through_address.cpp")),
        );
        let objects =
            ir.lines().filter(|l| l.starts_with('@') && l.contains("a_")).collect::<Vec<_>>();
        assert_eq!(objects.len(), 5, "{level}: {objects:?}");
        assert!(objects.iter().all(|l| l.contains("constant i32 5000")), "{level}: {objects:?}");
        all_words("through_address.cpp", level, "a_", 5, StaticInit::EarlyStatic);
    }
}

#[test]
fn stored() {
    for level in LEVELS {
        assert_eq!(output("stored.cpp", level), "inf inf inf inf inf inf 5002 5004");
        let w = words("stored.cpp", level);
        for (name, word) in [
            ("inf", StaticInit::EarlyStatic),
            ("big", StaticInit::Constant),
            ("builtin", StaticInit::Constant),
            ("cinf", StaticInit::EarlyStatic),
            ("read_scalar", StaticInit::EarlyStatic),
            ("cs", StaticInit::EarlyStatic),
            ("read_class", StaticInit::EarlyStatic),
            ("ca", StaticInit::EarlyStatic),
            ("read_array", StaticInit::EarlyStatic),
            ("read_double", StaticInit::EarlyStatic),
            ("read_member", StaticInit::EarlyStatic),
        ] {
            assert_eq!(w[name], word, "{level} {name}");
        }
    }
}

/// Class objects, whether a constructor or a list initializes them.
#[test]
fn class_object() {
    for (level, object_enum, word) in
        [(LEVELS[0], "5005", StaticInit::EarlyStatic), (LEVELS[1], "1005", StaticInit::Constant)]
    {
        let want = format!("5005 {object_enum} 5005 5005 5005 5005 5005");
        assert_eq!(output("class_object.cpp", level), want, "{level}");
        let w = words("class_object.cpp", level);
        for name in ["object", "member", "dflt", "list", "nested", "array"] {
            assert_eq!(w[name], StaticInit::EarlyStatic, "{level} {name}");
        }
        assert_eq!(w["object_enum"], word, "{level}");
    }
}

/// The errors of a file that has only those that end with `what`: their
/// places.
fn errors(name: &str, level: &str, what: &str) -> Vec<String> {
    let src = source(name);
    let o = command(&[level, "-fsyntax-only", &src]).output().unwrap();
    let err = String::from_utf8(o.stderr).unwrap();
    let place = |l: &str| {
        let (place, text) = l.strip_prefix(&src)?.split_once(" error: ")?;
        assert!(text.ends_with(what), "{l}");
        Some(place.to_owned())
    };
    err.lines().filter_map(place).collect()
}

/// clang folds the whole conditional on `__builtin_constant_p` and drops
/// what it notes there (`FoldConstant`), in a constant expression too.
#[test]
fn constant_p_conditional() {
    let what = "must be initialized by a constant expression";
    for level in LEVELS {
        assert!(errors("constant_p.cpp", level, "").is_empty(), "{level}");
        let places = errors("constant_p_errors.cpp", level, what);
        assert_eq!(places, [":3:15:", ":4:15:", ":5:15:", ":6:15:"], "{level}");
    }
}

/// A reference and a `const` integer whose value only the fold outside a
/// constant context gives are not usable in constant expressions, although
/// clang emits them with it.
#[test]
fn not_usable_in_constant_expressions() {
    for level in LEVELS {
        let places = errors("not_usable.cpp", level, "");
        let want = [":7:15:", ":8:15:", ":9:22:", ":11:3:", ":12:15:", ":13:34:"];
        assert_eq!(places, want, "{level}");
    }
}

/// The value stored for such a variable does not make it
/// constant-initialized for whoever asks later.
#[test]
fn section_of_a_stored_value() {
    for level in LEVELS {
        let places = errors("section.cpp", level, "");
        assert_eq!(places, [":5:22:", ":9:17:"], "{level}");
    }
}
