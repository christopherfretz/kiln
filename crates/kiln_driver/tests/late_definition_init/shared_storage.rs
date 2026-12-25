//! A variable that another object file can define too (inline, templated or
//! weak) and whose initializer is not constant at its declaration
//! (spec/ast.md §25.1, WP-5804): the verdict is final for every read, but its
//! storage is folded again where clang emits it. Any other variable is
//! started, whatever clang does.

use std::path::Path;
use std::process::Command;

use super::final_verdict::{LEVELS, kiln, ok};
use super::{FACTS, data, scratch};

const BEFORE: &str = "struct P { int n; };\nextern const int v;\nconstexpr int f();\n";
const AFTER: &str = "\nextern const int v = 4;\nconstexpr int f() { return 5; }\n";

/// What `m` starts as.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Storage {
    /// 5, without a guard.
    Folded,
    /// Zero, and an initializer at run time.
    Started,
}
use Storage::{Folded, Started};

/// The name, the declaration of `m`, a use, and the storage in kiln and in
/// clang 19 and 22.
const KINDS: [(&str, &str, &str, Storage, Storage); 20] = [
    (
        "inline_function",
        "inline int *g() { static int m = f(); return &m; }",
        "int u() { return *g(); }",
        Folded,
        Folded,
    ),
    (
        "member_function",
        "struct C { int *g() { static int m = f(); return &m; } };",
        "int u() { return *C().g(); }",
        Folded,
        Folded,
    ),
    (
        "lambda",
        "inline int *g() { return [] { static int m = f(); return &m; }(); }",
        "int u() { return *g(); }",
        Folded,
        Folded,
    ),
    (
        "thread_local",
        "inline int *g() { static thread_local int m = f(); return &m; }",
        "int u() { return *g(); }",
        Folded,
        Folded,
    ),
    // `auto`: the function is instantiated before the definitions.
    (
        "template",
        "template <class T> auto g() { static int m = f(); return &m; }\nint e = sizeof(g<int>());",
        "int u() { return *g<int>(); }",
        Folded,
        Folded,
    ),
    (
        "template_static_member",
        "template <class T> struct C { static const int m; };\n\
         template <class T> const int C<T>::m = v + 1;\nconst int *e = &C<int>::m;",
        "",
        Folded,
        Folded,
    ),
    // Emitted at once, inside a namespace too.
    (
        "explicit_instantiation",
        "template <class T> int *g() { static int m = f(); return &m; }\ntemplate int *g<int>();",
        "",
        Started,
        Started,
    ),
    (
        "explicit_instantiation_in_a_block",
        "namespace N { constexpr int h();\n\
         template <class T> int *g() { static int m = h(); return &m; }\ntemplate int *g<int>();\n\
         constexpr int h() { return 5; } }",
        "",
        Started,
        Started,
    ),
    (
        "explicit_instantiation_of_a_class_in_a_block",
        "namespace N { constexpr int h();\n\
         template <class T> struct C { int *g() { static int m = h(); return &m; } };\n\
         template struct C<int>;\nconstexpr int h() { return 5; } }",
        "",
        Started,
        Started,
    ),
    ("weak", "__attribute__((weak)) int m = f();", "", Started, Started),
    (
        "weak_in_a_block",
        "namespace N { constexpr int h();\n__attribute__((weak)) int m = h();\n\
         constexpr int h() { return 5; } }",
        "",
        Folded,
        Folded,
    ),
    ("inline_variable", "inline int m = v + 1;", "int u() { return m; }", Folded, Folded),
    (
        "inline_static_member",
        "struct C { static inline int m = v + 1; };",
        "int u() { return C::m; }",
        Folded,
        Folded,
    ),
    // A call can have side effects: emitted at once.
    ("inline_variable_call", "inline int m = f();", "int u() { return m; }", Started, Started),
    ("inline_variable_used", "[[gnu::used]] inline int m = v + 1;", "", Started, Started),
    // No other object file defines these.
    ("internal", "static const int m = v + 1;", "const int *u() { return &m; }", Started, Folded),
    (
        "internal_function",
        "static int *g() { static int m = f(); return &m; }",
        "int u() { return *g(); }",
        Started,
        Folded,
    ),
    (
        "unnamed_namespace",
        "namespace { inline int *g() { static int m = f(); return &m; } }",
        "int u() { return *g(); }",
        Started,
        Folded,
    ),
    (
        "strong_in_a_block",
        "namespace N { constexpr int h(); int m = h(); constexpr int h() { return 5; } }",
        "",
        Started,
        Folded,
    ),
    ("strong", "int m = f();", "", Started, Started),
];

/// The initial value of variable `m` in `ir`, and whether it has a guard.
fn storage(ir: &str) -> Storage {
    let all = data(ir);
    let m = |v: &&str| {
        let name = v.split('=').next().unwrap();
        name == "m" || name.contains("1mE") || name.ends_with("1m") || name.contains("1m_")
    };
    let v = all.split("; ").find(m).unwrap_or_else(|| panic!("no `m`: {all}"));
    match (v.rsplit(' ').next().unwrap(), ir.contains("@__cxa_guard_acquire")) {
        // The function of a shared static local tests a guard beside the data.
        ("5", _) => Folded,
        ("0", _) => Started,
        _ => panic!("{all}"),
    }
}

/// The storage per kind of variable, and the recorded word is that of the
/// storage. The facts change nothing.
#[test]
fn which_variables_are_folded_again() {
    let dir = scratch::scratch("shared_storage_kinds");
    let clang = |level: &str| {
        if level == LEVELS[0] { "clang++-22" } else { "clang++-19" }
    };
    for (name, decl, use_, want, clangs) in KINDS {
        let file = format!("{name}.cpp");
        std::fs::write(dir.join(&file), format!("{BEFORE}{decl}{AFTER}{use_}\n")).unwrap();
        for level in LEVELS {
            let ir = |option: &[&str]| {
                let base = ["-std=c++20", "-w", level, "-S", "-emit-llvm", "-o", "-", &file];
                ok(&dir, &[&base, option].concat()).0
            };
            let plain = ir(&[]);
            assert_eq!(storage(&plain), want, "{name} {level}");
            assert_eq!(ir(&[FACTS]), plain, "{name} {level}, the facts recorded");
            let dump = ["-std=c++20", "-w", level, FACTS, "-fdump-ast", "-fsyntax-only", &file];
            let (ast, _) = ok(&dir, &dump);
            let word = ast
                .lines()
                .filter(|l| l.contains(" m '") || l.contains(" m<"))
                .find_map(|l| l.split(" static-init=").nth(1)?.split(' ').next())
                .unwrap_or_else(|| panic!("{name} {level}: no word"));
            let of_storage = if want == Folded { "early-static" } else { "dynamic" };
            assert_eq!(word, of_storage, "{name} {level}");
            let args = ["-std=c++20", "-w", "-S", "-emit-llvm", "-o", "-", &file];
            match Command::new(clang(level)).current_dir(&dir).args(args).output() {
                Ok(o) => {
                    assert!(o.status.success(), "{name} {}", clang(level));
                    let ir = String::from_utf8(o.stdout).unwrap();
                    assert_eq!(storage(&ir), clangs, "{name} {}", clang(level));
                }
                Err(_) => eprintln!("skipping: {} not found", clang(level)),
            }
        }
    }
}

/// The verdict stays: after the definition a read of `n` has no value, though
/// its storage holds 5.
#[test]
fn a_read_has_no_value() {
    let dir = scratch::scratch("shared_storage_reads");
    let text = "int run();\nextern const int v;\ninline const int n = v + 1;\n\
                extern const int v = 4;\nint k = n;\nint b = __builtin_constant_p(n) ? 6 : run();\n\
                const int *u() { return &n; }\n";
    std::fs::write(dir.join("a.cpp"), text).unwrap();
    for level in LEVELS {
        let (ir, _) =
            ok(&dir, &["-std=c++20", "-w", level, "-S", "-emit-llvm", "-o", "-", "a.cpp"]);
        let got = data(&ir);
        for want in ["b=global i32 0", "k=global i32 0", "n=constant i32 5"] {
            assert!(got.split("; ").any(|v| v == want), "{level} {want}: {got}");
        }
    }
}

/// What kiln says about a use of `n`, whose initializer reads `v` before `v`
/// is defined; whether g++ 13 and 16.1 accept it too. clang 19 and 22 accept
/// each form, and reject it after a read of `n` that comes before the
/// definition of `v` (docs/status/deviations.md).
const REJECTED: [(&str, &str, &str, bool); 23] = [
    ("array", "int a[n];", FILE_VLA, false),
    ("typedef", "typedef int A[n];", FILE_VLA, false),
    ("alias", "using A = int[n];", FILE_VLA, false),
    ("extern_array", "extern int a[n];", FILE_VLA, false),
    (
        "pointer",
        "int (*p)[n];",
        "variably modified type declaration not allowed at file scope",
        false,
    ),
    ("enumerator", "enum { e = n };", NOT_ICE, false),
    ("bit_field", "struct B { int b : n; };", NOT_ICE, false),
    ("unnamed_bit_field", "struct B { int a : 3, : n; };", NOT_ICE, false),
    ("member", "struct M { int a[n]; };", FIELD_VLA, false),
    ("local_class", "int f() { struct L { int a[n]; }; return sizeof(L); }", FIELD_VLA, false),
    ("template_member", "template <class T> struct P { int a[n]; }; P<int> p;", FIELD_VLA, false),
    ("static_local", "int f() { static int l[n]; return l[0]; }", STATIC_VLA, false),
    ("thread_local", "int f() { static thread_local int l[n]; return l[0]; }", STATIC_VLA, false),
    (
        "extern_local",
        "int f() { extern int l[n]; return l[0]; }",
        "variable length array declaration cannot have 'extern' linkage",
        false,
    ),
    ("designator", "int a[9] = {[n] = 1};", NOT_ICE, false),
    ("local_designator", "int f() { int l[9] = {[n] = 1}; return l[5]; }", NOT_ICE, false),
    ("bit_int", "_BitInt(n) x;", NOT_ICE, false),
    ("local_bit_int", "int f() { _BitInt(n) l = 3; return (int)l; }", NOT_ICE, false),
    // Accepted by g++ too (WP-6105).
    ("empty_list", "int f() { int l[n] = {}; return l[0]; }", INITIALIZED_VLA, true),
    ("list", "int f() { int l[n] = {1, 2}; return l[1]; }", INITIALIZED_VLA, true),
    ("string", "int f() { char l[n] = \"ab\"; return l[1]; }", INITIALIZED_VLA, true),
    ("const_list", "int f() { const int l[n] = {1}; return l[0]; }", INITIALIZED_VLA, true),
    ("two_bounds", "int f() { int l[2][n] = {}; return l[1][0]; }", INITIALIZED_VLA, true),
];
const FILE_VLA: &str = "variable length array declaration not allowed at file scope";
const NOT_ICE: &str = "expression is not an integral constant expression";
const FIELD_VLA: &str = "fields must have a constant size: 'variable length array in structure' \
                         extension will never be supported";
const STATIC_VLA: &str = "variable length array declaration cannot have 'static' storage duration";
const INITIALIZED_VLA: &str = "variable-sized object may not be initialized";

/// Code that needs the value of a variable without one: rejected at both
/// levels, for a variable of this unit only and for a shared one, after an
/// earlier read or not. A note names the definition that came too late.
#[test]
fn an_extension_that_needs_the_value_is_rejected() {
    let dir = scratch::scratch("shared_storage_rejected");
    let clang = |level: &str| {
        if level == LEVELS[0] { "clang++-22" } else { "clang++-19" }
    };
    let accepts = |compiler: &str| {
        let args = ["-std=c++20", "-w", "-fsyntax-only", "a.cpp"];
        let o = Command::new(compiler).current_dir(&dir).args(args).output().ok()?;
        Some(o.status.success())
    };
    for (name, use_, message, gcc) in REJECTED {
        for decl in ["static const int n", "inline const int n"] {
            for read in ["", "int q = n;"] {
                let text = format!(
                    "extern const int v;\n{decl} = v + 1;\n{read}\nextern const int v = 4;\n{use_}\n"
                );
                std::fs::write(dir.join("a.cpp"), text).unwrap();
                for level in LEVELS {
                    let o = kiln(&dir, &["-std=c++20", level, "-fsyntax-only", "a.cpp"]);
                    let err = String::from_utf8_lossy(&o.stderr);
                    let of = format!("{name}, {decl}, {level} {read}");
                    assert!(!o.status.success(), "{of}: accepted");
                    assert!(err.contains(&format!("error: {message}")), "{of}: {err}");
                    let late =
                        "a.cpp:4:18: note: kiln: 'v' was defined only after 'n' was initialized";
                    assert!(err.contains(late), "{of}: {err}");
                    if let Some(yes) = accepts(clang(level)) {
                        assert_eq!(yes, read.is_empty(), "{of}, {}", clang(level));
                    }
                }
                for compiler in ["g++-13", "g++-16"] {
                    if let Some(yes) = accepts(compiler) {
                        assert_eq!(yes, gcc, "{name}, {decl} {read}, {compiler}");
                    }
                }
            }
        }
    }
}

/// An immediate operand of `asm` needs the value where the code is made: the
/// error is the assembler back end's, without a note. clang 19 and 22 accept
/// it; g++ 13 and 16.1 do not. Open (WP-6115): the error has no location, and
/// optimized code is accepted.
#[test]
fn an_immediate_operand_is_rejected() {
    let dir = scratch::scratch("shared_storage_asm");
    for decl in ["static const int n", "inline const int n"] {
        let text = format!(
            "extern const int v;\n{decl} = v + 1;\nextern const int v = 4;\n\
             void g() {{ asm(\"# %0\" :: \"i\"(n)); }}\n"
        );
        std::fs::write(dir.join("a.cpp"), text).unwrap();
        for level in LEVELS {
            for (o, accepted) in [("-O0", false), ("-O2", true)] {
                let r = kiln(&dir, &["-std=c++20", level, o, "-S", "-o", "a.s", "a.cpp"]);
                let err = String::from_utf8_lossy(&r.stderr);
                assert_eq!(r.status.success(), accepted, "{decl} {level} {o}: {err}");
                let message = "invalid operand for inline asm constraint 'i'";
                assert!(accepted || err.contains(message), "{decl} {level} {o}: {err}");
            }
        }
    }
}

/// An array in a function without an initializer stays accepted, with clang's
/// warning. Its bound is read when the function runs.
#[test]
fn a_local_array_without_an_initializer_is_accepted() {
    let dir = scratch::scratch("shared_storage_plain_array");
    let text = "extern const int v;\nstatic const int n = v + 1;\nextern const int v = 4;\n\
                int f() { int l[n]; l[4] = 3; return sizeof(l) + l[4]; }\nint main() { return f(); }\n";
    std::fs::write(dir.join("a.cpp"), text).unwrap();
    for level in LEVELS {
        for o in ["-O0", "-O2"] {
            assert_eq!(
                super::final_verdict::exit(&dir, &["-std=c++20", "-w", level, o, "a.cpp"]),
                23
            );
        }
        let (_, err) = ok(&dir, &["-std=c++20", level, "-fsyntax-only", "a.cpp"]);
        assert!(err.contains("variable length arrays in C++ are a Clang extension"), "{err}");
        assert!(!err.contains("folded to constant array"), "{err}");
    }
}

/// `m` in function `g`, with initializer `@`.
const FORMS: [(&str, &str); 5] = [
    ("scalar", "inline int &g() { static int m = @; return m; }"),
    ("class", "struct P { int n; };\ninline int &g() { static P m = P{@}; return m.n; }"),
    ("array", "inline int &g() { static int m[2] = {@, 1}; return m[0]; }"),
    ("thread_local", "inline int &g() { static thread_local int m = @; return m; }"),
    (
        "member",
        "struct C { int &g() { static int m = @; return m; } };\ninline int &g() { return C().g(); }",
    ),
];

/// Two units that include `h.h`. `main` exits with ten times what `one` reads
/// plus what `two` reads; `one` is called first.
fn write_units(dir: &Path, header: &str, after_in_one: &str) {
    let w = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    w("h.h", header);
    w("one.cpp", &format!("#include \"h.h\"\n{after_in_one}\nint one() {{ return g(); }}\n"));
    w("two.cpp", "#include \"h.h\"\nint two() { return g(); }\n");
    w("main.cpp", "int one();\nint two();\nint main() { int a = one(); return a * 10 + two(); }\n");
}

/// `compiler -O2 -c file` for the host, or `None` where there is no such
/// compiler.
fn object(dir: &Path, compiler: &[&str], file: &str) -> Option<String> {
    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let exe = if compiler[0] == "kiln++" { &kiln } else { Path::new(compiler[0]) };
    let out = format!("{}-{file}.o", compiler.join("").replace(['+', '-', '='], ""));
    let mut c = Command::new(exe);
    c.current_dir(dir).args(&compiler[1..]).args(["-std=c++20", "-w", "-O2", "-c", file, "-o"]);
    let o = c.arg(&out).output().ok()?;
    assert!(o.status.success(), "{compiler:?} {file}: {}", String::from_utf8_lossy(&o.stderr));
    Some(out)
}

/// The exit code of `objects`, linked in this order.
fn linked(dir: &Path, level: &str, objects: &[&str]) -> i32 {
    let main = object(dir, &["kiln++", level], "main.cpp").unwrap();
    let objects = [&[main.as_str()], objects].concat();
    ok_native(dir, &[&[level], &objects[..], &["-o", "a.exe"]].concat());
    Command::new(dir.join("a.exe")).status().unwrap().code().unwrap()
}

fn ok_native(dir: &Path, args: &[&str]) {
    let exe = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = Command::new(exe).current_dir(dir).args(args).output().unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

/// One unit by kiln and one by the clang of the level, in both roles and both
/// link orders: each reads 5. clang's code reads the data without a guard.
#[test]
fn linked_with_clang() {
    for (name, form) in FORMS {
        let dir = scratch::scratch(&format!("shared_storage_clang_{name}"));
        let header = format!(
            "constexpr int f();\n{}\nconstexpr int f() {{ return 5; }}\n",
            form.replace('@', "f()")
        );
        write_units(&dir, &header, "");
        for (level, clang) in LEVELS.into_iter().zip(["clang++-22", "clang++-19"]) {
            for (one, two) in
                [([clang].as_slice(), ["kiln++", level].as_slice()), (&["kiln++", level], &[clang])]
            {
                let (Some(a), Some(b)) =
                    (object(&dir, one, "one.cpp"), object(&dir, two, "two.cpp"))
                else {
                    eprintln!("skipping: {clang} not found");
                    continue;
                };
                for order in [[a.as_str(), &b], [&b, &a]] {
                    assert_eq!(linked(&dir, level, &order), 55, "{name} {level} {order:?}");
                }
            }
        }
    }
}

/// A program with a definition that only one unit has. That unit emits 5, the
/// other zero, and each function starts the variable where its guard is 0
/// (WP-6104). With the other first in the link, `one` of clang 19 and 22 reads
/// 0; g++ 13 reads 5.
#[test]
fn a_definition_in_one_unit_only() {
    for (name, form) in FORMS {
        let dir = scratch::scratch(&format!("shared_storage_one_unit_{name}"));
        let header = format!("extern const int v;\n{}\n", form.replace('@', "v + 1"));
        write_units(&dir, &header, "extern const int v = 4;");
        for level in LEVELS {
            let unit = |file| object(&dir, &["kiln++", level], file).unwrap();
            let (with, without) = (unit("one.cpp"), unit("two.cpp"));
            assert_eq!(linked(&dir, level, &[&with, &without]), 55, "{name} {level}");
            assert_eq!(linked(&dir, level, &[&without, &with]), 55, "{name} {level}");
        }
    }
}

/// A static local of an explicitly instantiated function, inside a namespace,
/// with the later definition in it: clang starts it, with a guard. If kiln
/// has it as data, its unit reads 0 when clang's object comes first.
#[test]
fn an_explicit_instantiation_in_a_namespace() {
    let dir = scratch::scratch("shared_storage_explicit");
    let header = "namespace N { constexpr int f();\n\
        template <class T> int &g() { static int m = f(); return m; }\ntemplate int &g<int>();\n\
        constexpr int f() { return 5; } }\ninline int &g() { return N::g<int>(); }\n";
    write_units(&dir, header, "");
    for (level, clang) in LEVELS.into_iter().zip(["clang++-22", "clang++-19"]) {
        let ours = object(&dir, &["kiln++", level], "one.cpp").unwrap();
        let Some(theirs) = object(&dir, &[clang], "two.cpp") else {
            eprintln!("skipping: {clang} not found");
            continue;
        };
        assert_eq!(linked(&dir, level, &[&ours, &theirs]), 55, "{level}, kiln first");
        assert_eq!(linked(&dir, level, &[&theirs, &ours]), CLANG_FIRST, "{level}, clang first");
    }
}
/// 55 is right. 5 (`one` reads 0) where the storage is data.
const CLANG_FIRST: i32 = 55;

/// g++ emits zero and a guard for such a variable. With g++'s object first in
/// the link, clang's unit reads 0; kiln's function starts it.
#[test]
fn linked_with_gcc() {
    for (name, form) in FORMS {
        let dir = scratch::scratch(&format!("shared_storage_gcc_{name}"));
        let header = format!(
            "constexpr int f();\n{}\nconstexpr int f() {{ return 5; }}\n",
            form.replace('@', "f()")
        );
        write_units(&dir, &header, "");
        let gcc = ["g++-13", "g++"].into_iter().find_map(|g| object(&dir, &[g], "two.cpp"));
        let Some(theirs) = gcc else {
            eprintln!("skipping: g++ not found");
            return;
        };
        for level in LEVELS {
            let ours = object(&dir, &["kiln++", level], "one.cpp").unwrap();
            assert_eq!(linked(&dir, level, &[&ours, &theirs]), 55, "{name} {level}");
            assert_eq!(linked(&dir, level, &[&theirs, &ours]), 55, "{name} {level}");
        }
    }
}

/// An importer reads such a variable as not constant and folds the storage at
/// the end of its own unit, from the text, a precompiled header, a module file
/// and one with a declaration image.
#[test]
fn every_file_kind_folds_the_storage() {
    let dir = scratch::scratch("shared_storage_files");
    let w = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    let header = "constexpr int f();\ninline const int *g() { static const int m = f(); return &m; }\n\
                  inline const int n = f() + 1;\nconstexpr int f() { return 5; }\n";
    let user = "int run();\nint u_n = __builtin_constant_p(n) ? 6 : run();\n\
                int u() { return *g() + *&n; }\n";
    let export = format!("export {}\n", header.trim_end().replace('\n', "\nexport "));
    w("h.h", header);
    w("m.cppm", &format!("export module m;\n{export}"));
    w("text.cpp", &format!("#include \"h.h\"\n{user}"));
    w("use.cpp", user);
    w("import.cpp", &format!("import m;\n{user}"));
    let image = ["-fkiln-bmi-kind=2", "-fkiln-bmi-image"];
    for level in LEVELS {
        let base = ["-std=c++20", "-w", level];
        ok(&dir, &[&base[..], &["-x", "c++-header", "h.h", "-o", "h.pch"]].concat());
        ok(&dir, &[&base[..], &["--precompile", "m.cppm", "-o", "m.pcm"]].concat());
        ok(&dir, &[&base[..], &image, &["--precompile", "m.cppm", "-o", "i.pcm"]].concat());
        // `n` has a call: started where it is declared, folded by an importer.
        for (kind, args, n, note) in [
            ("text", &["text.cpp"][..], 0, ""),
            ("pch", &["-include-pch", "h.pch", "use.cpp"], 0, "snapshot matches; restoring it"),
            ("module", &["-fmodule-file=m=m.pcm", "import.cpp"], 6, ""),
            (
                "image",
                &[image[0], image[1], "-fmodule-file=m=i.pcm", "import.cpp"],
                6,
                "from its declaration image",
            ),
        ] {
            let all = [&base[..], &["-v", "-S", "-emit-llvm", "-o", "-"], args].concat();
            let (ir, err) = ok(&dir, &all);
            assert!(err.contains(note), "{level} {kind}: {err}");
            let got = data(&ir);
            let value = |end: &str| {
                let v = got.split("; ").find(|v| v.split('=').next().unwrap().ends_with(end));
                v.unwrap_or_else(|| panic!("{kind} {end}: {got}")).rsplit(' ').next().unwrap()
            };
            assert_eq!(value("1gvE1m"), "5", "{level} {kind}: {got}");
            assert_eq!(value("u_n"), "0", "{level} {kind}: {got}");
            let n_of = if kind.starts_with('t') || kind == "pch" { "n" } else { "1n" };
            assert_eq!(value(n_of), n.to_string(), "{level} {kind}: {got}");
        }
    }
}

/// clang emits every variable of a named module's unit at the unit's end, the
/// global module fragment included, so there the temporary that a shared
/// reference extends has its value as data, whether the declaration knew it
/// (`at`) or not (`v`).
#[test]
fn a_module_unit_folds_the_temporaries() {
    const NOTED: &str = "constexpr int a[2] = {3, 4};\n\
        constexpr const int &at(double x) { return a[x / 0.0 > 0]; }\n";
    const LATE: &str = "struct P { int n; constexpr P(int x) : n(x) {} };\nextern const int v;\n";
    const VALUE: &str = "\nconst int v = 4;\n";
    let dir = scratch::scratch("module_temporaries");
    let user = "const void *user() { return &m; }\n";
    let export = "export module M;\n";
    let mut wrong = Vec::new();
    for (name, text) in [
        ("noted", format!("{export}{NOTED}export inline const int &m = at(1) + 1;\n{user}")),
        (
            "noted_block",
            format!("{export}{NOTED}export {{ inline const int &m = at(1) + 1; }}\n{user}"),
        ),
        ("late", format!("{export}{LATE}export inline const P &m = P(v + 1);{VALUE}{user}")),
        (
            "late_block",
            format!("{export}{LATE}export {{ inline const P &m = P(v + 1); }}{VALUE}{user}"),
        ),
        (
            "late_template",
            format!(
                "{export}{LATE}export template <class T> const P &m = P(v + 1);\n\
                 int u = m<int>.n;{VALUE}"
            ),
        ),
        ("fragment", format!("module;\n{LATE}inline const P &m = P(v + 1);{VALUE}{export}{user}")),
    ] {
        std::fs::write(dir.join("M.cppm"), text).unwrap();
        for level in LEVELS {
            let args = ["-std=c++20", "-w", level, "-S", "-emit-llvm", "M.cppm", "-o", "-"];
            let (ir, _) = ok(&dir, &args);
            let got = ir.lines().find(|l| l.starts_with("@_ZGR")).unwrap_or("none");
            if !got.contains(" i32 5") {
                wrong.push(format!("{name} {level}: {got}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
