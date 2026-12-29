//! The plain grade of an unmarked constant
//! (spec/ast.md §25.8, WP-5787): [`StaticInitFact::plain`], a promise made
//! only for a closed list of initializer forms.
//!
//! `static_init_plain/*.cpp` are the programs; `//= name word` on a line
//! gives the word of the variable `name` declared on it, and every variable
//! with a fact is listed. A second word is the one from C++20 on. For
//! `plain.cpp` and `instantiated.cpp` clang 19 and 22 and g++ 13, 14 and
//! 16.1 emit neither start-up code nor a guard (measured at -O0 and -O2,
//! C++17 to C++23). The other files say in their comments which compilers
//! run code.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use kiln_ast::Ast;
use kiln_ast::static_init::{StaticDestruction, StaticInit, StaticInitFact, StaticPlain};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

const LEVELS: [&str; 2] = ["-fclang-compat=22", "-fclang-compat=19"];

/// The facts of the unit `args` compile, with the line and name of the
/// declaration each is recorded on (one per entity), in declaration order.
fn facts(args: &[&str]) -> Vec<(u32, String, StaticInitFact)> {
    facts_and_errors(args).0
}

/// [`facts`], and how many errors the unit has.
fn facts_and_errors(args: &[&str]) -> (Vec<(u32, String, StaticInitFact)>, u32) {
    facts_with_mismatches(args, 0)
}

fn facts_with_mismatches(
    args: &[&str],
    expected: usize,
) -> (Vec<(u32, String, StaticInitFact)>, u32) {
    let mut cl: Vec<String> = vec!["-fsyntax-only".into(), "-w".into()];
    cl.extend(args.iter().map(|&a| a.to_owned()));
    let mut o = FrontEndOptions::default();
    o.static_init_facts = true;
    let r = run_front_end("kiln++", &cl, o, |fe| {
        assert_eq!(fe.ast.static_plain_mismatches(), expected, "{args:?}");
        let name = |ast: &Ast, d| {
            let n = ast.decls.get(d).name().as_ident();
            n.map_or(String::new(), |s| ast.symbols().as_str(s).to_owned())
        };
        let all = fe
            .ast
            .decls
            .ids()
            .filter_map(|d| {
                let f = fe.ast.static_init_fact(d)?;
                checked(f);
                if fe.ast.decls.var(d)?.init.is_none()
                    && (!fe.ast.is_var_definition(d)
                        || fe
                            .ast
                            .redecls_of(d)
                            .any(|r| fe.ast.decls.var(r).is_some_and(|v| v.init.is_some())))
                {
                    return None;
                }
                let line = fe.sm.line_col(fe.ast.decls.get(d).loc()).map_or(0, |l| l.line);
                Some((line, name(fe.ast, d), f))
            })
            .collect();
        (all, fe.diags.error_count())
    });
    r.unwrap_or_else(|e| panic!("{args:?}: {e:?}"))
        .value
        .unwrap_or_else(|| panic!("{args:?}: no front end"))
}

/// The facts of program text `src`.
fn facts_of(src: &str, args: &[&str]) -> Vec<(u32, String, StaticInitFact)> {
    let dir = scratch::scratch("static_init_plain");
    let main = dir.join("main.cpp");
    std::fs::write(&main, src).unwrap();
    let mut args = args.to_vec();
    args.push(main.to_str().unwrap());
    facts(&args)
}

/// The word of variable `name`, the last with a fact.
fn word(src: &str, args: &[&str], name: &str) -> &'static str {
    let all = facts_of(src, args);
    let f = all.iter().rfind(|f| f.1 == name).unwrap_or_else(|| panic!("no fact of {name}"));
    checked(f.2);
    f.2.plain.name()
}

/// The word is `yes` for a constant variable only.
fn checked(f: StaticInitFact) {
    assert!(f.plain != StaticPlain::Yes || f.init == StaticInit::Constant, "{f:?}");
    assert!(f.plain != StaticPlain::Yes || !f.late, "{f:?}");
    assert_eq!(f.is_plain(), f.plain == StaticPlain::Yes);
}

fn path(program: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/static_init_plain");
    dir.join(program).to_str().unwrap().to_owned()
}

/// The expected words of `program`, by line and name.
fn expected(program: &str, cxx20: bool) -> BTreeMap<(u32, String), String> {
    let text = std::fs::read_to_string(path(program)).unwrap();
    let mut want = BTreeMap::new();
    for (i, l) in text.lines().enumerate().filter(|(_, l)| !l.starts_with("//")) {
        for mark in l.split("//= ").skip(1) {
            let mut w = mark.split_whitespace();
            let name = w.next().unwrap().to_owned();
            let first = w.next().unwrap();
            let word = w.next().filter(|_| cxx20).unwrap_or(first);
            want.insert((u32::try_from(i + 1).unwrap(), name), word.to_owned());
        }
    }
    assert!(want.len() > 10, "{program}");
    want
}

/// Checks the words of `program` in every configuration.
fn check(program: &str) -> Vec<(u32, String, StaticInitFact)> {
    let (src, mut last, mut bad) = (path(program), Vec::new(), BTreeSet::new());
    for std in ["-std=c++17", "-std=c++20", "-std=c++23"] {
        let want = expected(program, std != "-std=c++17");
        for level in LEVELS {
            for target in ["--target=x86_64-linux-gnu", "--target=aarch64-linux-gnu"] {
                for sign in ["-fsigned-char", "-funsigned-char"] {
                    let args = [std, level, target, sign, &src];
                    last = facts(&args);
                    let mut seen = BTreeSet::new();
                    for (line, name, f) in &last {
                        checked(*f);
                        let at = (*line, name.clone());
                        let w = want.get(&at);
                        seen.insert(at);
                        if w.map(String::as_str) != Some(f.plain.name()) {
                            let got = f.plain.name();
                            bad.insert(format!("{line} {name}: {got} ({f:?}), want {w:?}"));
                        }
                    }
                    bad.extend(
                        want.keys()
                            .filter(|&w| !seen.contains(w))
                            .map(|w| format!("no fact: {w:?}")),
                    );
                }
            }
        }
    }
    assert!(bad.is_empty(), "{program}:\n{}", bad.into_iter().collect::<Vec<_>>().join("\n"));
    last
}

/// Every form on the closed list.
#[test]
fn closed_list() {
    for (_, name, f) in check("plain.cpp") {
        assert_eq!(f.destruction, Some(StaticDestruction::Trivial), "{name}");
    }
}

/// The list depends on the language mode in two places: the left shifts
/// (`shifts` in `not_plain.cpp`), and a closure, which initializes its
/// variable directly from C++17 on and through an elided constructor call
/// before.
#[test]
fn older_language_modes() {
    let src = "int a = 5, b = 1 << 30; int *p = &a; int t[4] = {1, 2}; const int k = 5; int r = k;\n\
               struct S { int a; int *p; }; S g[2] = {{1, &a}};\n\
               template <class T> struct X { static bool m; };\n\
               template <class T> bool X<T>::m = false; bool *use = &X<int>::m;\n\
               auto closure = [](int x) { return x; };\n\
               int captured = 1; auto by_default = [=](int x) { return x; };\n";
    for std in ["-std=c++11", "-std=c++14", "-std=c++17", "-std=c++20"] {
        for level in LEVELS {
            for (_, name, f) in facts_of(src, &[std, level]) {
                let old = matches!(std, "-std=c++11" | "-std=c++14");
                let other = name == "by_default" || name == "closure" && old;
                assert_eq!(f.plain.name(), if other { "other" } else { "yes" }, "{std} {name}");
                assert_eq!(f.init, StaticInit::Constant, "{std} {name}");
            }
        }
    }
}

/// The forms of real code, as static data members of class templates and
/// specializations of variable templates: both facts are quiet.
#[test]
fn instantiated_members() {
    for (_, name, f) in check("instantiated.cpp") {
        assert_eq!(f.destruction, Some(StaticDestruction::Trivial), "{name}");
        assert_eq!(f.init, StaticInit::Constant, "{name}");
    }
}

/// The neighbours of the listed forms, with their reasons.
#[test]
fn off_the_list() {
    check("not_plain.cpp");
}

/// A read of a constant that is declared more than once: the promise needs
/// the initializer on every declaration.
#[test]
fn a_constant_declared_more_than_once() {
    check("redeclared.cpp");
}

/// The attributes that let an address be null or be chosen at load time
/// are seen on a template too, for a read and for an address.
#[test]
fn load_time_attributes_of_templates() {
    check("load_time.cpp");
}

/// A member named only in an unevaluated operand is not instantiated: it
/// has no fact, and the variable that names it has its own.
#[test]
fn named_only_in_an_unevaluated_operand() {
    let src = "template <class T> struct Flag { static bool m; };\n\
               template <class T> bool Flag<T>::m = false;\n\
               struct Table { int (*call)(void *); void (*destroy)(void *); };\n\
               template <class T> struct Holder {\n\
                 static int call(void *) { return 1; }\n\
                 static void destroy(void *) {}\n\
                 static Table table;\n\
                 template <class U> static Table inner; };\n\
               template <class T> Table Holder<T>::table = {&call, &destroy};\n\
               template <class T> template <class U>\n\
               Table Holder<T>::inner = {&call, &destroy};\n\
               int size = sizeof(Flag<int>::m) + sizeof(Holder<int>::table)\n\
                 + sizeof(Holder<int>::inner<int>);\n\
               decltype(Flag<int>::m) flag = false;\n\
               decltype(Holder<int>::table) table_type = {};\n\
               decltype(Holder<int>::inner<int>) inner_type = {};\n\
               bool asks = noexcept(Flag<int>::m);\n";
    let used =
        "const void *use[] = {&Flag<long>::m, &Holder<long>::table, &Holder<long>::inner<int>};\n";
    let own = ["size", "flag", "table_type", "inner_type", "asks"];
    for level in LEVELS {
        for std in ["-std=c++17", "-std=c++20"] {
            let names = |src: &str| -> Vec<_> {
                facts_of(src, &[std, level]).into_iter().map(|f| (f.1, f.2.plain.name())).collect()
            };
            let got = names(src);
            let want = own.map(|n| (n.to_owned(), if n == "asks" { "other" } else { "yes" }));
            assert_eq!(got, want);
            // Instantiated for another argument: that member has a fact.
            let all = names(&format!("{src}{used}"));
            for name in ["m", "table", "inner"] {
                let of: Vec<_> = all.iter().filter(|f| f.0 == name).map(|f| f.1).collect();
                assert_eq!(of, ["yes"], "{name}");
            }
        }
    }
}

/// The word speaks for the initializer; the destructor has its own fact.
#[test]
fn destruction_is_beside_it() {
    let src = "struct S { int a; int *p; ~S(); };\nint ob;\nS v = {3, &ob};\n\
               S w = {3 + 2147483647, &ob};\n";
    let got = facts_of(src, &["-std=c++20"]);
    let of = |name: &str| got.iter().find(|f| f.1 == name).unwrap().2;
    assert!(of("v").is_plain());
    assert_eq!(of("v").destruction, Some(StaticDestruction::Registered));
    assert_eq!(of("w").plain.name(), "overflow");
    assert_eq!(of("w").destruction, Some(StaticDestruction::Registered));
}

/// A constant that is read must have its initializer on every declaration
/// (so on the first one), and before the point where the reader is first
/// instantiated.
#[test]
fn a_constant_defined_later() {
    for (src, name, want) in [
        // Only the definition comes later. g++ makes `a` dynamic.
        (
            "extern const int k; int a = k; extern const int k = 7;",
            "a",
            "depends_on_later_constant",
        ),
        (
            "extern const int k; template <class T> struct X { static int m; };\n\
             template <class T> int X<T>::m = k;\nint *use() { return &X<int>::m; }\n\
             extern const int k = 7;",
            "m",
            "other", // Marked late at the first instantiation.
        ),
        // The definition comes first, and is still not the first
        // declaration: no promise.
        ("extern const int k; extern const int k = 7; int a = k;", "a", "other"),
        (
            "extern const int k; template <class T> struct X { static int m; };\n\
             template <class T> int X<T>::m = k;\nextern const int k = 7;\n\
             int *use() { return &X<int>::m; }",
            "m",
            "other",
        ),
        ("struct K { static const int n; }; const int K::n = 8; int a = K::n;", "a", "other"),
        (
            "template <class T> struct K { static const int n; };\n\
             template <class T> const int K<T>::n = 8; int a = K<int>::n;",
            "a",
            "other",
        ),
        // Two definitions on the way, the first one later.
        (
            "extern const int k; const int c = k; int a = c; extern const int k = 7;",
            "a",
            "depends_on_later_constant",
        ),
        // On its first declaration.
        ("extern const int k = 7; int a = k;", "a", "yes"),
        ("template <class T> struct K { static const int n = 8; }; int a = K<int>::n;", "a", "yes"),
        ("template <class T> constexpr T c = 8; int a = c<int>;", "a", "yes"),
        (
            "template <class T> extern const T c; template <class T> const T c = 8; int a = c<int>;",
            "a",
            "other",
        ),
    ] {
        for level in LEVELS {
            assert_eq!(word(src, &["-std=c++20", level], name), want, "{level} {src}");
        }
    }
}

/// The class that declares the constant is completed only after the point
/// where the variable is first instantiated. clang takes the end of the
/// unit as another point of instantiation ([temp.point]/7) and emits static
/// data; every g++ rejects these programs.
#[test]
fn a_constant_first_declared_later() {
    let head = "template <class U> struct X { static int m; };\n\
                template <class U> int X<U>::m = U::k;\n";
    let first = "int *early() { return &X<T>::m; }\n";
    let class = "struct T { static const int k = 7; };\n";
    let late = format!("struct T;\n{head}{first}{class}");
    let early = format!("struct T;\n{head}{class}{first}");
    for level in LEVELS {
        assert_eq!(word(&late, &["-std=c++20", level], "m"), "other");
        assert_eq!(word(&early, &["-std=c++20", level], "m"), "yes");
    }
}

/// The address of a function that a resolver chooses at load time, or that
/// can be null, is off the list, and so is one with `target` at all.
#[test]
fn addresses_chosen_at_load_time() {
    let src = "extern \"C\" {\nint impl(); typedef int (*fp)(); static fp pick() { return impl; }\n\
               int resolved() __attribute__((ifunc(\"pick\")));\n}\n\
               __attribute__((target(\"default\"))) int versions() { return 0; }\n\
               __attribute__((target(\"sse4.2\"))) int versions() { return 1; }\n\
               __attribute__((target(\"avx2\"))) int one_target();\n\
               int imported() __attribute__((weak_import));\n\
               int (*a)() = resolved; int (*b)() = versions;\n\
               int (*d)() = imported; int (*e)() = one_target;\n\
               int defined() __attribute__((weak_import)); int defined() { return 3; }\n\
               int (*f)() = defined;\n\
               extern \"C\" int later(); int (*g)() = later;\n\
               extern \"C\" int later() __attribute__((ifunc(\"pick\")));\n";
    // On AArch64 a `target_version` twin is hidden, and the default version
    // is the function (spec/sema.md), as in clang. In g++ 14 a resolver
    // chooses the address of `f` when the program is loaded.
    let versions = "int f() { return 0; }\n\
                    int (*a)() = f;\n\
                    __attribute__((target_version(\"sve\"))) int f() { return 1; }\n\
                    int (*b)() = f;\n";
    for level in LEVELS {
        let args = ["-std=c++20", "--target=aarch64-linux-gnu", level];
        for (name, want) in [("a", "other"), ("b", "other")] {
            assert_eq!(word(versions, &args, name), want, "{name}");
        }
        let args = ["-std=c++20", "--target=x86_64-linux-gnu", level];
        for (name, want) in [
            ("a", "other"),
            ("b", "other"),
            ("d", "other"),
            ("e", "other"),
            ("f", "other"),
            ("g", "other"),
        ] {
            assert_eq!(word(src, &args, name), want, "{name}");
        }
    }
}

/// [expr.alignof] uses the alignment at the operand. Using the later
/// alignment would make the unsigned subtraction look like 8 - 2 and
/// give the aggregate a false yes even without debug assertions.
#[test]
fn alignment_before_the_enum_definition() {
    let src = r"
enum E : char;
constexpr int first = alignof(E);
constexpr int array = alignof(E[2]);
unsigned long wrapped[] = {alignof(E) - 2};
enum __attribute__((aligned(8))) E : char { X };
static_assert(first == 1 && array == 1);
";
    for level in LEVELS {
        let args = ["-std=c++20", level];
        for (name, want) in [("first", "yes"), ("array", "yes"), ("wrapped", "other")] {
            assert_eq!(word(src, &args, name), want, "{level} {name}");
        }
    }
}

/// The late alignment of `E` costs a plain answer here. The `other` is a known loss.
#[test]
fn alignment_mismatch_refuses_the_variable_and_its_reader() {
    for (before, after, name) in [
        ("int b = alignof(_Atomic(R));", "", "b"),
        ("constexpr int k = alignof(_Atomic(R));", "int x = k;", "x"),
        // No separate definition gives S::k its own fact. Both walks
        // get zero for x, so the disagreement must be caught at the read.
        ("struct S { static const int k = alignof(_Atomic(R)); };", "int x = S::k - S::k;", "x"),
    ] {
        let src = format!(
            "enum E : char; struct R {{ E e; char c; }};
             {before}
             enum __attribute__((aligned(8))) E : char {{ U }};
             {after}"
        );
        let dir = scratch::scratch("static_init_plain_mismatch");
        let main = dir.join("main.cpp");
        std::fs::write(&main, src).unwrap();
        for level in LEVELS {
            let args = ["-std=c++20", level, main.to_str().unwrap()];
            let (all, errors) = facts_with_mismatches(&args, 1);
            assert_eq!(errors, 0);
            let fact = all.iter().find(|f| f.1 == name).unwrap().2;
            assert_eq!(fact.init, StaticInit::Constant, "{level} {name}");
            assert_eq!(fact.plain.name(), "other", "{level} {name}");
        }
    }
}

#[test]
fn alignment_of_an_attributed_record_typedef() {
    let src =
        "struct S { int i; }; typedef S AS __attribute__((aligned(16))); int a = alignof(AS);";
    for level in LEVELS {
        assert_eq!(word(src, &["-std=c++20", level], "a"), "yes", "{level}");
    }
}

/// Array bounds in the operands of `sizeof` and `alignof`.
#[test]
fn bounds_in_operands() {
    check("bounds.cpp");
}

/// Attributes off the allow-list, wherever they are written and whatever
/// this compiler makes of them.
#[test]
fn attributes_off_the_list() {
    check("attributes.cpp");
}

/// The attributes that leave a promise in place, on a variable or on a
/// function: the lists of spec/ast.md §25.8.
const HARMLESS: &str = "__const abi_tag acquire_capability acquire_shared_capability aligned always_inline \
    analyzer_noreturn artificial assume_aligned cold const deprecated \
    exclude_from_explicit_instantiation gnu_inline hot internal_linkage leaf malloc maybe_unused \
    min_vector_width no_destroy no_specializations no_thread_safety_analysis nodebug nodiscard \
    noinline nonnull nonstring noreturn nothrow pure release_capability \
    release_shared_capability requires_capability returns_nonnull returns_twice scoped_lockable \
    sentinel try_acquire_capability try_acquire_shared_capability unused used visibility \
    warn_unused_result";

/// Every attribute name in the sources that decide which attributes this
/// compiler knows: a new one is off the list until it is written there and
/// here.
#[test]
fn every_known_attribute() {
    let sema = Path::new(env!("CARGO_MANIFEST_DIR")).join("../kiln_sema/src");
    let read = |f: &str| std::fs::read_to_string(sema.join(f)).unwrap();
    let decl = read("decl.rs");
    let body = decl.split_once("pub(crate) fn attr_kind_of(").unwrap().1;
    let known = body.split_once("\n}\n").unwrap().0;
    let mut names = BTreeSet::new();
    for text in [known, &read("attr_triage.rs"), &read("class_b_attrs.rs")] {
        // The string literals that are one lower-case name.
        for lit in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for name in lit.split('"').skip(1).step_by(2) {
                if !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                    names.insert(name.to_owned());
                }
            }
        }
    }
    assert!(names.len() > 250, "{}", names.len());
    let harmless: BTreeSet<_> = HARMLESS.split_whitespace().map(str::to_owned).collect();
    let dir = scratch::scratch("static_init_plain_known");
    let main = dir.join("main.cpp").to_str().unwrap().to_owned();
    let mut listed = BTreeSet::new();
    for name in &names {
        for args in ["", "(1)", "(\"hidden\")"] {
            let a = format!("__attribute__(({name}{args}))");
            let src = format!(
                "{a} extern int v; int *a = &v;\n{a} void *f(void *); void *(*b)(void *) = f;\n\
                 {a} constexpr int k = 5; int c = k;\nconstexpr int u = 6; int base = u;\n"
            );
            std::fs::write(&main, src).unwrap();
            let target = "--target=x86_64-linux-gnu";
            let (got, errors) = facts_and_errors(&["-std=c++20", target, &main]);
            // Not with these arguments, or not on all of the three.
            if errors != 0 {
                continue;
            }
            let yes = |n: &str| got.iter().any(|f| f.1 == n && f.2.plain == StaticPlain::Yes);
            assert!(yes("base"), "{a}: {got:?}");
            if yes("a") || yes("b") || yes("c") {
                listed.insert(name.clone());
            }
        }
    }
    assert_eq!(listed, harmless);
}

/// What a pragma or a file-scope `asm` can do to any declaration of the
/// unit, whatever it names: the words of an address and of a read constant.
#[test]
fn pragmas_and_file_scope_asm() {
    let word_pair = |line: &str, args: &[&str]| {
        let src = format!(
            "extern int v; constexpr int k = 5; int *before = &v;\n{line}\n\
             int *a = &v; int c = k; int lit = 1;\n"
        );
        assert_eq!(word(&src, args, "lit"), "yes", "{line}");
        assert_eq!(word(&src, args, "before"), word(&src, args, "a"), "{line}");
        (word(&src, args, "a"), word(&src, args, "c"))
    };
    // Every pragma of the lists.
    let lines = |pragmas: &str| -> String {
        let pragmas: Vec<_> = pragmas.split('|').map(str::trim).collect();
        format!("#pragma {}\n", pragmas.join("\n#pragma "))
    };
    let mut unscoped = lines(
        "STDC FP_CONTRACT ON | align=reset | bss_seg() | code_seg() | const_seg() | data_seg() | \
         comment(lib, \"x\") | region x | endregion | float_control(precise, on) | intrinsic(f) | \
         mark x | ms_struct off | options align=reset | pack() | section(\"x\") | unused(v) | \
         warning(disable: 1) | GCC aarch64 \"x\" | GCC diagnostic push | GCC diagnostic pop | \
         GCC novector | GCC push_options | GCC optimize(\"O2\") | GCC target(\"avx2\") | \
         GCC reset_options | GCC pop_options | GCC visibility push(hidden) | GCC visibility pop | \
         clang __debug nosuch | clang attribute push | clang attribute pop | \
         clang diagnostic push | clang diagnostic pop | clang fp contract(off) | \
         clang max_tokens_here 1000000 | clang max_tokens_total 1000000 | clang optimize on | \
         clang section bss=\"\"",
    );
    for directive in "atomic barrier cancel cancellation critical distribute flush for loop masked \
         master ordered parallel section sections simd single target task taskgroup taskloop \
         taskwait taskyield teams"
        .split_whitespace()
    {
        writeln!(unscoped, "#pragma omp {directive}").unwrap();
    }
    let loops: Vec<_> = "unroll|nounroll|unroll_and_jam|nounroll_and_jam|GCC ivdep|GCC nounroll|\
         GCC unroll 1|clang loop vectorize(enable)"
        .split('|')
        .map(|p| format!("#pragma {p}\n    for (int i = 0; i < 9; ++i) {{}}\n"))
        .collect();
    let statements = format!("void loops() {{\n{}}}", loops.concat());
    for level in LEVELS {
        let args = ["-std=c++17", level];
        for line in [
            "",
            "#pragma pack(1)",
            "#pragma GCC visibility push(hidden)",
            "#pragma GCC push_options",
            "#pragma GCC diagnostic push",
            "#pragma clang diagnostic push",
            "#pragma STDC FP_CONTRACT ON",
            "#pragma region x",
            "asm(\".globl _Zx\");",
            "asm(\"\");",
            &unscoped,
            &statements,
            // The one entity with the symbol is known, and weak itself.
            "extern \"C\" int named();\n#pragma weak named",
            "extern int named;\n#pragma weak named",
            "#pragma weak named\nextern \"C\" int named();",
        ] {
            assert_eq!(word_pair(line, &args), ("yes", "yes"), "{line}");
        }
        for line in [
            // g++ 13, 14 and 16.1 match the symbol's name.
            "#pragma weak nowhere",
            "#pragma weak nowhere = other",
            "#pragma weak named\nint named();",
            "int named();\n#pragma weak named",
            "struct named;\n#pragma weak named",
            "#pragma redefine_extname nowhere other",
            "asm(\".weak v\");",
            "asm(\".globl v\\n.weak v\");",
            // Only one name after `.globl` is read.
            "asm(\".globl v, w\");",
            "asm(\".globl v .weak v\");",
            "asm(\"nop\");",
        ] {
            assert_eq!(word_pair(line, &args), ("other", "yes"), "{line}");
        }
        for line in [
            "#pragma init_seg(lib)",
            "#pragma omp threadprivate(v)",
            "#pragma omp declare target",
            "#pragma GCC nosuch",
            "#pragma nosuch",
            "_Pragma(\"nosuch\")",
        ] {
            assert_eq!(word_pair(line, &args), ("other", "other"), "{line}");
        }
    }
}

/// Each attribute counts when it is the only one of its unit.
#[test]
fn one_load_time_attribute_in_the_unit() {
    let end = "int (*a)() = g;";
    for (attributed, end) in [
        ("extern int g __attribute__((weak));", "int *a = &g;"),
        ("extern int g __attribute__((weak_import));", "int *a = &g;"),
        ("extern int g __attribute__((selectany));", "int *a = &g;"),
        ("static int g() __attribute__((weakref(\"h\")));", end),
        (
            "extern \"C\" { typedef int (*fp)(); static fp pick() { return 0; }\n\
             int g() __attribute__((ifunc(\"pick\"))); }",
            end,
        ),
        (
            "__attribute__((target(\"default\"))) int g() { return 0; }\n\
             __attribute__((target(\"sse4.2\"))) int g() { return 1; }",
            end,
        ),
        ("__attribute__((target_clones(\"avx2\", \"default\"))) int g() { return 0; }", end),
        (
            "struct S { __attribute__((target_clones(\"avx2\", \"default\"))) friend int g(); };\n\
             int g();",
            end,
        ),
        // The later declarations are not joined to the one with the versions.
        (
            "int (*h())() { __attribute__((target_clones(\"avx2\", \"default\"))) int g(); return g; }\n\
             int g();",
            end,
        ),
        (
            "namespace A { extern \"C\" __attribute__((target_clones(\"avx2\", \"default\"))) int g(); }\n\
             namespace B { extern \"C\" int g(); }\nusing B::g;",
            end,
        ),
        (
            "template <class T> struct X { __attribute__((target_clones(\"avx2\", \"default\"))) static int g() { return 1; } };",
            "int (*a)() = X<int>::g;",
        ),
        // So a version of one function counts for the address of every other.
        ("__attribute__((target_clones(\"avx2\", \"default\"))) int h(); int g();", end),
        ("__attribute__((cpu_dispatch(ivybridge, generic))) int h(); int g();", end),
        ("int g(); __attribute__((target_version(\"avx2\"))) int g();", end),
        ("__attribute__((cpu_specific(ivybridge))) int g() { return 0; }", end),
        ("__attribute__((cpu_dispatch(ivybridge, generic))) int g();", end),
    ] {
        for level in LEVELS {
            let args = ["-std=c++17", "--target=x86_64-linux-gnu", level];
            assert_eq!(word(&format!("{attributed}\n{end}"), &args, "a"), "other", "{attributed}");
        }
    }
}

/// An attribute that goes into the type is not on the list either. The
/// checks of the declaration's attributes never see it.
#[test]
fn attributes_that_go_into_the_type() {
    for (attributed, end) in [
        ("__attribute__((ms_abi)) int g();", "auto a = g;"),
        ("int g() __attribute__((ms_abi));", "auto a = g;"),
        ("extern __attribute__((mode(DI))) int g;", "auto a = &g;"),
        ("extern int g __attribute__((mode(DI)));", "auto a = &g;"),
    ] {
        for level in LEVELS {
            let args = ["-std=c++17", "--target=x86_64-linux-gnu", level];
            assert_eq!(word(&format!("{attributed}\n{end}"), &args, "a"), "other", "{attributed}");
        }
    }
}

/// A table of objects whose constructor asks whether it is evaluated as a
/// constant, like `std::string_view` from C++17 on: g++ 13 and 14 fill
/// `tab` at program start and every other compiler folds it. A constructor
/// is off the list, so the forms that all of them fold (a single object, a
/// `constexpr` table) get no promise either.
#[test]
fn a_table_that_one_compiler_fills_at_start_up() {
    let src = "struct View {\n  const char *p; unsigned long n;\n\
               static constexpr unsigned long length(const char *s) {\n\
                 if (!__builtin_is_constant_evaluated()) return __builtin_strlen(s);\n\
                 unsigned long n = 0; while (s[n]) ++n; return n; }\n\
               constexpr View(const char *s) : p(s), n(length(s)) {}\n\
               constexpr unsigned long size() const { return n; } };\n\
               extern const View tab[2];\n\
               template <class T> struct X { static int m; };\n\
               template <class T> int X<T>::m = (int)tab[0].size() + 1;\n\
               const View tab[2] = {\"ab\", \"c\"};\n\
               extern const View one; const View one = \"ab\";\n\
               constexpr View constant_table[2] = {\"ab\", \"c\"};\n\
               template <class T> struct Text { static char value[4]; };\n\
               template <class T> char Text<T>::value[4] = \"\";\n\
               const void *use[] = {&X<int>::m, Text<int>::value};\n";
    for level in LEVELS {
        let got = facts_of(src, &["-std=c++17", level]);
        let of = |name: &str| {
            let f = got.iter().find(|f| f.1 == name).unwrap_or_else(|| panic!("{name}: {got:?}")).2;
            (f.init, f.plain.name())
        };
        for name in ["tab", "one", "constant_table", "value"] {
            assert_eq!(of(name), (StaticInit::Constant, "other"), "{name}");
        }
        assert_eq!(of("m").1, "other");
    }
}

/// Programs whose constants some compiler starts at run time, because it
/// keeps the failure of an evaluation made before a definition was seen
/// (WP-5804, `tests/late_definition_init`), or evaluates less deeply: in all
/// of them only what those constants read is plain.
#[test]
fn constants_started_by_some_compiler() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/late_definition_init");
    let mut programs = 0;
    for f in std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()) {
        let name = f.file_name().unwrap().to_str().unwrap();
        if !(name.contains("late_const_") || name.contains("i3_nested_")) {
            continue;
        }
        programs += 1;
        let got = facts(&["-std=c++20", f.to_str().unwrap()]);
        let plain = |f: &(u32, String, StaticInitFact)| f.2.is_plain();
        let m: Vec<_> = got.iter().filter(|f| ["m", "q", "k"].contains(&&*f.1)).collect();
        assert!(!m.is_empty() && !m.into_iter().any(plain), "{name}: {got:?}");
    }
    assert!(programs >= 20, "{programs}");
    let deep = "constexpr int late(int);\n\
                constexpr int f(int n) { return n ? f(n - 1) + 1 : 0; }\n\
                int v = __builtin_constant_p(late(1)) ? 1 : f(600);\n\
                constexpr int late(int i) { return i; }\n";
    assert_eq!(word(deep, &["-std=c++20"], "v"), "other");
}

/// Another verdict than `constant` has a reason too, never `yes`.
#[test]
fn reasons_of_other_verdicts() {
    let src = "int f(); int dynamic = f();\nint ob; long early = (long)&ob;\n\
               int over = 1 + 2147483647;\nconstexpr int later(); int folds = later();\n\
               constexpr int later() { return 1; }\nint gone = undeclared;\n";
    let got = facts_of(src, &["-std=c++20", "-ferror-limit=0"]);
    let of = |name: &str| got.iter().find(|f| f.1 == name).map(|f| (f.2.init, f.2.plain.name()));
    assert_eq!(of("dynamic"), Some((StaticInit::Dynamic, "other")));
    assert_eq!(of("early"), Some((StaticInit::EarlyStatic, "other")));
    assert_eq!(of("over"), Some((StaticInit::Dynamic, "overflow")));
    assert_eq!(of("folds"), Some((StaticInit::Dynamic, "other")));
    assert!(of("gone").is_none_or(|x| x.1 == "other"));
}

/// The walk has a nesting limit; beyond it there is no promise.
#[test]
fn nesting_limit() {
    let nested = |n: usize| format!("int a = {}7{};", "(".repeat(n), ")".repeat(n));
    let arrays = |n: usize| {
        let list = |x: &str| format!("{}{x}{}", "{".repeat(n), "}".repeat(n));
        format!("int a{} = {};", "[1]".repeat(n), list("7"))
    };
    let pointers = |n: usize| format!("int a = sizeof(int {});", "*".repeat(n));
    for level in LEVELS {
        let args = ["-std=c++20", level];
        assert_eq!(word(&nested(255), &args, "a"), "yes");
        assert_eq!(word(&nested(256), &args, "a"), "other");
        assert_eq!(word(&arrays(100), &args, "a"), "yes");
        assert_eq!(word(&pointers(50), &args, "a"), "yes");
        assert_eq!(word(&pointers(300), &args, "a"), "other");
    }
}

/// A chain of constants has no length limit, and each answer is that of its
/// own walk, whichever variable is asked first.
#[test]
fn chains_of_constants() {
    let chain = |first: &str| {
        let mut s = format!("constexpr int k0 = {first};\n");
        for i in 1..2000 {
            writeln!(s, "constexpr int k{i} = k{} + 0;", i - 1).unwrap();
        }
        // Declared before the chain, so walked first.
        format!("struct Late {{ static int m; }};\n{s}int Late::m = k1999;\n")
    };
    for (first, want) in [("7", "yes"), ("7 < 8", "other")] {
        let got = facts_of(&chain(first), &["-std=c++20"]);
        assert_eq!(got.len(), 2001, "{:?}", got.last());
        for (_, name, f) in got {
            assert_eq!(f.plain.name(), want, "{name}");
        }
    }
}

/// With the option off nothing is recorded.
#[test]
fn off_by_default() {
    let cl = ["-fsyntax-only", "-std=c++20", &path("plain.cpp")].map(str::to_owned);
    let n = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        fe.ast.decls.ids().filter(|&d| fe.ast.static_init_fact(d).is_some()).count()
    });
    assert_eq!(n.unwrap().value, Some(0));
}

/// The names and words, without the lines.
fn words(facts: Vec<(u32, String, StaticInitFact)>) -> Vec<String> {
    facts.into_iter().map(|(_, n, f)| format!("{n} {:?}", (f.init, f.plain.name()))).collect()
}

/// The answers are computed by the unit that asks: a header read as text
/// or as a module's interface, replayed or from its declaration image, gives
/// the same ones. Nothing is stored in the module file. The precompiled
/// header is `pch_snapshot::tests::static_plain_survives_real_pch_restore`.
#[test]
fn same_through_module_and_image() {
    let dir = scratch::scratch("static_init_plain_import");
    let file = |n: &str| dir.join(n).to_str().unwrap().to_owned();
    let kiln = |args: &[&str]| {
        let exe = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        let o = std::process::Command::new(exe).args(args).output().unwrap();
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{args:?}: {err}");
        err
    };
    let (interface, pcm, user) = (file("M.cppm"), file("M.pcm"), file("user.cpp"));
    let body = std::fs::read_to_string(path("carried.h")).unwrap();
    // One declaration a line; a member is exported with its class.
    let line = |l: &str| {
        let export = !l.starts_with(['/', '#']) && !l.contains("X<T>::");
        format!("{}{l}\n", if export { "export " } else { "" })
    };
    let source = std::fs::read_to_string(path("carried.cpp")).unwrap();
    let user_of = "int *to_x = &x;\n";
    let programs = [
        (&*body, &*source),
        ("#pragma weak nowhere\nextern int x;\n", user_of),
        ("extern int x;\n#pragma nosuch\n", user_of),
    ];
    for (level, (body, source)) in LEVELS.into_iter().flat_map(|l| programs.map(|p| (l, p))) {
        let (header, main) = (file("text.h"), file("text.cpp"));
        std::fs::write(&header, body).unwrap();
        std::fs::write(&main, source).unwrap();
        let exported: String = body.lines().map(line).collect();
        std::fs::write(&interface, format!("export module M;\n{exported}")).unwrap();
        std::fs::write(&user, format!("import M;\n{source}")).unwrap();
        let base = ["-std=c++20", level, "-w"];
        let with = |more: &[&str]| facts(&[&base[..], more].concat());
        let text = words(with(&["-include", &header, &main]));
        let want = if source == user_of {
            &["to_x (Constant, \"other\")"][..]
        } else {
            &[
                "m (Constant, \"yes\")",
                "v (EarlyStatic, \"non_finite\")",
                "bad (Dynamic, \"overflow\")",
                "o (Constant, \"builtin_call\")",
                "to_later (Constant, \"other\")",
                "to_lost (Constant, \"other\")",
                "to_lost_template (Constant, \"other\")",
                "to_kept (Constant, \"yes\")",
            ]
        };
        for want in want {
            assert!(text.iter().any(|w| w == want), "{want}: {text:?}");
        }
        // A module file has facts of its own only where the importer's
        // copies are definitions: compare by name.
        let by_name = |w: Vec<String>| w.into_iter().collect::<BTreeSet<_>>();
        let import = format!("-fmodule-file=M={pcm}");
        for image in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
            let make = ["-x", "c++-module", "--precompile", &interface, "-o", &pcm, image];
            kiln(&[&base[..], &make].concat());
            // The image is there, and the importer reads it.
            let on = image == "-fkiln-bmi-image";
            let capsule = kiln_pp::bmi::read_file(Path::new(&pcm)).unwrap();
            assert_eq!(capsule.section(kiln_pp::bmi::SECTION_IMAGE).is_some(), on);
            let read = ["-v", "-fsyntax-only", image, &import, &user];
            let err = kiln(&[&base[..], &read].concat());
            assert_eq!(err.contains("imported 'M' from its declaration image"), on, "{err}");
            let got = by_name(words(with(&[image, &import, &user])));
            assert_eq!(got, by_name(text.clone()), "{image}");
        }
    }
}

#[test]
fn every_late_definition_program_has_consistent_facts() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/late_definition_init");
    let mut count = 0;
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "cpp") {
            continue;
        }
        count += 1;
        for level in LEVELS {
            // The helper checks every fact before filtering redeclarations.
            facts(&["-std=c++20", level, path.to_str().unwrap()]);
        }
    }
    assert!(count >= 500);
}

#[test]
fn a_late_adl_choice_is_not_plain() {
    let src = "int dyn(); struct S {};
        template<class T, class = void> struct Has { static const int value; };
        template<class T, class V> const int Has<T, V>::value = dyn();
        template<class T> struct Has<T, decltype(void(g(T())))> { static constexpr int value = 2; };
        template<class T> struct Y { static int m; };
        template<class T> int Y<T>::m = Has<T>::value;
        int first() { return Y<S>::m; }
        void g(S);";
    for level in LEVELS {
        let rows = facts_of(src, &["-std=c++20", level]);
        let f = rows.iter().find(|r| r.1 == "m").unwrap().2;
        checked(f);
        assert!(f.late && f.init == StaticInit::Constant, "{f:?}");
        assert_eq!(f.plain.name(), "other");
    }
}

/// These are kiln's measured answers under §25.8. For an unconditional
/// promise across the measured compilers each example would need `other`.
#[test]
fn measured_limits() {
    let partial = "int dyn(); template<class T> struct Late;
        template<class T, class = void> struct S { static const int v; };
        template<class T, class V> const int S<T, V>::v = dyn();
        template<class T> struct S<T, decltype(void(sizeof(Late<T>)))> {
            static constexpr int v = 1;
        };
        template<class T> struct X { static int m; };
        template<class T> int X<T>::m = S<T>::v;
        int *r = &X<int>::m;
        template<class T> struct Late {};";
    let enumerator = partial.replace("static constexpr int v = 1;", "enum { v = 1 };");
    let aligned = "enum E : char; enum __attribute__((aligned(8))) E : char { U };
        int z = 1 / (int)(alignof(E) - 1);";
    let friend = "template<class T> int gt();
        struct S { __attribute__((weak)) friend int gt<int>(); };
        int (*y)() = gt<int>;";
    let trailing = "auto g() -> int __attribute__((weak)); int (*y)() = g;";
    let body = r#"int g(); int (*y)() = g; void h() { asm(".weak _Z1gv"); }"#;
    let pragma = r#"#define hh gg
        #pragma weak hh
        #undef hh
        extern "C" int gg();
        extern "C" int hh();
        int (*z)() = hh;"#;
    for (src, name, want) in [
        (partial, "m", "yes"),
        (&enumerator, "m", "yes"),
        (aligned, "z", "other"),
        (friend, "y", "yes"),
        (trailing, "y", "yes"),
        (body, "y", "yes"),
        (pragma, "z", "yes"),
    ] {
        for level in LEVELS {
            let answer = word(src, &["-std=c++20", level], name);
            assert_eq!(answer, want, "{level} {src}");
        }
    }
}

#[test]
fn measured_layout_in_integer_and_aggregate_initializers() {
    let record = "enum E : char; struct S { E e; char c; }; int a = sizeof(S);
        unsigned long t[] = {sizeof(S) - 3, alignof(S) - 2};
        enum __attribute__((aligned(8))) E : char { U }; int b = sizeof(S);";
    let alias = "typedef int AI __attribute__((aligned(16))); int a = alignof(AI);
        unsigned long t[] = {alignof(AI) - 5, sizeof(AI)};";
    for level in LEVELS {
        let args = ["-std=c++20", level];
        // S kept its original layout. Subtracting 3 from its size or
        // 2 from its alignment wraps, so the aggregate is off the list.
        assert_eq!(
            words(facts_of(record, &args)),
            [r#"a (Constant, "yes")"#, r#"t (Constant, "other")"#, r#"b (Constant, "yes")"#,]
        );
        assert_eq!(
            words(facts_of(alias, &args)),
            [r#"a (Constant, "yes")"#, r#"t (Constant, "yes")"#,]
        );
        let arrays = "enum E : char; struct S { E e; char c; };
            int n = sizeof(S[2]); int k = alignof(S[2]);
            enum __attribute__((aligned(8))) E : char { U };";
        assert_eq!(
            words(facts_of(arrays, &args)),
            [r#"n (Constant, "yes")"#, r#"k (Constant, "yes")"#,]
        );
    }
}
