//! Variables of static and thread storage whose initializer clang folds but
//! does not call constant: it relied on an out-of-range enumeration value
//! (compat >= 22), a floating division by zero or a NaN (spec/ast.md §25.1,
//! WP-5584). They are initialized statically with the value of the fold
//! outside a constant context, where `__builtin_is_constant_evaluated()` is
//! false, and their recorded word is `early-static`.
//!
//! The programs are `static_init_rejected/*.cpp`; the output and the absence
//! of start-up functions are those of clang 22 and clang 19. A reference bound
//! to a temporary is the exception: the fold makes no temporary, so it is
//! initialized dynamically (`forms.cpp`, WP-5683).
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
    c.arg("-std=c++20").args(args);
    c
}

fn stdout(c: &mut Command) -> String {
    let o = c.output().unwrap();
    assert!(o.status.success(), "{c:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

/// What the program prints, optimized or not. It has no start-up function
/// and no guard variable, and the same IR with the facts recorded and with
/// warnings off (a warning evaluates the initializer first).
fn output(name: &str, level: &str) -> String {
    let src = source(name);
    let ir = |facts: &[&str]| {
        let args = [level, "-S", "-emit-llvm", "-o", "-", &src];
        stdout(command(&args).args(facts))
    };
    let plain = ir(&[]);
    assert_eq!(plain, ir(&["-fkiln-static-init-facts"]), "{name} {level}: the recorded facts");
    assert_eq!(plain, ir(&["-w"]), "{name} {level}: warnings off");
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
    let cl = ["-fsyntax-only", "-std=c++20", level, &source(name)].map(str::to_owned);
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

#[test]
fn automatic_references() {
    for level in LEVELS {
        assert_eq!(output("automatic_references.cpp", level), "1 1 1 2 11 12 6 6 3 1 6 12, 4 3 6");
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

/// A class object is folded again whatever its initializer is (WP-5683).
#[test]
fn objects() {
    for (level, object_enum) in [(LEVELS[0], "5005"), (LEVELS[1], "1005")] {
        let want = format!("5005 {object_enum} 5005 5005 5005 5005 5005");
        assert_eq!(output("objects.cpp", level), want);
        let w = words("objects.cpp", level);
        for name in ["object", "member", "dflt", "list", "nested", "array"] {
            assert_eq!(w[name], StaticInit::EarlyStatic, "{level} {name}");
        }
        let word = if level == LEVELS[0] { StaticInit::EarlyStatic } else { StaticInit::Constant };
        assert_eq!(w["object_enum"], word, "{level}");
    }
}

/// An initializer that reads an element of a `const int` array is no
/// constant expression and folds: static data, `constinit` rejected.
#[test]
fn const_elements() {
    for level in LEVELS {
        assert_eq!(output("const_elements.cpp", level), repeat("5", 19));
        all_words("const_elements.cpp", level, "o_", 17, StaticInit::EarlyStatic);
        for n in 1..=6 {
            let define = format!("-DREJECT={n}");
            let src = source("const_elements.cpp");
            let o = command(&[level, &define, "-fsyntax-only", &src]).output().unwrap();
            let text = String::from_utf8_lossy(&o.stderr);
            assert!(!o.status.success(), "{level} {define}: accepted");
            let error = "variable does not have a constant initializer";
            assert_eq!(text.matches("error: ").count(), 1, "{level} {define}: {text}");
            assert!(text.contains(error), "{level} {define}: {text}");
        }
    }
}

/// An array of class objects without elements is no array the second fold
/// fails for: clang's words.
#[test]
fn array_extents() {
    for level in LEVELS {
        all_words("array_extents.cpp", level, "s_", 3, StaticInit::EarlyStatic);
        all_words("array_extents.cpp", level, "d_", 3, StaticInit::Dynamic);
        all_words("array_extents.cpp", level, "c_", 6, StaticInit::Constant);
    }
}

/// The object of a structured binding whose `get` returns a value
/// (CWG 3135), in every kind of static storage: static data that a start-up
/// function binds, and no constant, as clang at both levels.
#[test]
fn bindings() {
    let src = source("bindings.cpp");
    let dir = scratch::scratch("static_init_bindings");
    for level in LEVELS {
        for facts in [&[][..], &["-fkiln-static-init-facts"], &["-w"]] {
            let args = [level, "-S", "-emit-llvm", "-o", "-", &src];
            let ir = data(&stdout(command(&args).args(facts)));
            for (name, value) in [("constant", 3), ("folded", 5000), ("dynamic", 0)] {
                let objects: Vec<_> =
                    ir.iter().filter(|l| l.starts_with("_ZGR") && l.contains(name)).collect();
                assert_eq!(objects.len(), 7, "{level} {facts:?}: {ir:#?}");
                let end = format!("_ = global i32 {value}");
                assert!(objects.iter().all(|l| l.ends_with(&end)), "{level} {facts:?}: {ir:#?}");
            }
            for want in [
                "g_constant = constant ptr @_ZGR10g_constant_",
                "g_folded = global ptr null",
                "copy = global i32 0",
                "_ZGR6e_late_ = global i32 0",
                "e_late = global ptr null",
                "_ZGR9e_defined_ = global i32 1000",
                "e_defined = constant ptr @_ZGR9e_defined_",
                "init 10",
                "guard 9",
            ] {
                assert!(ir.iter().any(|l| l == want), "{level} {facts:?} {want}: {ir:#?}");
            }
        }
        for opt in ["-O0", "-O2"] {
            let exe = dir.join(opt).to_str().unwrap().to_owned();
            stdout(&mut command(&[level, opt, &src, "-o", &exe]));
            let want = format!("{} 5000 1000 {}\n", repeat("3 5000 7", 7), repeat("5000", 4));
            assert_eq!(stdout(&mut Command::new(&exe)), want, "{level} {opt}");
        }
        for (n, error) in [
            (1, "static assertion expression is not an integral constant expression"),
            (2, "constexpr variable 'k' must be initialized by a constant expression"),
            (3, "static assertion expression is not an integral constant expression"),
            (4, "static assertion failed"),
        ] {
            let define = format!("-DREJECT={n}");
            let o = command(&[level, &define, "-fsyntax-only", &src]).output().unwrap();
            let text = String::from_utf8_lossy(&o.stderr);
            assert_eq!(text.matches("error: ").count(), 1, "{level} {define}: {text}");
            assert!(text.contains(error), "{level} {define}: {text}");
        }
    }
}

/// The temporary that a variable emitted at its use extends (a template's, an
/// `inline` one, a static local): clang's static data and output.
#[test]
fn used_temporaries() {
    let src = source("used_temporaries.cpp");
    let dir = scratch::scratch("static_init_used_temporaries");
    for level in LEVELS {
        let ir = data(&stdout(&mut command(&[level, "-S", "-emit-llvm", "-o", "-", &src])));
        let temporaries: Vec<_> = ir.iter().filter(|l| l.starts_with("_ZGR")).collect();
        let count = |end: &str| temporaries.iter().filter(|l| l.ends_with(end)).count();
        assert_eq!(temporaries.len(), 11, "{level}: {ir:#?}");
        assert_eq!(count("%struct.N { i32 5000 }"), 5, "{level}: {ir:#?}");
        assert_eq!(count("%struct.D zeroinitializer"), 6, "{level}: {ir:#?}");
        for opt in ["-O0", "-O2"] {
            let exe = dir.join(opt).to_str().unwrap().to_owned();
            stdout(&mut command(&[level, opt, &src, "-o", &exe]));
            let out = stdout(&mut Command::new(&exe));
            assert_eq!(out.trim_end(), repeat("5000", 11), "{level} {opt}");
        }
    }
}

/// The section `name` of `forms.txt`.
fn section(name: &str) -> Vec<String> {
    let text = std::fs::read_to_string(source("forms.txt")).unwrap();
    let mut lines = text.lines().skip_while(|l| *l != format!("== {name}"));
    assert!(lines.next().is_some(), "forms.txt: {name}");
    lines.take_while(|l| !l.starts_with("== ")).map(str::to_owned).collect()
}

/// The static data of `ir`: each variable's initial value, sorted, then the
/// numbers of dynamic initializer functions and of guard variables.
fn data(ir: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut dynamic, mut guards) = (0, 0);
    for l in ir.lines() {
        if l.starts_with("define") && l.contains("@__cxx_global_var_init") {
            dynamic += 1;
        }
        let Some((name, rest)) = l.strip_prefix('@').and_then(|l| l.split_once(" = ")) else {
            continue;
        };
        if name.starts_with("_ZGV") {
            guards += 1;
        }
        if [".str", "_ZT", "_ZGV", "__", "llvm."].iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let end = [", align", ", comdat", ", section"].iter().filter_map(|c| rest.find(c)).min();
        let rest = &rest[..end.unwrap_or(rest.len())];
        let start = ["global ", "constant "].iter().filter_map(|k| rest.find(k)).min();
        out.push(format!("{name} = {}", &rest[start.unwrap_or(rest.len())..]));
    }
    out.sort();
    out.push(format!("init {dynamic}"));
    out.push(format!("guard {guards}"));
    out
}

/// The order of initialization and destruction: `order.txt` is clang's
/// output at both levels.
#[test]
fn order() {
    let dir = scratch::scratch("static_init_order");
    let want = std::fs::read_to_string(source("order.txt")).unwrap();
    for level in LEVELS {
        for opt in ["-O0", "-O2"] {
            let exe = dir.join(opt).to_str().unwrap().to_owned();
            stdout(&mut command(&[level, opt, &source("order.cpp"), "-o", &exe]));
            assert_eq!(stdout(&mut Command::new(&exe)), want, "{level} {opt}");
        }
    }
}

/// Every form of static storage with every kind of initializer: clang's
/// static data, start-up functions, guards and output, at both levels and
/// for both targets, with the facts recorded or not. `forms.txt` holds the
/// answers.
#[test]
fn forms() {
    let dir = scratch::scratch("static_init_forms");
    let src = source("forms.cpp");
    let mut bad = Vec::new();
    for (x, at_22, at_19) in [
        ("CONSTANT", "constant", "constant"),
        ("ENUM_RANGE", "again", "constant"),
        ("FLOAT_UB", "again", "again"),
        ("NAN_CALL", "again", "again"),
        ("FOLD_ONLY", "again_quiet", "again_quiet"),
        ("CONST_DOUBLE", "again", "again"),
        ("LEAK", "again_quiet", "again_quiet"),
        ("DYNAMIC", "dynamic", "dynamic"),
    ] {
        let define = format!("-DX_{x}=1");
        for (level, name) in [(LEVELS[0], at_22), (LEVELS[1], at_19)] {
            let mut want = section(name);
            let printed = want.pop().unwrap();
            for target in ["x86_64", "aarch64"] {
                let target = format!("--target={target}-unknown-linux-gnu");
                let args = [level, &target, &define, "-S", "-emit-llvm", "-o", "-", &src];
                let ir = stdout(&mut command(&args));
                let facts = stdout(command(&args).arg("-fkiln-static-init-facts"));
                if ir != facts {
                    bad.push(format!("{x} {level} {target}: the recorded facts change the IR"));
                }
                if ir != stdout(command(&args).arg("-w")) {
                    bad.push(format!("{x} {level} {target}: -w changes the IR"));
                }
                let got = data(&ir);
                for l in want.iter().filter(|l| !got.contains(l)) {
                    bad.push(format!("{x} {level} {target}: want {l}"));
                }
                for l in got.iter().filter(|l| !want.contains(l)) {
                    bad.push(format!("{x} {level} {target}: got  {l}"));
                }
            }
            for opt in ["-O0", "-O2"] {
                let exe = dir.join(opt).to_str().unwrap().to_owned();
                stdout(&mut command(&[level, opt, &define, &src, "-o", &exe]));
                let text = stdout(&mut Command::new(&exe));
                let got: Vec<_> = text.split_whitespace().collect();
                let got = format!("output {}", got.join(" "));
                if got != printed {
                    bad.push(format!("{x} {level} {opt}: want {printed}\n  got  {got}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} wrong answers:\n{}", bad.len(), bad.join("\n"));
}
