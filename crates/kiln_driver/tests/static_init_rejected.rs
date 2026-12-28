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

/// A reference past the end of an array fails (at level 22 where it is
/// bound), but an array without a known bound has no end: its first element
/// can be referred to.
#[test]
fn reference_past_the_end() {
    let what = "must be initialized by a constant expression";
    for level in LEVELS {
        let places = errors("past_the_end.cpp", level, what);
        let mut want =
            vec![":8:13:", ":9:13:", ":10:13:", ":13:13:", ":14:13:", ":15:22:", ":16:13:"];
        if level == LEVELS[0] {
            // A zero bound and an empty heap allocation both have an end.
            want.extend([":18:13:", ":25:15:", ":28:13:"]);
        }
        // The completed array and the three subobjects have known ends.
        want.extend([":31:13:", ":33:13:", ":36:13:", ":37:13:"]);
        assert_eq!(places, want, "{level}");
    }
}

/// The first element of an array of 0 elements is past its end. At level 22 a
/// reference bound to it fails; clang 19 accepts a local one. It also rejects
/// the address of `z[0]` as the value of a constant, which kiln takes. The same
/// for one inside an element of an array whose bound comes later.
#[test]
fn reference_past_the_end_of_an_empty_array() {
    let what = "must be initialized by a constant expression";
    for level in LEVELS {
        let places = errors("past_the_end_empty.cpp", level, what);
        let want: &[&str] = if level == LEVELS[0] {
            &[
                ":6:13:", ":7:13:", ":8:13:", ":10:15:", ":20:13:", ":21:13:", ":22:13:",
                ":23:13:", ":24:13:", ":25:13:", ":34:13:", ":35:13:", ":42:13:",
            ]
        } else {
            &[":8:13:"]
        };
        assert_eq!(places, want, "{level}");
    }
}

/// A base or nested member of the first element can lie beyond the end
/// of the containing record. Check the valid neighbours in the same unit.
#[test]
fn empty_array_subobjects() {
    let what = "must be initialized by a constant expression";
    for level in LEVELS {
        let want: &[&str] = if level == LEVELS[0] {
            &[":9:14:", ":13:13:", ":17:13:", ":18:55:", ":22:14:", ":30:13:", ":34:13:", ":38:14:"]
        } else {
            &[]
        };
        assert_eq!(errors("empty_subobjects.cpp", level, what), want, "{level}");
    }
}

/// A member inside the second element is static data. The end of an
/// ordinary member array keeps its past-the-end bit even inside an
/// incomplete array. The empty array in the second record starts one
/// record stride later than the first. Both past-the-end references fold
/// at level 19 only.
#[test]
fn empty_array_offsets() {
    let src = source("empty_offsets.cpp");
    for (level, past) in LEVELS.into_iter().zip([0, 1]) {
        let ir = stdout(&mut command(&[
            level,
            "--target=x86_64-unknown-linux-gnu",
            "-S",
            "-emit-llvm",
            "-o",
            "-",
            &src,
        ]));
        assert!(!ir.contains("@__cxx_global_var_init"), "{level}: {ir}");
        assert!(ir.contains("@data =") && ir.contains("ptr @a, i64 12"), "{level}: {ir}");
        for (name, expected) in [("past", past), ("inside", 1), ("stride", past)] {
            let line = ir.lines().find(|l| l.starts_with(&format!("@{name} ="))).unwrap();
            assert!(line.contains(&format!("global i32 {expected},")), "{level}: {line}");
        }
    }
}
