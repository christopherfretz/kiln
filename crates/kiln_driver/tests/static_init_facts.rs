//! The static-initialization facts (spec/ast.md §25, WP-3650): with
//! `-fkiln-static-init-facts` (`FrontEndOptions::static_init_facts`) sema
//! records, at the end of the translation unit, how each variable of
//! static or thread storage duration is initialized and destroyed, and
//! code generation reads the record. The tests check facts and reliance
//! flags through the front-end entry, compare IR with the option on and
//! off and check how code generation uses the recorded values.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use kiln_ast::Ast;
use kiln_ast::consts::{ConstValue, PtrBase, Scalar};
use kiln_ast::ids::DeclId;
use kiln_ast::static_init::{
    NotEvaluatedWhy, NotPlain, StaticDestruction, StaticInit, StaticInitFact, StaticPlain,
};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

/// A fresh temporary directory, removed when dropped.
struct Scratch(scratch::ScratchDir);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = scratch::scratch(name);
        Scratch(dir)
    }

    fn write(&self, name: &str, bytes: &str) -> String {
        let p = self.0.join(name);
        std::fs::write(&p, bytes).unwrap();
        p.to_str().unwrap().to_owned()
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

fn kiln() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn ident(ast: &Ast, d: DeclId) -> &str {
    ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s))
}

/// The recorded fact of every named variable that has one, by name (a
/// name with several facts keeps the first; the tests use distinct
/// names).
///
/// Whether the variable is plain is left out ([`UNSAID`]):
/// `static_init_plain.rs` tests that answer.
fn facts(src: &str, extra: &[&str]) -> (Scratch, BTreeMap<String, StaticInitFact>) {
    let s = Scratch::new("facts");
    let main = s.write("main.cpp", src);
    let mut cl: Vec<String> = vec!["-fsyntax-only".into(), "-std=c++26".into(), "-w".into()];
    cl.extend(extra.iter().map(|&a| a.to_owned()));
    cl.push(main);
    let mut o = FrontEndOptions::default();
    o.static_init_facts = true;
    let r = run_front_end("kiln++", &cl, o, |fe| {
        assert!(fe.ast.static_init_facts);
        let mut m = BTreeMap::new();
        for d in fe.ast.decls.ids() {
            if let Some(f) = fe.ast.static_init_fact(d) {
                let f = StaticInitFact { plain: UNSAID, ..f };
                m.entry(ident(fe.ast, d).to_owned()).or_insert(f);
            }
        }
        m
    })
    .unwrap();
    (s, r.value.unwrap())
}

/// `Ast::static_init_value` answers for a variable whose word is `constant`
/// and has an initializer to evaluate, and for no other: not for one whose
/// value the end of the unit would give (`late`, `folded`), nor for a
/// value that names an automatic object.
#[test]
fn value_of_constant_words_only() {
    let s = Scratch::new("value");
    let main = s.write(
        "main.cpp",
        "constexpr int f();\n\
         int late = f();\n\
         inline int t() { static int folded = f(); return folded; }\n\
         int inst = sizeof(t());\n\
         int seven = 7; const double half = 0.5; int zero; constinit thread_local long tl = 3;\n\
         int &ref = seven; struct S { int a; }; S s{4}; S trivial;\n\
         int run(); int dyn = run();\n\
         template <class T> struct M { static int member; };\n\
         template <class T> int M<T>::member = 5;\n\
         int g() { return t() + M<int>::member; }\n\
         constexpr int f() { return 9; }\n",
    );
    let cl: Vec<String> =
        ["-fsyntax-only", "-std=c++20", "-w", &main].iter().map(|&a| a.to_owned()).collect();
    let values = |on: bool| {
        let mut o = FrontEndOptions::default();
        o.static_init_facts = on;
        run_front_end("kiln++", &cl, o, |fe| {
            let ast = fe.ast;
            let mut m = BTreeMap::new();
            for d in ast.decls.ids().filter(|&d| ast.decls.var(d).is_some()) {
                if let Some(v) = ast.static_init_value(d) {
                    let text = match ast.consts.get(v) {
                        ConstValue::Scalar(Scalar::Int { bits, .. }) => bits.words()[0].to_string(),
                        ConstValue::Scalar(Scalar::Pointer { base: PtrBase::Decl(x), .. }) => {
                            format!("&{}", ident(ast, x))
                        }
                        ConstValue::Scalar(Scalar::Float { .. }) => "float".to_owned(),
                        ConstValue::Aggregate(_) => "aggregate".to_owned(),
                        ConstValue::Scalar(_) => "other".to_owned(),
                    };
                    m.insert(ident(ast, d).to_owned(), text);
                }
            }
            m
        })
        .unwrap()
        .value
        .unwrap()
    };
    assert!(values(false).is_empty());
    let got: Vec<(String, String)> = values(true).into_iter().collect();
    let got: Vec<(&str, &str)> = got.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    assert_eq!(
        got,
        [
            ("half", "float"),
            ("inst", "4"),
            ("member", "5"),
            ("ref", "&seven"),
            ("s", "aggregate"),
            ("seven", "7"),
            ("tl", "3"),
        ]
    );
}

/// The IR of `src` with the option off and with it on.
fn ir_off_on(s: &Scratch, src: &str, extra: &[&str]) -> (String, String) {
    let main = s.write("main.cpp", src);
    let ir = |on: bool, out: &str| {
        let mut c = Command::new(kiln());
        c.args(["-std=c++26", "-w", "-S", "-emit-llvm"]).args(extra);
        if on {
            c.arg("-fkiln-static-init-facts");
        }
        let o = c.arg(&main).arg("-o").arg(out).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        std::fs::read_to_string(out).unwrap()
    };
    (ir(false, &s.path("off.ll")), ir(true, &s.path("on.ll")))
}

/// Compiles `src` to IR with the option off and on, and asserts the two
/// are the same; returns the IR.
fn same_ir(src: &str, extra: &[&str]) -> (Scratch, String) {
    let s = Scratch::new("ir");
    let (off, on) = ir_off_on(&s, src, extra);
    assert_eq!(off, on, "the IR differs with -fkiln-static-init-facts");
    (s, off)
}

const UNSAID: StaticPlain = StaticPlain::No(NotPlain::Other);

fn fact(init: StaticInit, destruction: StaticDestruction) -> StaticInitFact {
    StaticInitFact { init, late: false, plain: UNSAID, destruction: Some(destruction) }
}

use StaticDestruction::{Constant as DConst, Registered, Trivial};
use StaticInit::{Constant, Dynamic, EarlyStatic, NotEvaluated};

fn check(src: &str, extra: &[&str], want: &[(&str, StaticInitFact)]) -> (Scratch, String) {
    let (_dir, got) = facts(src, extra);
    for (name, f) in want {
        assert_eq!(got.get(*name), Some(f), "{name}: {got:?}");
    }
    same_ir(src, extra)
}

/// A member whose declaration already evaluated it has its constant
/// in the debug entry either way. With the facts, a member that waits
/// for the end of the unit has it too. Nothing else in the IR differs.
#[test]
fn debug_info_has_the_constant_of_a_static_member() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/codegen");
    let file = |n: &str| std::fs::read_to_string(root.join(n)).unwrap();
    let member = "struct S { static inline int x = 5; }; int f() { return S::x; }\n".to_owned();
    // Members with a constant: with the facts, without them.
    let cases = [
        (member, 1, 0),
        (file("class_static_members.cpp"), 4, 3),
        (file("var_template_defined_after_use.cpp"), 2, 2),
        (file("used_member_implicit_inst.cpp"), 1, 0),
    ];
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for (i, (src, with, without)) in cases.iter().enumerate() {
            let s = Scratch::new("debug");
            let (off, on) = ir_off_on(&s, src, &["-std=c++23", "-g", level]);
            let count = |ir: &str| ir.matches(", extraData: ").count();
            assert_eq!((count(&on), count(&off)), (*with, *without), "{level} case {i}");
            for (a, b) in off.lines().zip(on.lines()) {
                let entry = a == b
                    || b.split_once(", extraData: ").is_some_and(|(b, _)| {
                        b.contains("DIFlagStaticMember") && a == format!("{b})")
                    });
                assert!(entry, "{level} case {i}:\n{a}\n{b}");
            }
            assert_eq!(off.lines().count(), on.lines().count(), "{level} case {i}");
            if i == 0 {
                assert!(on.contains("DIFlagStaticMember, extraData: i32 5)"), "{level}: {on}");
            }
        }
    }
}

/// The IR takes the value of a temporary of extended lifetime from the
/// facts: the temporary is emitted initialized, and what reads it folds.
#[test]
fn temporaries_of_extended_lifetime() {
    let src = "struct A { int a; };\nconst A &l = A{6};\nA &&m = A{7};\nconst int &n = l.a;\n\
               struct L { const A &r; int i; };\nL ag{A{8}, 9};\nstruct D { ~D(); };\n\
               const D &d = D();\nint use() { static const A &s = A{11}; return s.a + m.a + n; }\n";
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let (_s, ir) = same_ir(src, &[level]);
        for value in ["i32 6", "i32 7", "i32 8", "i32 11"] {
            assert!(ir.contains(&format!("{{ {value} }}")), "{level} {value}: {ir}");
        }
        same_ir(src, &[level, "-g"]);
    }
}

/// The evaluator reads the temporary recorded for a variable template
/// specialization when it folds the return value (spec/ast.md §25.2).
#[test]
fn a_variable_template_reads_its_extended_temporary() {
    let src = "template <class T> const T &vt = T{17}; int h() { return vt<int>; }\n";
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let s = Scratch::new("template-temporary");
        let (_, on) = ir_off_on(&s, src, &[level]);
        assert!(on.contains("ret i32 17"), "{level}: {on}");
    }
}

/// At level 19 the out-of-range enum conversion leaves a reliance flag.
/// Readers inherit it through references, including a second reference
/// and a read of a subobject (spec/ast.md §25.3).
#[test]
fn readers_inherit_the_recorded_rejection() {
    let s = Scratch::new("fact-rejection");
    let src = "enum E { A, B };\n\
               const int &r = (int)(E)5; const int &r2 = r; int y = r2;\n\
               struct S { int a; }; const S &sr = S{(int)(E)5}; int u = sr.a;\n\
               const double &dr = (int)(E)5; double d2 = dr;\n";
    let args = [
        "-fsyntax-only".into(),
        "-std=c++26".into(),
        "-fclang-compat=19".into(),
        "-w".into(),
        s.write("main.cpp", src),
    ];
    let mut o = FrontEndOptions::default();
    o.static_init_facts = true;
    let r = run_front_end("kiln++", &args, o, |fe| {
        ["u", "r2", "y", "d2"].map(|name| {
            let d = fe.ast.decls.ids().find(|&d| ident(fe.ast, d) == name).expect("declared");
            fe.ast.static_init_record(d).expect("recorded");
            fe.ast.var_value_rejected(d)
        })
    })
    .unwrap();
    assert_eq!(r.errors, 0);
    assert_eq!(r.value.expect("parsed"), [1; 4], "rejected for u, r2, y, d2");
}

/// The case reduced from real code: a static data member of a class
/// template, of the template's own type, list-initialized out of line.
#[test]
fn class_template_member_of_own_type() {
    let src = "template <class T> struct Tr { int v; static Tr r; };\n\
               template <class T> Tr<T> Tr<T>::r{1};\n\
               int use() { return Tr<int>::r.v; }\n";
    check(src, &[], &[("r", fact(Constant, Trivial))]);
}

/// libstdc++'s `std::atomic<int>`, `std::once_flag` and `std::mutex` as
/// static data members of a class template: all constant-initialized
/// (their constructors are `constexpr`), none destroyed.
#[test]
fn library_members_of_a_class_template() {
    let src = "#include <atomic>\n#include <mutex>\n\
               template <class T> struct H {\n\
                 static std::atomic<int> a; static std::once_flag o; static std::mutex m; };\n\
               template <class T> std::atomic<int> H<T>::a{0};\n\
               template <class T> std::once_flag H<T>::o;\n\
               template <class T> std::mutex H<T>::m;\n\
               int use() { H<int>::a++; std::call_once(H<int>::o, [] {});\n\
                 H<int>::m.lock(); return 0; }\n";
    check(
        src,
        &[],
        &[
            ("a", fact(Constant, Trivial)),
            ("o", fact(Constant, Trivial)),
            ("m", fact(Constant, Trivial)),
        ],
    );
}

/// A call to a non-`constexpr` function initializes dynamically; a
/// scalar initializer that folds outside a constant context is still
/// initialized statically (early static).
#[test]
fn dynamic_and_early_static() {
    let src = "int f();\nint g;\n\
               int dyn = f();\n\
               long early = (long)&g;\n\
               int ice = __builtin_is_constant_evaluated() ? f() : 2;\n\
               int zero;\n\
               struct S { static const int k = 5; static int n; };\n\
               int S::n = S::k + 1;\n";
    let (_dir, ir) = check(
        src,
        &[],
        &[
            ("dyn", fact(Dynamic, Trivial)),
            ("early", fact(EarlyStatic, Trivial)),
            ("ice", fact(EarlyStatic, Trivial)),
            ("zero", fact(Constant, Trivial)),
            ("n", fact(Constant, Trivial)),
        ],
    );
    assert!(
        ir.contains("@ice = global i32 2") || ir.contains("@ice = dso_local global i32 2"),
        "{ir}"
    );
}

/// A `constexpr` destructor of a constant-initialized variable is a
/// constant destruction; a non-trivial non-`constexpr` one is registered.
#[test]
fn constant_and_registered_destruction() {
    let src = "struct D { ~D(); };\n\
               struct CD { constexpr CD() {} constexpr ~CD() {} int x = 1; };\n\
               D d;\n\
               CD cd;\n\
               constinit CD ci;\n";
    check(
        src,
        &[],
        &[
            ("d", fact(Constant, Registered)),
            ("cd", fact(Constant, DConst)),
            ("ci", fact(Constant, DConst)),
        ],
    );
}

/// A reference bound to a temporary: a constant one is constant and
/// destroys nothing; a dynamic one registers the temporary's destructor
/// when it has one.
#[test]
fn references_bound_to_temporaries() {
    let src = "int f();\nstruct D { ~D(); };\n\
               const int &ri = 3;\n\
               const int &rf = f();\n\
               const D &rd = D();\n\
               int g;\nint &rg = g;\n";
    check(
        src,
        &[],
        &[
            ("ri", fact(Constant, Trivial)),
            ("rf", fact(Dynamic, Trivial)),
            ("rd", fact(Dynamic, Registered)),
            ("rg", fact(Constant, Trivial)),
        ],
    );
}

/// `thread_local` variables and static locals, including a
/// `thread_local` static local.
#[test]
fn thread_local_and_static_locals() {
    let src = "int f();\nstruct D { ~D(); };\n\
               thread_local int tl = f();\n\
               thread_local int tc = 2;\n\
               thread_local D td;\n\
               int h() { static int s = f(); static int c = 3; static D sd;\n\
                 static thread_local int stl = f(); return s + c + stl; }\n";
    check(
        src,
        &[],
        &[
            ("tl", fact(Dynamic, Trivial)),
            ("tc", fact(Constant, Trivial)),
            ("td", fact(Constant, Registered)),
            ("s", fact(Dynamic, Trivial)),
            ("c", fact(Constant, Trivial)),
            ("sd", fact(Constant, Registered)),
            ("stl", fact(Dynamic, Trivial)),
        ],
    );
}

/// Inline variables and variable template specializations.
#[test]
fn inline_and_variable_templates() {
    let src = "int f();\n\
               inline int iv = 7;\n\
               inline int ivd = f();\n\
               template <class T> T vt = T(f());\n\
               template <class T> constexpr T vc = T(4);\n\
               int use() { return iv + ivd + vt<int> + vc<int>; }\n";
    check(
        src,
        &[],
        &[
            ("iv", fact(Constant, Trivial)),
            ("ivd", fact(Dynamic, Trivial)),
            ("vt", fact(Dynamic, Trivial)),
            ("vc", fact(Constant, Trivial)),
        ],
    );
}

/// A variable that a default member initializer names through another
/// initializer has the fact of its start where the object file starts it
/// (WP-5852); from clang 22 one in a discarded statement is only declared:
/// the object has none, and the fact is that of a variable without a start.
#[test]
fn started_by_a_nested_default_initializer() {
    let src = "int f();\n\
               template <int> int nsdmi = f();\n\
               template <int> int arg = f();\n\
               template <int> int discarded = f();\n\
               template <class T> struct G { int g = nsdmi<sizeof(T)>; };\n\
               template <class T> int gd(T, int = arg<sizeof(T)>) { return 0; }\n\
               template <class T> int d(T, int = discarded<sizeof(T)>) { return 0; }\n\
               struct S { G<int> a{}; int b = gd(1); };\n\
               struct D { int a = [] { if constexpr (false) { d(1); } return 0; }(); };\n";
    for (compat, starts) in [("-fclang-compat=22", false), ("-fclang-compat=19", true)] {
        let (_dir, got) = facts(src, &[compat]);
        assert_eq!(got.get("nsdmi"), Some(&fact(Dynamic, Trivial)), "{compat}: {got:?}");
        assert_eq!(got.get("arg"), Some(&fact(Dynamic, Trivial)), "{compat}: {got:?}");
        let init = if starts { Dynamic } else { Constant };
        assert_eq!(got.get("discarded"), Some(&fact(init, Trivial)), "{compat}: {got:?}");
        let (_dir, ir) = same_ir(src, &[compat]);
        let globals: Vec<&str> = ["5nsdmi", "3arg", "9discarded"]
            .into_iter()
            .filter(|n| ir.contains(&format!("@_Z{n}ILi4EE = ")))
            .collect();
        let want: &[&str] =
            if starts { &["5nsdmi", "3arg", "9discarded"] } else { &["5nsdmi", "3arg"] };
        assert_eq!(globals, want, "{compat}");
    }
}

/// An evaluation that hits a budget gives no verdict: not evaluated, and
/// why; code generation then decides on its own.
#[test]
fn failed_evaluation_is_not_evaluated() {
    let not_evaluated = |why| StaticInitFact {
        init: NotEvaluated(why),
        late: false,
        plain: UNSAID,
        destruction: None,
    };
    let deep = "constexpr int g(int n) { return n ? g(n - 1) : 0; }\n\
                int deep = g(100000);\n";
    check(deep, &[], &[("deep", not_evaluated(NotEvaluatedWhy::DepthLimit))]);
    let steps = "constexpr int loop(int n) { int s = 0; for (int i = 0; i < n; ++i) s += i; return s; }\n\
                 int steps = loop(1000000);\n";
    check(
        steps,
        &["-fconstexpr-steps=1000"],
        &[("steps", not_evaluated(NotEvaluatedWhy::StepLimit))],
    );
}

/// An initializer with errors is not evaluated.
#[test]
fn initializer_with_errors() {
    let (_dir, got) = facts("int bad = undeclared_name;\nint ok = 1;\n", &[]);
    assert!(matches!(got.get("bad").map(|f| f.init), None | Some(NotEvaluated(_))), "{got:?}");
    assert_eq!(got.get("ok"), Some(&fact(Constant, Trivial)));
}

/// Off (the default), nothing is recorded and the dump has no fact; on,
/// the dump shows it.
#[test]
fn off_records_nothing_and_dump_shows_on() {
    let src = "int f();\nint dyn = f();\n";
    let s = Scratch::new("off");
    let main = s.write("main.cpp", src);
    let r = run_front_end(
        "kiln++",
        &["-fsyntax-only".to_owned(), main.clone()],
        FrontEndOptions::default(),
        |fe| {
            assert!(!fe.ast.static_init_facts);
            fe.ast.decls.ids().all(|d| fe.ast.static_init_fact(d).is_none())
        },
    )
    .unwrap();
    assert_eq!(r.value, Some(true));
    let dump = |on: bool| {
        let mut c = Command::new(kiln());
        c.args(["-std=c++26", "-fsyntax-only", "-fdump-ast"]);
        if on {
            c.arg("-fkiln-static-init-facts");
        }
        let o = c.arg(&main).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    };
    assert!(!dump(false).contains("static-init="));
    let on = dump(true);
    assert!(
        on.lines().any(|l| l.contains("VarDecl dyn 'int'")
            && l.ends_with("static-init=dynamic static-destroy=trivial static-plain=other")),
        "{on}"
    );
}

/// WP-3698: an `ext_vector_type` bool splat (`BooleanToSignedIntegral`)
/// in static-storage initializers: dynamic for a non-constant `bool`,
/// constant for `true`/`false` (both `-fkiln-static-init-facts` and IR),
/// plus full-width all-ones for `unsigned __int128` and wide `_BitInt(256)`.
#[test]
fn ext_vector_bool_splat() {
    let src = "typedef int V4 __attribute__((ext_vector_type(4)));\n\
               typedef unsigned char V4uc __attribute__((ext_vector_type(4)));\n\
               bool bb;\n\
               V4 dyn_v = (V4)bb;\n\
               V4 st_t = (V4)true;\n\
               V4 st_f = (V4)false;\n\
               constexpr V4uc ct_uc = (V4uc)true;\n\
               const void *keep[] = {&dyn_v, &st_t, &st_f, &ct_uc};\n";
    check(
        src,
        &[],
        &[
            ("dyn_v", fact(Dynamic, Trivial)),
            ("st_t", fact(Constant, Trivial)),
            ("st_f", fact(Constant, Trivial)),
            ("ct_uc", fact(Constant, Trivial)),
        ],
    );
    // Unsigned 128-bit and wide `_BitInt(256)` lanes: `true` splats to
    // all-ones (matching run-time `sext i1`).
    let wide = "typedef unsigned __int128 V2u128 __attribute__((ext_vector_type(2)));\n\
                typedef _BitInt(256) V2bi __attribute__((ext_vector_type(2)));\n\
                typedef unsigned _BitInt(256) V2bu __attribute__((ext_vector_type(2)));\n\
                constexpr V2u128 cu128t = (V2u128)true, cu128f = (V2u128)false;\n\
                static_assert(cu128t[0] == ~((unsigned __int128)0) && cu128f[1] == 0);\n\
                constexpr V2bi cbit = (V2bi)true, cbif = (V2bi)false;\n\
                static_assert(cbit[0] == -1 && cbit[1] == -1 && cbif[0] == 0);\n\
                constexpr V2bu cbut = (V2bu)true, cbuf = (V2bu)false;\n\
                static_assert(cbut[0] == ~((unsigned _BitInt(256))0) && cbuf[1] == 0);\n";
    let (_dir, got) = facts(wide, &["--target=x86_64-unknown-linux-gnu"]);
    assert_eq!(got.get("cu128t"), Some(&fact(Constant, Trivial)));
    assert_eq!(got.get("cbit"), Some(&fact(Constant, Trivial)));
    assert_eq!(got.get("cbut"), Some(&fact(Constant, Trivial)));
}

/// The elements of a GNU flexible array member are judged with the object:
/// g++ starts the same variables. clang compiles only those whose elements
/// fold, and calls no such structure constant-initialized; `required` it
/// rejects, g++ gives 30. `late` is 1 in kiln and 2 in g++ (WP-5804).
#[test]
fn flexible_array_member_elements() {
    let src = "constexpr int f();\n\
               int g();\n\
               extern const int k;\n\
               struct F { int n; int a[]; };\n\
               F constants = {1, {1, 2}};\n\
               F folded = {1, {1.0 / 0.0 > 0, 2}};\n\
               F object_folded = {1.0 / 0.0 > 0, {1, 2}};\n\
               F call = {1, {g(), 2}};\n\
               F object_call = {g(), {1, 2}};\n\
               F undefined = {1, {f(), 2}};\n\
               F object_undefined = {f(), {1, 2}};\n\
               F constant_undefined = {1, {k, 2}};\n\
               static F internal = {1, {f(), 2}};\n\
               F late = {1, {__builtin_constant_p(f()) ? 1 : 2, 2}};\n\
               extern const int k = 7;\n\
               constexpr int f() { return __builtin_is_constant_evaluated() ? 30 : 55; }\n\
               constexpr F required = {1, {f(), 2}};\n\
               union U { char c[]; int a[]; };\n\
               U whole = {.a = {1, 2}};\n\
               U whole_folded = {.a = {1.0 / 0.0 > 0, 2}};\n\
               U whole_call = {.a = {g(), 2}};\n\
               int use() { return internal.n + *required.a; }\n";
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let (_dir, ir) = check(
            src,
            &[level],
            &[
                ("constants", fact(EarlyStatic, Trivial)),
                ("required", fact(Constant, Trivial)),
                ("whole", fact(Constant, Trivial)),
                ("whole_folded", fact(EarlyStatic, Trivial)),
                ("whole_call", fact(Dynamic, Trivial)),
                ("folded", fact(EarlyStatic, Trivial)),
                ("object_folded", fact(EarlyStatic, Trivial)),
                ("call", fact(Dynamic, Trivial)),
                ("object_call", fact(Dynamic, Trivial)),
                ("undefined", fact(Dynamic, Trivial)),
                ("object_undefined", fact(Dynamic, Trivial)),
                ("constant_undefined", fact(Dynamic, Trivial)),
                ("internal", fact(Dynamic, Trivial)),
                ("late", fact(EarlyStatic, Trivial)),
            ],
        );
        assert_eq!(ir.matches("define internal void @__cxx_global_var_init").count(), 7, "{ir}");
        assert!(
            ir.lines().any(|l| l.starts_with("@_ZL8required = ") && l.contains("[i32 30, i32 2]"))
        );
        assert!(
            ir.contains("global { i32, [2 x i32] } { i32 1, [2 x i32] [i32 1, i32 2] }"),
            "{ir}"
        );
        assert!(ir.lines().any(|l| l.starts_with("@folded = ") && l.contains("[i32 1, i32 2]")));
    }
}

/// An importer decides an inline variable of a module that clang folds but
/// does not call constant as the module did, from the module's declaration
/// image and from its text.
#[test]
fn imported_variables() {
    let s = Scratch::new("facts_import");
    let interface = s.write(
        "M.cppm",
        "export module M;\n\
         constexpr int ice() { return __builtin_is_constant_evaluated() ? 100 : 0; }\n\
         struct L { double v; int n; constexpr L(double x) : v(x), n(ice() + 1) {} };\n\
         constexpr int a[2] = {3, 4};\n\
         constexpr const int &at(double x) { return a[x / 0.0 > 0]; }\n\
         export inline L object(1.0 / 0.0);\n\
         export inline L constant(1.0);\n\
         export inline double scalar = 1.0 / 0.0 > 0 ? ice() + 1 : 0;\n\
         export inline const int integer = (1.0 / 0.0 > 0) + ice();\n\
         export inline const int &element = at(1);\n",
    );
    let pcm = s.path("M.pcm");
    let import = format!("-fmodule-file=M={pcm}");
    for image in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let mut c = Command::new(kiln());
        c.args(["-std=c++26", "-w", image, "-x", "c++-module", "--precompile"]);
        let o = c.arg(&interface).arg("-o").arg(&pcm).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        check(
            "import M;\nint main() { return object.n + constant.n + scalar + integer + element; }\n",
            &[image, &import],
            &[
                ("object", fact(EarlyStatic, Trivial)),
                ("constant", fact(Constant, Trivial)),
                ("scalar", fact(EarlyStatic, Trivial)),
                ("integer", fact(EarlyStatic, Trivial)),
                ("element", fact(EarlyStatic, Trivial)),
            ],
        );
    }
}

/// WP-5674: a static data member template used before its definition,
/// which has no initializer: the constructor call sema makes at the end
/// of the unit is recorded. It was missing, and the fact was `Constant`.
#[test]
fn variable_template_defined_after_its_use() {
    let src = "struct C { int id; C(); };\n\
               struct D { int id; D(); ~D(); };\n\
               struct Z { int id; ~Z(); };\n\
               struct K { int id = 6; constexpr K() {} };\n\
               struct M { template <class T> static T ctor; template <class T> static T both;\n\
                 template <class T> static T dtor; template <class T> static const T constant;\n\
                 template <class T> static T zero; template <class T> static T bound[]; };\n\
               int use() { return M::ctor<C>.id + M::both<D>.id + M::dtor<Z>.id + M::constant<K>.id\n\
                 + M::zero<int> + M::bound<C>[1].id; }\n\
               template <class T> T M::ctor;\n\
               template <class T> T M::both;\n\
               template <class T> T M::dtor;\n\
               template <class T> const T M::constant;\n\
               template <class T> T M::zero;\n\
               template <class T> T M::bound[2];\n";
    check(
        src,
        &["--target=x86_64-unknown-linux-gnu"],
        &[
            ("ctor", fact(Dynamic, Trivial)),
            ("both", fact(Dynamic, Registered)),
            ("dtor", fact(Constant, Registered)),
            ("constant", fact(Constant, Trivial)),
            ("zero", fact(Constant, Trivial)),
            ("bound", fact(Dynamic, Trivial)),
        ],
    );
}

/// WP-5674: a variable specialization named in a template without depending
/// on the template's parameters starts when the template is instantiated,
/// never without that: the 14 forms by 3 kinds of variable of
/// `tests/conformance/temp.inst/Inputs/var-template-start-forms.h`, with the
/// templates in the unit itself, a precompiled header, a replayed module and
/// a declaration image, and the instantiations in the unit. Checked for each
/// start call in the IR, and for the facts.
#[test]
fn variable_template_starts() {
    let inputs =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance/temp.inst/Inputs");
    let input = |name: &str| std::fs::read_to_string(inputs.join(name)).unwrap();
    let (forms, uses) = (input("var-template-start-forms.h"), input("var-template-start-check.h"));
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for target in ["--target=x86_64-unknown-linux-gnu", "--target=aarch64-unknown-linux-gnu"] {
            let s = Scratch::new("starts");
            let run = |args: &[&str]| {
                let mut c = Command::new(kiln());
                c.args(["-std=c++20", "-w", "-v", level, target]).args(args);
                let o = c.output().unwrap();
                let err = String::from_utf8_lossy(&o.stderr).into_owned();
                assert!(o.status.success(), "{args:?}: {err}");
                err
            };
            let on = "-fkiln-static-init-facts";
            let image = "-fkiln-bmi-image";
            let header = s.write("forms.h", &forms);
            let interface = format!("export module forms;\n#define EXPORT export\n{forms}");
            let interface = s.write("forms.cppm", &interface);
            let (pch, pcm, ipcm) = (s.path("f.pch"), s.path("m.pcm"), s.path("i.pcm"));
            run(&[on, "-x", "c++-header", &header, "-o", &pch]);
            run(&["--precompile", &interface, "-o", &pcm]);
            run(&[image, "--precompile", &interface, "-o", &ipcm]);
            let text = s.write("text.cpp", &format!("{forms}{uses}"));
            let restored = s.write("restored.cpp", &uses);
            let import = s.write("import.cpp", &format!("import forms;\n{uses}"));
            let (module, from_image) =
                (format!("-fmodule-file=forms={pcm}"), format!("-fmodule-file=forms={ipcm}"));
            for (route, args, main, note) in [
                ("text", &[][..], &text, ""),
                ("pch", &["-include-pch", pch.as_str()][..], &restored, "snapshot matches"),
                ("module", &[module.as_str()][..], &import, ""),
                (
                    "image",
                    &[image, from_image.as_str()][..],
                    &import,
                    "imported 'forms' from its declaration image",
                ),
            ] {
                let ir = |facts: &[&str]| {
                    let out = s.path("out.ll");
                    let err =
                        run(&[args, facts, &["-S", "-emit-llvm", main.as_str(), "-o", &out]]
                            .concat());
                    assert!(err.contains(note), "{route}: {err}");
                    std::fs::read_to_string(out).unwrap()
                };
                let with = ir(&[on]);
                assert_eq!(with, ir(&[]), "{route} {level} {target}");
                let mut starts: Vec<(u32, u32)> = with
                    .lines()
                    .filter(|l| l.contains(" call ") && l.contains("5startii("))
                    .map(|l| {
                        let args = l.rsplit_once('(').unwrap().1;
                        let args = args.split_once(')').unwrap().0;
                        let n: Vec<u32> = args
                            .split(", ")
                            .map(|a| a.rsplit_once(' ').unwrap().1.parse().unwrap())
                            .collect();
                        (n[0], n[1])
                    })
                    .collect();
                starts.sort_unstable();
                let want: Vec<_> = (0..3).flat_map(|k| (21..=34).map(move |f| (k, f))).collect();
                assert_eq!(starts, want, "{route} {level} {target}");
                // The entry takes no precompiled header; the IR above is
                // made from its facts.
                if route == "pch" {
                    continue;
                }
                let mut cl: Vec<String> =
                    ["-fsyntax-only", "-std=c++20", "-w", level, target].map(str::to_owned).into();
                cl.extend(args.iter().map(|&a| a.to_owned()));
                cl.push(main.clone());
                let mut o = FrontEndOptions::default();
                o.static_init_facts = true;
                let r = run_front_end("kiln++", &cl, o, |fe| {
                    let mut n: BTreeMap<(String, bool), u32> = BTreeMap::new();
                    for d in fe.ast.decls.ids() {
                        let name = ident(fe.ast, d);
                        if !matches!(name, "m" | "v") {
                            continue;
                        }
                        if let Some(f) = fe.ast.static_init_fact(d) {
                            let f = StaticInitFact { plain: UNSAID, ..f };
                            let started = f == fact(Dynamic, Trivial);
                            assert!(started || f == fact(Constant, Trivial), "{name}: {f:?}");
                            *n.entry((name.to_owned(), started)).or_default() += 1;
                        }
                    }
                    n
                });
                // Of the 14 that start, `X`'s member has a fact on both of
                // its declarations, `I`'s on one. Of the others only the
                // variable template has one, that of a specialization that
                // is named and not defined.
                let want = [("m", true, 14 * 3), ("v", false, 14), ("v", true, 14)]
                    .map(|(name, started, n)| ((name.to_owned(), started), n));
                assert_eq!(r.unwrap().value.unwrap(), want.into(), "{route} {level} {target}");
            }
        }
    }
}
