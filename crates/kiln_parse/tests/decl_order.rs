//! The declaration-order contract (spec/ast.md §4.6, WP-3900): outside
//! class bodies, the `DeclId` order of written declarations is the order
//! of their loci in the translation unit. The checker
//! (`Ast::decl_order_violations`) runs here over corpus directories, and
//! the order of a using-directive among the declarations around it is
//! asserted directly.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, ParsedTu, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// Parses `src` with the declaration-extent table on; `None` when the
/// unit has errors. Runs `check` on the result.
fn with_tu<R>(
    name: &str,
    src: &str,
    check: impl FnOnce(&ParsedTu, &SourceManager) -> R,
) -> Option<R> {
    with_tu_names(name, src, |tu, sm, _| check(tu, sm))
}

/// [`with_tu`], with a lookup of the written declarations by name.
fn with_tu_names<R>(
    name: &str,
    src: &str,
    check: impl FnOnce(&ParsedTu, &SourceManager, &dyn Fn(DeclKind, &str) -> DeclId) -> R,
) -> Option<R> {
    let sm = SourceManager::new();
    let main = sm.add_virtual(name, src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { decl_extents: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, main, &engine, target, &opts, ConstexprLimits::default());
    if engine.error_count() != 0 {
        return None;
    }
    // The one written declaration of kind `kind` named `n`.
    let find = |kind: DeclKind, n: &str| {
        let hits: Vec<DeclId> = of_kind(&tu, kind)
            .into_iter()
            .filter(|&d| {
                tu.ast.decls.get(d).name().as_ident().is_some_and(|s| interner.as_str(s) == n)
            })
            .collect();
        assert_eq!(hits.len(), 1, "one {kind:?} {n}");
        hits[0]
    };
    Some(check(&tu, &sm, &find))
}

/// Asserts `ds` is ascending (`DeclId` order).
fn ascending(what: &str, ds: &[DeclId]) {
    assert!(ds.windows(2).all(|w| w[0] < w[1]), "{what}: {ds:?}");
}

/// The written declarations of `tu` of kind `kind`, in `DeclId` order.
fn of_kind(tu: &ParsedTu, kind: DeclKind) -> Vec<DeclId> {
    tu.ast
        .decl_extents
        .iter()
        .map(|(d, _)| d)
        .filter(|&d| tu.ast.decls.get(d).kind() == kind)
        .collect()
}

/// The repro: a namespace alias, then a macro that writes a
/// using-directive and a class. `al` < the directive < `A`.
#[test]
fn using_directive_between_alias_and_class() {
    let src = "namespace legacy {\n\
               namespace inner { struct I {}; }\n\
               namespace al = inner;\n\
               #define M(n) using namespace al; struct n {};\n\
               M(A);\n\
               }\n";
    with_tu("repro.cpp", src, |tu, sm| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let al = of_kind(tu, DeclKind::NamespaceAlias);
        let udir = of_kind(tu, DeclKind::UsingDirective);
        let classes = of_kind(tu, DeclKind::CXXRecord);
        assert_eq!((al.len(), udir.len(), classes.len()), (1, 1, 2));
        // `classes` is `I`, `A`.
        assert!(al[0] < udir[0] && udir[0] < classes[1], "al < using-directive < A");
        assert!(classes[0] < al[0], "I < al");
    })
    .expect("the repro compiles");
}

/// The suspects of WP-3900 outside class bodies keep the order:
/// declarations after a class whose member bodies are parsed late, after
/// uses that declare special members lazily, after instantiations
/// (whose copies of a using-directive have no row), declarations nested
/// in a declarator (a parameter, a class an elaborated-type-specifier
/// in a parameter declares: both precede the function, whose locus is
/// after its declarator), tentatively parsed declarations,
/// using-directives at block scope and in a lambda, and the declarations
/// in a `static_assert` and a consteval block (both made after their
/// condition).
#[test]
fn suspects_keep_the_order() {
    let src = r"
namespace n { int v; }
struct S { void f() { int local; using namespace n; (void)local; } int later; };
int after_s;
struct T { int x; };
void use_t() { T a; T b = a; b = a; }
int after_use;
template <class U> struct Box { U u; void m() { using namespace n; } };
template <class U> void tf(U) { using namespace n; int loc; (void)loc; }
void call() { Box<int> bi; tf(1); bi.m(); }
int after_inst;
void ep(struct Q *q, int (*cb)(struct R *));
int after_ep;
struct W { W(); W(int); };
int tv = 0;
void blk() {
  int a;
  using namespace n;
  W(tv);
  int(x) = 1;
  auto lam = [](int y) { using namespace n; return y; };
  auto [p, q] = [] { struct P { int p, q; }; return P{1, 2}; }();
  (void)a; (void)x; (void)lam; (void)p; (void)q;
}
using namespace n;
namespace al2 = n;
static_assert([] { int w = 1; return w; }() == 1);
consteval { int z = 0; static_assert(true); (void)z; }
int after_blocks;
";
    with_tu("suspects.cpp", src, |tu, sm| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        // Every directive is a written one: the instantiations' copies
        // have no row.
        assert_eq!(of_kind(tu, DeclKind::UsingDirective).len(), 6);
    })
    .expect("the suspects compile");
}

/// Inside a class body the order does not hold, and the checker leaves
/// it out: a member function's body and a default argument are parsed
/// after the class's other members, a default member initializer before
/// the member function bodies written above it (spec/ast.md §4.6).
#[test]
fn class_bodies_are_exempt() {
    let src = r"
namespace n {}
struct S { void f(int = sizeof(struct Q1 *)); void g(struct Q2 *); };
struct S2 {
  void f() { using namespace n; }
  int m = [] { using namespace n; return 0; }();
};
int after;
";
    with_tu("late.cpp", src, |tu, sm| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        // The directive in `f`'s body was declared after the one in the
        // default member initializer written below it.
        let udir = of_kind(tu, DeclKind::UsingDirective);
        let at = |d: DeclId| tu.ast.decls.get(d).loc();
        assert_eq!(udir.len(), 2);
        let line = |d| sm.line_col(at(d)).map(|l| l.line);
        assert_eq!((line(udir[0]), line(udir[1])), (Some(6), Some(5)));
    })
    .expect("the class bodies compile");
}

fn conformance() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance")
}

/// The `tests/conformance` directories checked here, in-process; the
/// whole corpus runs under `KILN_DECL_ORDER_VERIFY=1 cargo xtask test
/// tests/conformance` (spec/ast.md §4.6).
const DIRS: &[&str] = &[
    "basic.scope.block",
    "basic.scope.pdecl",
    "class.local",
    "decl_extents",
    "namespace.alias",
    "namespace.def",
    "namespace.udecl",
    "namespace.udir",
    "temp.expl.spec",
    "temp.explicit",
    "written_refs",
];

/// No unit of the directories above violates the contract.
#[test]
fn corpus_directories_keep_the_order() {
    let worker = std::thread::Builder::new().stack_size(1 << 30).spawn(|| {
        let (mut checked, mut bad) = (0, Vec::new());
        for dir in DIRS {
            let mut files: Vec<_> = std::fs::read_dir(conformance().join(dir))
                .map(|r| r.filter_map(Result::ok).map(|e| e.path()).collect())
                .unwrap_or_default();
            files.retain(|p| p.extension().is_some_and(|x| x == "cpp"));
            files.sort();
            for f in files {
                let Ok(src) = std::fs::read_to_string(&f) else { continue };
                let name =
                    f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let Ok(r) = std::panic::catch_unwind(|| {
                    with_tu(&name, &src, |tu, sm| tu.ast.decl_order_violations(sm))
                }) else {
                    continue;
                };
                if let Some(v) = r {
                    checked += 1;
                    bad.extend(v.into_iter().map(|v| format!("{dir}/{name}: {v}")));
                }
            }
        }
        (checked, bad)
    });
    let (checked, bad) = worker.expect("a thread").join().expect("no panic");
    assert!(checked >= 250, "the directories parse ({checked} files)");
    assert!(bad.is_empty(), "{} violations:\n{}", bad.len(), bad.join("\n"));
}

/// Each declaration nested in another before that one's locus precedes
/// it, and each declaration after a locus follows it (spec/ast.md §4.6
/// "The guarantee").
#[test]
fn nested_loci() {
    let src = r"
void ep(struct Q *q, int (*cb)(struct R *));
void fd(int a = [] { int k1 = 0; return k1; }());
auto ft(int b) -> decltype([] { int k2 = 0; return k2; }()) { return b; }
template <int N = [] { int k3 = 0; return k3; }(), class T = decltype([] { int k4 = 0; return k4; }())>
struct X {};
template <class C1> concept Co = requires(C1 t1) { t1; } && sizeof([] { int k5 = 0; return k5; }()) == 4;
template <class U> using AT = decltype([] { int k6 = 0; return k6; }());
static_assert([] { int k7 = 1; return k7; }() == 1);
consteval { int k8 = 0; (void)k8; }
struct B {};
struct D : decltype([] { int k9 = 0; (void)k9; return B{}; }()) {};
enum G { H = sizeof([] { int k10 = 0; return k10; }()) };
int v = [] { int k11 = 0; return k11; }();
";
    with_tu_names("nested.cpp", src, |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let (rec, var, parm, f) =
            (DeclKind::CXXRecord, DeclKind::Var, DeclKind::ParmVar, DeclKind::Function);
        // A declarator's parameters, and the classes its
        // elaborated-type-specifiers declare, precede it.
        ascending("Q < q < ep", &[find(rec, "Q"), find(parm, "q"), find(f, "ep")]);
        ascending("R < cb < ep", &[find(rec, "R"), find(parm, "cb"), find(f, "ep")]);
        // A parameter precedes its default argument; the function follows
        // its whole declarator (a trailing return type included).
        ascending("a < k1 < fd", &[find(parm, "a"), find(var, "k1"), find(f, "fd")]);
        ascending("b < k2 < ft", &[find(parm, "b"), find(var, "k2"), find(f, "ft")]);
        // A template parameter follows its default ([basic.scope.pdecl]/9).
        let (nttp, ttp) = (DeclKind::NonTypeTemplateParm, DeclKind::TemplateTypeParm);
        ascending(
            "k3 < N < k4 < T < X",
            &[find(var, "k3"), find(nttp, "N"), find(var, "k4"), find(ttp, "T"), find(rec, "X")],
        );
        // A concept is at its name, before its constraint-expression.
        ascending(
            "C1 < Co < t1 < k5",
            &[find(ttp, "C1"), find(DeclKind::Concept, "Co"), find(parm, "t1"), find(var, "k5")],
        );
        // An alias-declaration is after its defining-type-id.
        ascending(
            "U < k6 < AT",
            &[find(ttp, "U"), find(var, "k6"), find(DeclKind::TypeAlias, "AT")],
        );
        // A `static_assert` and a consteval block are after their
        // condition.
        let sa = of_kind(tu, DeclKind::StaticAssert);
        let cb = of_kind(tu, DeclKind::ConstevalBlock);
        assert_eq!((sa.len(), cb.len()), (1, 1));
        ascending(
            "k7 < static_assert < k8 < consteval",
            &[find(var, "k7"), sa[0], find(var, "k8"), cb[0]],
        );
        // A class is at its name, before its base-clause; an enumerator
        // after its enumerator-definition; a variable before its
        // initializer.
        ascending("D < k9", &[find(rec, "D"), find(var, "k9")]);
        ascending(
            "G < k10 < H",
            &[find(DeclKind::Enum, "G"), find(var, "k10"), find(DeclKind::EnumConstant, "H")],
        );
        ascending("v < k11", &[find(var, "v"), find(var, "k11")]);
        // All of them are in the ordered class.
        let order = tu.ast.decl_order(sm);
        for (k, n) in
            [(var, "k3"), (nttp, "N"), (DeclKind::Concept, "Co"), (parm, "t1"), (rec, "D")]
        {
            assert!(order.contains(find(k, n)), "{n} is ordered");
        }
    })
    .expect("the nested declarations compile");
}

/// The exemptions a client detects with `DeclOrder::contains`: the
/// declarations in a trailing requires-clause and in an enum-base
/// precede the function or enumeration whose locus is before them; those
/// in a class body follow members written after them; a label may be
/// declared at a `goto` before it (spec/ast.md §4.6 "Exemptions").
#[test]
fn exemptions_are_detectable() {
    let src = r"
void tf(int);
template <class T> void tf(T t) requires requires(T u) { tf(u); } {}
enum E : decltype([] { int k = 0; return k; }()) { A };
enum E2 : decltype(sizeof(struct EQ *)) { e2 };
struct S { void m() { int in_body = 0; (void)in_body; } };
void lab() { goto done; done:; }
";
    with_tu_names("exempt.cpp", src, |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let order = tu.ast.decl_order(sm);
        let (u, tf) = (find(DeclKind::ParmVar, "u"), find(DeclKind::FunctionTemplate, "tf"));
        assert!(u < tf, "the requires-clause's parameter precedes the function template");
        assert!(
            !order.contains(u)
                && order.contains(tf)
                && order.contains(find(DeclKind::ParmVar, "t"))
        );
        let (k, e) = (find(DeclKind::Var, "k"), find(DeclKind::Enum, "E"));
        assert!(k < e, "the enum-base's declaration precedes the enumeration");
        assert!(!order.contains(k) && order.contains(e));
        let (eq, e2) = (find(DeclKind::CXXRecord, "EQ"), find(DeclKind::Enum, "E2"));
        assert!(eq < e2 && !order.contains(eq) && order.contains(e2));
        assert!(order.contains(find(DeclKind::EnumConstant, "A")));
        assert!(!order.contains(find(DeclKind::Var, "in_body")));
        assert!(order.contains(find(DeclKind::CXXRecord, "S")));
        assert!(!order.contains(find(DeclKind::Label, "done")));
        assert!(tu.ast.in_decl_order(find(DeclKind::Function, "lab"), sm));
    })
    .expect("the exemptions compile");
}

/// WP-4756 (`[basic.scope.pdecl]`, `[class.mem]`): class-body exemption holds
/// even when both braces of a class body come from one macro expansion (or two
/// expansions of separate macros), for nested classes, local classes, lambdas
/// inside class bodies, and elaborated tags / enum-bases / trailing requires
/// spelled by macros, while keeping macro-spelled namespace bodies, free
/// lambdas, and out-of-line member definitions in the ordered class.
#[test]
fn macro_spelled_class_bodies_and_exempt_regions() {
    // 1. Repro (`whole.cpp`): both class braces from one macro expansion.
    let whole = "\
namespace legacy::detail {}
#define M(decl) \\
  namespace legacy::detail::inner { decl } \\
  struct C { void run() { using namespace legacy::detail; } };
M(int f();)
";
    with_tu_names("whole.cpp", whole, |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let order = tu.ast.decl_order(sm);
        assert!(order.contains(find(DeclKind::Function, "f")));
        assert!(order.contains(find(DeclKind::CXXRecord, "C")));
        assert!(!order.contains(find(DeclKind::CXXMethod, "run")));
        let udirs = of_kind(tu, DeclKind::UsingDirective);
        assert_eq!(udirs.len(), 1);
        assert!(!order.contains(udirs[0]));
    })
    .expect("whole.cpp compiles");

    // 2. Control (`real-close.cpp`): closing brace written outside the macro.
    let real_close = "\
namespace legacy::detail {}
#define M(decl) \\
  namespace legacy::detail::inner { decl } \\
  struct C { void run() { using namespace legacy::detail; }
M(int f();)
};
";
    with_tu_names("real-close.cpp", real_close, |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let order = tu.ast.decl_order(sm);
        assert!(order.contains(find(DeclKind::Function, "f")));
        assert!(order.contains(find(DeclKind::CXXRecord, "C")));
        assert!(!order.contains(find(DeclKind::CXXMethod, "run")));
        let udirs = of_kind(tu, DeclKind::UsingDirective);
        assert_eq!(udirs.len(), 1);
        assert!(!order.contains(udirs[0]));
    })
    .expect("real-close.cpp compiles");
}

#[test]
fn macro_spelled_exempt_regions_matrix() {
    // Nested class, class in hand-written namespace, split macro braces,
    // macro namespace body, local class, lambdas, out-of-line member def,
    // and macro-spelled elaborated tags / enum-base / trailing requires.
    let matrix = r"
namespace legacy::detail {}
#define MACRO_CLASS struct HandNsC { void run_ns() { using namespace legacy::detail; } };
namespace hand {
  MACRO_CLASS
}
#define NESTED struct Outer { struct Inner { void m_in() { int loc_in = 0; (void)loc_in; } }; };
NESTED
#define OPEN {
#define CLOSE }
struct SplitBraces OPEN void run_split() { using namespace legacy::detail; } CLOSE;
#define NS_BODY(x) namespace ns_macro { x }
NS_BODY(int ns_a; int ns_b;)
void host_fn() {
  #define LOCAL_C struct Local { void loc_m() { int loc_v = 0; (void)loc_v; } };
  LOCAL_C
  auto free_lam = [] { int k_free = 0; return k_free; };
  (void)free_lam;
}
#define CLAM struct CLam { int x = [] { int k_cls = 0; return k_cls; }(); };
CLAM
struct Out { void out_run(); };
void Out::out_run() { int out_local = 0; (void)out_local; }
#define ELAB struct Elab { void ef(int = sizeof(struct MQ1 *)); void eg(struct MQ2 *); };
ELAB
#define MAC_ENUM enum ME : decltype(sizeof(struct MEQ *)) { me_val };
MAC_ENUM
#define MAC_REQ template <class T> void mtf(T mt) requires requires(T mu) { mtf(mu); } {}
MAC_REQ
";
    with_tu_names("matrix.cpp", matrix, |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let order = tu.ast.decl_order(sm);
        assert!(order.contains(find(DeclKind::Namespace, "hand")));
        assert!(order.contains(find(DeclKind::CXXRecord, "HandNsC")));
        assert!(!order.contains(find(DeclKind::CXXMethod, "run_ns")));

        assert!(order.contains(find(DeclKind::CXXRecord, "Outer")));
        assert!(!order.contains(find(DeclKind::CXXRecord, "Inner")));
        assert!(!order.contains(find(DeclKind::CXXMethod, "m_in")));
        assert!(!order.contains(find(DeclKind::Var, "loc_in")));

        assert!(order.contains(find(DeclKind::CXXRecord, "SplitBraces")));
        assert!(!order.contains(find(DeclKind::CXXMethod, "run_split")));

        assert!(order.contains(find(DeclKind::Namespace, "ns_macro")));
        assert!(order.contains(find(DeclKind::Var, "ns_a")));
        assert!(order.contains(find(DeclKind::Var, "ns_b")));

        assert!(order.contains(find(DeclKind::Function, "host_fn")));
        assert!(order.contains(find(DeclKind::CXXRecord, "Local")));
        assert!(!order.contains(find(DeclKind::CXXMethod, "loc_m")));
        assert!(!order.contains(find(DeclKind::Var, "loc_v")));
        assert!(order.contains(find(DeclKind::Var, "k_free")));

        assert!(order.contains(find(DeclKind::CXXRecord, "CLam")));
        assert!(!order.contains(find(DeclKind::Var, "k_cls")));

        assert!(order.contains(find(DeclKind::CXXRecord, "Out")));
        assert!(order.contains(find(DeclKind::Var, "out_local")));

        assert!(order.contains(find(DeclKind::CXXRecord, "Elab")));
        assert!(!order.contains(find(DeclKind::CXXRecord, "MQ1")));
        assert!(!order.contains(find(DeclKind::CXXRecord, "MQ2")));

        assert!(order.contains(find(DeclKind::Enum, "ME")));
        assert!(order.contains(find(DeclKind::EnumConstant, "me_val")));
        assert!(!order.contains(find(DeclKind::CXXRecord, "MEQ")));

        assert!(order.contains(find(DeclKind::FunctionTemplate, "mtf")));
        assert!(order.contains(find(DeclKind::ParmVar, "mt")));
        assert!(!order.contains(find(DeclKind::ParmVar, "mu")));

        for udir in of_kind(tu, DeclKind::UsingDirective) {
            assert!(!order.contains(udir), "class-body using-directive must be exempt");
        }
    })
    .expect("matrix.cpp compiles");
}

/// WP-4756 (`[basic.scope.pdecl]`): declarations written outside class bodies
/// whose `lexical_ctx` still chains to a class (base-clause lambdas, out-of-line
/// static data member initializer lambdas, out-of-line member declarator
/// parameters, and explicit-instantiation declarator parameters) must remain in
/// the ordered class (`contains == true`), while a class body passed via a macro
/// argument into macro-spelled braces stays exempt.
#[test]
fn out_of_line_and_base_clause_decls_stay_ordered() {
    let src = "\
namespace legacy::detail {}
struct W { static int s; };
int W::s = [] { int k_init = 0; return k_init; }();
struct B0 {};
struct D : decltype([] { int k_base = 0; (void)k_base; return B0{}; }()) {};
template <class T> struct S { void g(T); };
template <class T> void S<T>::g(T) {}
template void S<int>::g(int p_inst);
struct C { static int (*sfp)(int); static int id(int); };
int C::id(int) { return 0; }
int (*C::sfp)(int p_sfp) = &C::id;
#define DEF_BODY(body) struct ArgBody { body };
DEF_BODY(void run_arg() { using namespace legacy::detail; })
";
    with_tu_names("out_of_line_and_base.cpp", src, |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let order = tu.ast.decl_order(sm);
        assert!(order.contains(find(DeclKind::Var, "k_init")));
        assert!(order.contains(find(DeclKind::Var, "k_base")));
        assert!(order.contains(find(DeclKind::ParmVar, "p_inst")));
        assert!(order.contains(find(DeclKind::ParmVar, "p_sfp")));
        assert!(order.contains(find(DeclKind::CXXRecord, "ArgBody")));
        assert!(!order.contains(find(DeclKind::CXXMethod, "run_arg")));
        let udirs = of_kind(tu, DeclKind::UsingDirective);
        assert_eq!(udirs.len(), 1);
        assert!(!order.contains(udirs[0]));
    })
    .expect("out_of_line_and_base.cpp compiles");
}
