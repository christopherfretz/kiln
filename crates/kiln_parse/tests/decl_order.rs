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

/// Verifies `DeclOrder::locus_order` structural laws (`[basic.scope.pdecl]`)
/// over every pair in `ds`:
/// antisymmetry, `Some(Equal) <=> a == b`, and Tier (i) consistency.
fn assert_locus_order_laws(order: &kiln_ast::decl_order::DeclOrder<'_>, ds: &[DeclId]) {
    use std::cmp::Ordering;
    for &a in ds {
        assert_eq!(order.locus_order(a, a), Some(Ordering::Equal), "reflexive {a:?}");
        for &b in ds {
            let ab = order.locus_order(a, b);
            let ba = order.locus_order(b, a);
            assert_eq!(ab, ba.map(Ordering::reverse), "antisymmetry ({a:?}, {b:?})");
            assert_eq!(ab == Some(Ordering::Equal), a == b, "Some(Equal) <=> a == b");
            if order.contains(a) && order.contains(b) {
                assert_eq!(ab, Some(a.cmp(&b)), "Tier (i) ({a:?}, {b:?})");
            }
        }
    }
}

/// Parses a multi-file TU (such as `mac.h` + `use.h`) with `decl_extents` on.
fn with_tu_files<R>(
    tag: &str,
    files: &[(&str, &str)],
    main_name: &str,
    check: impl FnOnce(&ParsedTu, &SourceManager, &dyn Fn(DeclKind, &str) -> DeclId) -> R,
) -> R {
    use std::sync::atomic::{AtomicU64, Ordering as AtomOrd};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, AtomOrd::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("kiln_decl_order_{tag}_{}_{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    for &(name, body) in files {
        std::fs::write(dir.join(name), body).expect("write file");
    }
    let sm = SourceManager::new();
    let main_path = dir.join(main_name);
    let main_src = std::fs::read_to_string(&main_path).expect("read main");
    let main = sm.add_virtual(&main_path.display().to_string(), main_src).expect("loc");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx20, decl_extents: true, ..ParseOptions::default() };
    let mut ppo = kiln_pp::PpOptions::new(opts.std);
    ppo.parser_pragmas = true;
    let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &interner, ppo);
    let mut fs = kiln_pp::RealFs::new();
    let dirs =
        vec![kiln_pp::SearchDirSpec::new(dir.display().to_string(), kiln_pp::DirGroup::Quoted)];
    let list = kiln_pp::SearchList::build(&dirs, true, &mut fs);
    pp.set_include_resolver(Box::new(kiln_pp::HeaderSearch::new(fs, list)));
    pp.enter_main_file(main);
    let target = Target::for_arch(Arch::X86_64);
    let (tu, _) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        target,
        &opts,
        ConstexprLimits::default(),
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(engine.error_count(), 0, "multi-file TU `{tag}` had errors");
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
    check(&tu, &sm, &find)
}

/// WP-4760 (`[basic.scope.pdecl]` for `locus_order` and declaration loci;
/// `[class.mem.general]`, `[dcl.enum]`, `[temp.pre]` for exempt regions;
/// spec/ast.md §19): collapsed class body, collapsed multi-file enum-base
/// (`mac.h` + `use.h`), and collapsed trailing requires-clause in one macro
/// expansion — `contains` is false for every decl inside the exempt region and
/// `locus_order` never answers a false order.
#[test]
fn wp4760_collapsed_class_enum_base_and_requires_clause() {
    use std::cmp::Ordering;

    // 1. WP-4756 class-body repro.
    let class_repro = "\
namespace legacy::detail {}
#define M(decl) \\
  namespace legacy::detail::inner { decl } \\
  struct C { void run() { using namespace legacy::detail; } };
M(int f();)
";
    with_tu_names("wp4760_class.cpp", class_repro, |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let order = tu.ast.decl_order(sm);
        let f = find(DeclKind::Function, "f");
        let c = find(DeclKind::CXXRecord, "C");
        let run = find(DeclKind::CXXMethod, "run");
        let udir = of_kind(tu, DeclKind::UsingDirective)[0];
        assert!(order.contains(f) && order.contains(c));
        assert!(!order.contains(run) && !order.contains(udir));
        assert_eq!(order.locus_order(f, c), Some(Ordering::Less));
        assert_eq!(order.locus_order(udir, c), None);
        assert_eq!(order.locus_order(udir, f), None);
        assert_eq!(order.locus_order(udir, run), None);
        assert_locus_order_laws(&order, &[f, c, run, udir]);
    })
    .expect("class repro compiles");

    // 2. Enum-base repro across `mac.h` and `use.h`.
    let mac_h = "#define M(NAME) namespace legacy::detail { enum NAME : decltype([] { using namespace legacy::detail; return 0; }()) {}; }\n";
    let use_h = "#include \"mac.h\"\nM(E)\n";
    with_tu_files("enum_base", &[("mac.h", mac_h), ("use.h", use_h)], "use.h", |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let order = tu.ast.decl_order(sm);
        let e = find(DeclKind::Enum, "E");
        let udir = of_kind(tu, DeclKind::UsingDirective)[0];
        assert!(udir < e, "enum-base directive gets a lower DeclId than enum E");
        assert!(!order.contains(udir) && order.contains(e));
        assert_eq!(order.locus_order(udir, e), None);
        assert_eq!(order.locus_order(e, udir), None);
        assert_locus_order_laws(&order, &[udir, e]);
    });

    // 3. Trailing requires-clause collapsed in one macro expansion (+ plain Tier (ii)).
    let req_src = "\
namespace N {}
#define M_REQ(FN) template <class T> void FN(T t) requires requires(T u) { u; [] { using namespace N; return 0; }(); } {}
M_REQ(tf_mac)
template <class T> void tf_plain(T tp) requires requires(T up) { up; [] { using namespace N; return 0; }(); } {}
";
    with_tu_names("wp4760_req.cpp", req_src, |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let order = tu.ast.decl_order(sm);
        let tf_mac = find(DeclKind::FunctionTemplate, "tf_mac");
        let u = find(DeclKind::ParmVar, "u");
        let tf_plain = find(DeclKind::FunctionTemplate, "tf_plain");
        let up = find(DeclKind::ParmVar, "up");
        let udirs = of_kind(tu, DeclKind::UsingDirective);
        assert_eq!(udirs.len(), 2);
        let (udir_mac, udir_plain) = (udirs[0], udirs[1]);
        assert!(udir_mac < tf_mac && u < tf_mac);
        assert!(!order.contains(u) && !order.contains(udir_mac) && order.contains(tf_mac));
        assert_eq!(order.locus_order(udir_mac, tf_mac), None);
        assert_eq!(order.locus_order(u, tf_mac), None);
        // Plain-source requires-clause: Tier (ii) proves true order `udir_plain > tf_plain`.
        assert!(!order.contains(up) && !order.contains(udir_plain) && order.contains(tf_plain));
        assert_eq!(order.locus_order(udir_plain, tf_plain), Some(Ordering::Greater));
        assert_eq!(order.locus_order(tf_plain, udir_plain), Some(Ordering::Less));
        assert_locus_order_laws(&order, &[tf_mac, u, udir_mac, tf_plain, up, udir_plain]);
    })
    .expect("requires-clause repro compiles");
}

/// WP-4760 (`[basic.scope.pdecl]` for `locus_order` and declaration loci;
/// `[class.mem.general]` and `[dcl.enum]` for exempt regions; spec/ast.md §19):
/// nested class in one macro expansion (plus nested-macro and token-pasted
/// expansions) and macro-closed class.
#[test]
fn wp4760_nested_pasted_and_macro_closed_classes() {
    use std::cmp::Ordering;

    // 4. Nested class in one expansion, nested macro expansion, and token-pasted macro.
    let nested_src = "\
namespace X {}
#define ONE_EXP struct Outer { struct Inner { void m() { using namespace X; } int field; }; };
ONE_EXP
#define INNER_M void m2() { using namespace X; } int f2;
#define WRAP_M(B) struct Outer2 { struct Inner2 { B }; };
WRAP_M(INNER_M)
#define PASTE_E(A, B) enum A##B : decltype([] { using namespace X; return 0; }()) {};
PASTE_E(Tag, Enum)
#define PASTE_C(A, B) struct A##B { void pm() { using namespace X; } int px; };
PASTE_C(Tag, Class)
";
    with_tu_names("wp4760_nested.cpp", nested_src, |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let order = tu.ast.decl_order(sm);
        let outer = find(DeclKind::CXXRecord, "Outer");
        let inner = find(DeclKind::CXXRecord, "Inner");
        let field = find(DeclKind::Field, "field");
        let outer2 = find(DeclKind::CXXRecord, "Outer2");
        let inner2 = find(DeclKind::CXXRecord, "Inner2");
        let tag_enum = find(DeclKind::Enum, "TagEnum");
        let tag_class = find(DeclKind::CXXRecord, "TagClass");
        let udirs = of_kind(tu, DeclKind::UsingDirective);
        assert_eq!(udirs.len(), 4);
        for d in [outer, outer2, tag_enum, tag_class] {
            assert!(order.contains(d), "{d:?} is ordered");
        }
        for d in [inner, field, inner2, udirs[0], udirs[1], udirs[2], udirs[3]] {
            assert!(!order.contains(d), "{d:?} must be exempt");
        }
        // Within each macro expansion, locus_order returns None (never a false order).
        assert_eq!(order.locus_order(udirs[0], field), None);
        assert_eq!(order.locus_order(udirs[0], inner), None);
        assert_eq!(order.locus_order(udirs[1], inner2), None);
        assert_eq!(order.locus_order(udirs[2], tag_enum), None);
        assert_eq!(order.locus_order(udirs[3], tag_class), None);
        // Across separate macro invocations, Tier (ii) proves strict order.
        assert_eq!(order.locus_order(udirs[0], outer2), Some(Ordering::Less));
        assert_eq!(order.locus_order(udirs[2], outer), Some(Ordering::Greater));
        assert_locus_order_laws(
            &order,
            &[outer, inner, field, outer2, inner2, tag_enum, tag_class, udirs[0], udirs[2]],
        );
    })
    .expect("nested/pasted repro compiles");

    // 5. Macro-closed class: `struct S` opened in file, closed inside `CLOSE(f)`.
    let closed_src = "\
namespace X {}
#define CLOSE(N) void m() { using namespace X; } }; int N(); }
namespace N { struct S { CLOSE(f)
";
    with_tu_names("wp4760_closed.cpp", closed_src, |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let order = tu.ast.decl_order(sm);
        let ns_n = find(DeclKind::Namespace, "N");
        let s = find(DeclKind::CXXRecord, "S");
        let m = find(DeclKind::CXXMethod, "m");
        let f = find(DeclKind::Function, "f");
        let udir = of_kind(tu, DeclKind::UsingDirective)[0];
        assert!(order.contains(ns_n) && order.contains(s) && order.contains(f));
        assert!(!order.contains(m) && !order.contains(udir));
        assert_eq!(order.locus_order(s, f), Some(Ordering::Less));
        assert_eq!(order.locus_order(s, udir), Some(Ordering::Less));
        assert_eq!(order.locus_order(udir, s), Some(Ordering::Greater));
        assert_eq!(order.locus_order(udir, f), None);
        assert_eq!(order.locus_order(udir, m), None);
        assert_locus_order_laws(&order, &[ns_n, s, m, f, udir]);
    })
    .expect("macro-closed class compiles");
}

/// WP-4760 (`[basic.scope.pdecl]` for `locus_order` and declaration loci;
/// `[class.mem.general]` for class-body exempt regions; spec/ast.md §19):
/// default-arg lambda (`Some(Less)` for `(directive, f)`, both plain and macro)
/// and plain inline member directive vs earlier/later namespace-scope functions
/// (Tier (ii)).
#[test]
fn wp4760_default_arg_lambda_and_tier2_plain_member() {
    use std::cmp::Ordering;

    // 6. Default-arg lambda: both plain and macro certify `udir < f`.
    let default_arg_src = "\
namespace N {}
int f_plain(int x = [] { using namespace N; return 0; }());
#define DEF_F(NAME) int NAME(int y = [] { using namespace N; return 0; }());
DEF_F(f_macro)
";
    with_tu_names("wp4760_defarg.cpp", default_arg_src, |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let order = tu.ast.decl_order(sm);
        let f_plain = find(DeclKind::Function, "f_plain");
        let f_macro = find(DeclKind::Function, "f_macro");
        let udirs = of_kind(tu, DeclKind::UsingDirective);
        assert_eq!(udirs.len(), 2);
        let (udir_plain, udir_macro) = (udirs[0], udirs[1]);
        assert!(order.contains(udir_plain) && order.contains(f_plain));
        assert!(order.contains(udir_macro) && order.contains(f_macro));
        assert_eq!(order.locus_order(udir_plain, f_plain), Some(Ordering::Less));
        assert_eq!(order.locus_order(f_plain, udir_plain), Some(Ordering::Greater));
        assert_eq!(order.locus_order(udir_macro, f_macro), Some(Ordering::Less));
        assert_eq!(order.locus_order(f_macro, udir_macro), Some(Ordering::Greater));
        assert_locus_order_laws(&order, &[udir_plain, f_plain, udir_macro, f_macro]);
    })
    .expect("default-arg lambda compiles");

    // 7. Plain inline member directive vs earlier/later namespace-scope functions.
    let plain_member_src = "\
namespace X {}
void earlier();
struct S { void m() { using namespace X; } };
void later();
";
    with_tu_names("wp4760_tier2.cpp", plain_member_src, |tu, sm, find| {
        assert_eq!(tu.ast.decl_order_violations(sm), Vec::<String>::new());
        let order = tu.ast.decl_order(sm);
        let earlier = find(DeclKind::Function, "earlier");
        let s = find(DeclKind::CXXRecord, "S");
        let later = find(DeclKind::Function, "later");
        let udir = of_kind(tu, DeclKind::UsingDirective)[0];
        assert!(order.contains(earlier) && order.contains(s) && order.contains(later));
        assert!(!order.contains(udir));
        assert_eq!(order.locus_order(udir, earlier), Some(Ordering::Greater));
        assert_eq!(order.locus_order(earlier, udir), Some(Ordering::Less));
        assert_eq!(order.locus_order(udir, later), Some(Ordering::Less));
        assert_eq!(order.locus_order(later, udir), Some(Ordering::Greater));
        assert_locus_order_laws(&order, &[earlier, s, later, udir]);
    })
    .expect("plain inline member compiles");
}

/// WP-4760 (`[basic.scope.pdecl]` for declaration order and loci;
/// `[class.mem.general]` and `[dcl.enum]` for exempt regions; spec/ast.md §19):
/// a seeded misorder in a collapsed macro region is caught by
/// `DeclOrder::violations()`, and `violations()` uses the exact same membership
/// as `contains()`.
#[test]
fn wp4760_violations_catches_seeded_misorder_in_collapsed_region() {
    let parse_mut = |name: &str, src: &str| {
        let sm = SourceManager::new();
        let main = sm.add_virtual(name, src.to_owned()).expect("loc");
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = ParseOptions { decl_extents: true, ..ParseOptions::default() };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, main, &engine, target, &opts, ConstexprLimits::default());
        assert_eq!(engine.error_count(), 0);
        drop(engine);
        (sm, tu)
    };

    // (a) Collapsed enum-base macro: clearing `order_exempt` on the directive
    // simulates dropping the collapsed region; `violations()` catches `Enum`
    // coming before `UsingDirective`.
    let enum_src = "#define M(NAME) namespace legacy::detail { enum NAME : decltype([] { using namespace legacy::detail; return 0; }()) {}; }\nM(E)\n";
    let (sm, mut tu) = parse_mut("seed_enum.cpp", enum_src);
    assert!(tu.ast.decl_order_violations(&sm).is_empty());
    let udir = of_kind(&tu, DeclKind::UsingDirective)[0];
    tu.ast.decl_extents.get_mut(udir).expect("udir row").order_exempt = false;
    assert!(tu.ast.decl_order(&sm).contains(udir));
    let v = tu.ast.decl_order_violations(&sm);
    assert!(
        v.iter().any(|s| s.contains("Enum") && s.contains("UsingDirective")),
        "expected violations() to catch seeded enum-base misorder, got: {v:?}"
    );

    // (b) Collapsed class-body macro: clearing `order_exempt` on the delayed
    // directive and the later field catches `UsingDirective` coming before `Field`.
    let cls_src =
        "namespace X {}\n#define M struct S { void f() { using namespace X; } int later; };\nM\n";
    let (sm, mut tu) = parse_mut("seed_cls.cpp", cls_src);
    assert!(tu.ast.decl_order_violations(&sm).is_empty());
    let udir = of_kind(&tu, DeclKind::UsingDirective)[0];
    let field = of_kind(&tu, DeclKind::Field)[0];
    tu.ast.decl_extents.get_mut(udir).expect("udir row").order_exempt = false;
    tu.ast.decl_extents.get_mut(field).expect("field row").order_exempt = false;
    let v = tu.ast.decl_order_violations(&sm);
    assert!(
        v.iter().any(|s| s.contains("UsingDirective") && s.contains("Field")),
        "expected violations() to catch seeded class-body misorder, got: {v:?}"
    );
}

fn parse_mut_tu(name: &str, src: &str) -> (SourceManager, Arc<Interner>, ParsedTu) {
    let sm = SourceManager::new();
    let main = sm.add_virtual(name, src.to_owned()).expect("loc");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts =
        ParseOptions { std: kiln_lex::Std::Cxx20, decl_extents: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, main, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "{name} had parse/sema errors");
    drop(engine);
    (sm, interner, tu)
}

fn find_one(tu: &ParsedTu, interner: &Interner, kind: DeclKind, name: &str) -> DeclId {
    let hits: Vec<DeclId> = of_kind(tu, kind)
        .into_iter()
        .filter(|&d| {
            tu.ast.decls.get(d).name().as_ident().is_some_and(|s| interner.as_str(s) == name)
        })
        .collect();
    assert_eq!(hits.len(), 1, "expected one {kind:?} `{name}`, got {hits:?}");
    hits[0]
}

/// WP-3930: same-expansion macro declarations carry exact `DeclExtent::locus`
/// values in expansion order (including reordered macro arguments and
/// parameter default-argument lambdas), and `violations()` catches seeded
/// misorders inside a single macro expansion.
#[test]
fn wp3930_same_expansion_macro_exact_locus_and_seeded_misorder() {
    use std::cmp::Ordering;

    let src = "\
#define PAIR(a, b) int a; int b;
PAIR(x, y)
#define SWAP(a, b) b a
SWAP(int second;, int first;)
#define INIT_MAC(V) int V = [] { int k = 1; return k; }();
INIT_MAC(v_mac)
#define FN_DEFARG(NAME) void NAME(int p = [] { int k2 = 0; return k2; }());
FN_DEFARG(fn_mac)
";
    let (sm, interner, mut tu) = parse_mut_tu("wp3930_macro.cpp", src);
    assert_eq!(tu.ast.decl_order_violations(&sm), Vec::<String>::new());
    let x = find_one(&tu, &interner, DeclKind::Var, "x");
    let y = find_one(&tu, &interner, DeclKind::Var, "y");
    let first = find_one(&tu, &interner, DeclKind::Var, "first");
    let second = find_one(&tu, &interner, DeclKind::Var, "second");
    let v_mac = find_one(&tu, &interner, DeclKind::Var, "v_mac");
    let k = find_one(&tu, &interner, DeclKind::Var, "k");
    let p = find_one(&tu, &interner, DeclKind::ParmVar, "p");
    let k2 = find_one(&tu, &interner, DeclKind::Var, "k2");
    let fn_mac = find_one(&tu, &interner, DeclKind::Function, "fn_mac");
    for d in [x, y, first, second, v_mac, k, p, k2, fn_mac] {
        assert!(tu.ast.decl_extent(d).expect("row").locus.is_valid(), "{d:?} missing locus");
    }
    let order = tu.ast.decl_order(&sm);
    assert_eq!(order.locus_order(x, y), Some(Ordering::Less));
    assert_eq!(order.locus_order(first, second), Some(Ordering::Less));
    assert_eq!(order.locus_order(v_mac, k), Some(Ordering::Less));
    assert_eq!(order.locus_order(p, k2), Some(Ordering::Less));
    assert_eq!(order.locus_order(k2, fn_mac), Some(Ordering::Less));
    assert_locus_order_laws(&order, &[x, y, first, second, v_mac, k, p, k2, fn_mac]);

    // Seeded misorder 1: swap `x` and `y` loci inside `PAIR(x, y)`.
    let lx = tu.ast.decl_extent(x).unwrap().locus;
    let ly = tu.ast.decl_extent(y).unwrap().locus;
    tu.ast.decl_extents.get_mut(x).unwrap().locus = ly;
    tu.ast.decl_extents.get_mut(y).unwrap().locus = lx;
    let v1 = tu.ast.decl_order_violations(&sm);
    assert!(!v1.is_empty(), "expected violation after swapping same-expansion PAIR loci");
    tu.ast.decl_extents.get_mut(x).unwrap().locus = lx;
    tu.ast.decl_extents.get_mut(y).unwrap().locus = ly;

    // Seeded misorder 2: place `p`'s locus after `k2`'s inside one macro expansion
    // (previously missed because `p`'s heuristic interval overlapped its default arg).
    let lp = tu.ast.decl_extent(p).unwrap().locus;
    let lfn = tu.ast.decl_extent(fn_mac).unwrap().locus;
    tu.ast.decl_extents.get_mut(p).unwrap().locus = lfn;
    let v2 = tu.ast.decl_order_violations(&sm);
    assert!(
        v2.iter().any(|s| s.contains("Var") && s.contains("ParmVar")),
        "expected violation for param locus after default-arg local, got: {v2:?}"
    );
    tu.ast.decl_extents.get_mut(p).unwrap().locus = lp;
    assert!(tu.ast.decl_order_violations(&sm).is_empty());
}

/// WP-3930: range-for declarations (`for (int x : range)` and structured
/// binding `for (auto [a, b] : range)`) and plain structured bindings carry
/// exact `DeclExtent::locus` bounds, enabling exact Tier (ii) `locus_order`
/// and seeded misorder detection in `violations()`.
#[test]
fn wp3930_range_for_and_structured_binding_exact_locus() {
    use std::cmp::Ordering;

    let src = "\
struct Pair { int u; int v; };
void free_fn() {
  int arr[2] = {1, 2};
  for (int x : [&]() -> int (&)[2] { int k = 0; (void)k; return arr; }()) {
    int y = x;
  }
  Pair ps[1] = {{1, 2}};
  for (auto [a, b] : [&]() -> Pair (&)[1] { int ks = 0; (void)ks; return ps; }()) {
    int ys = a + b;
  }
  auto [sa, sb] = [] { int ki = 0; return Pair{ki, 1}; }();
  int after_sb = sa + sb;
}
struct Box {
  void member_fn() {
    int arr[2] = {1, 2};
    for (int mx : [&]() -> int (&)[2] { int mk = 0; (void)mk; return arr; }()) {
      int my = mx;
    }
    Pair ps[1] = {{1, 2}};
    for (auto [ma, mb] : [&]() -> Pair (&)[1] { int mks = 0; (void)mks; return ps; }()) {
      int mys = ma + mb;
    }
  }
};
";
    let (sm, interner, mut tu) = parse_mut_tu("wp3930_range_for.cpp", src);
    assert_eq!(tu.ast.decl_order_violations(&sm), Vec::<String>::new());
    let rk = find_one(&tu, &interner, DeclKind::Var, "k");
    let rx = find_one(&tu, &interner, DeclKind::Var, "x");
    let ry = find_one(&tu, &interner, DeclKind::Var, "y");
    let ks = find_one(&tu, &interner, DeclKind::Var, "ks");
    let ba = find_one(&tu, &interner, DeclKind::Binding, "a");
    let bb = find_one(&tu, &interner, DeclKind::Binding, "b");
    let ys = find_one(&tu, &interner, DeclKind::Var, "ys");
    let sa = find_one(&tu, &interner, DeclKind::Binding, "sa");
    let ki = find_one(&tu, &interner, DeclKind::Var, "ki");
    let after_sb = find_one(&tu, &interner, DeclKind::Var, "after_sb");
    let mk = find_one(&tu, &interner, DeclKind::Var, "mk");
    let mx = find_one(&tu, &interner, DeclKind::Var, "mx");
    let my = find_one(&tu, &interner, DeclKind::Var, "my");
    let mks = find_one(&tu, &interner, DeclKind::Var, "mks");
    let ma = find_one(&tu, &interner, DeclKind::Binding, "ma");
    let mys = find_one(&tu, &interner, DeclKind::Var, "mys");

    let order = tu.ast.decl_order(&sm);
    assert_eq!(order.locus_order(rk, rx), Some(Ordering::Less));
    assert_eq!(order.locus_order(rx, ry), Some(Ordering::Less));
    assert_eq!(order.locus_order(ks, ba), Some(Ordering::Less));
    assert_eq!(order.locus_order(bb, ys), Some(Ordering::Less));
    assert_eq!(order.locus_order(sa, ki), Some(Ordering::Less));
    assert_eq!(order.locus_order(ki, after_sb), Some(Ordering::Less));
    // Tier (ii) inside exempt class body: exact locus proves both sides
    // (previously `None` because range-for vars and bindings had `hi = None`).
    assert!(!order.contains(mx) && !order.contains(ma));
    assert_eq!(order.locus_order(mk, mx), Some(Ordering::Less));
    assert_eq!(order.locus_order(mx, my), Some(Ordering::Less));
    assert_eq!(order.locus_order(mks, ma), Some(Ordering::Less));
    assert_eq!(order.locus_order(ma, mys), Some(Ordering::Less));
    assert_locus_order_laws(
        &order,
        &[rk, rx, ry, ks, ba, bb, ys, sa, ki, after_sb, mk, mx, my, mks, ma, mys],
    );

    // Seeded misorder on range-for var `x` and binding `a` (moving locus to
    // before the range-initializer local): caught by `violations()`.
    let lx = tu.ast.decl_extent(rx).unwrap().locus;
    tu.ast.decl_extents.get_mut(rx).unwrap().locus = tu.ast.decl_extent(rx).unwrap().name.lo;
    assert!(
        !tu.ast.decl_order_violations(&sm).is_empty(),
        "expected range-for var locus before range-init local to violate"
    );
    tu.ast.decl_extents.get_mut(rx).unwrap().locus = lx;

    let la = tu.ast.decl_extent(ba).unwrap().locus;
    tu.ast.decl_extents.get_mut(ba).unwrap().locus = tu.ast.decl_extent(ba).unwrap().name.lo;
    assert!(
        !tu.ast.decl_order_violations(&sm).is_empty(),
        "expected range-for binding locus before range-init local to violate"
    );
    tu.ast.decl_extents.get_mut(ba).unwrap().locus = la;
    assert!(tu.ast.decl_order_violations(&sm).is_empty());
}

/// WP-3930: condition declarations (`if`, `while`, `switch`, `for`) and
/// multi-declarator statements carry exact `DeclExtent::locus` bounds before
/// their initializers, verified by both `violations()` and Tier (ii)
/// `locus_order`.
#[test]
fn wp3930_condition_and_multi_declarator_exact_locus() {
    use std::cmp::Ordering;

    let src = "\
int free_conds() {
  if (int xi = [] { int ki = 1; return ki; }()) { int yi = xi; (void)yi; }
  while (int xw = [] { int kw = 1; return kw; }()) { int yw = xw; (void)yw; break; }
  switch (int xs = [] { int ks = 1; return ks; }()) { default: { int ys = xs; (void)ys; break; } }
  for (int fi = [] { int kfi = 0; return kfi; }(); int fc = [] { int kfc = 1; return kfc; }(); ++fi) {
    int yf = fi + fc; (void)yf; break;
  }
  int ma = [] { int kma = 1; return kma; }(), mb = [] { int kmb = 2; return kmb; }();
  return ma + mb;
}
struct CondBox {
  void m() {
    if (int cxi = [] { int cki = 1; return cki; }()) { int cyi = cxi; (void)cyi; }
    while (int cxw = [] { int ckw = 1; return ckw; }()) { int cyw = cxw; (void)cyw; break; }
    switch (int cxs = [] { int cks = 1; return cks; }()) { default: { int cys = cxs; (void)cys; break; } }
    for (int cfi = 0; int cfc = [] { int ckfc = 1; return ckfc; }(); ++cfi) { int cyf = cfc; (void)cyf; break; }
  }
};
";
    let (sm, interner, mut tu) = parse_mut_tu("wp3930_conds.cpp", src);
    assert_eq!(tu.ast.decl_order_violations(&sm), Vec::<String>::new());

    let f = |n: &str| find_one(&tu, &interner, DeclKind::Var, n);
    let order = tu.ast.decl_order(&sm);
    for (cond, init_local, body_local) in [
        ("xi", "ki", "yi"),
        ("xw", "kw", "yw"),
        ("xs", "ks", "ys"),
        ("fc", "kfc", "yf"),
        ("cxi", "cki", "cyi"),
        ("cxw", "ckw", "cyw"),
        ("cxs", "cks", "cys"),
        ("cfc", "ckfc", "cyf"),
    ] {
        let (c, il, bl) = (f(cond), f(init_local), f(body_local));
        assert_eq!(order.locus_order(c, il), Some(Ordering::Less), "{cond} < {init_local}");
        assert_eq!(order.locus_order(il, bl), Some(Ordering::Less), "{init_local} < {body_local}");
        assert_eq!(order.locus_order(c, bl), Some(Ordering::Less), "{cond} < {body_local}");
    }
    let (ma, kma, mb, kmb) = (f("ma"), f("kma"), f("mb"), f("kmb"));
    assert_eq!(order.locus_order(ma, kma), Some(Ordering::Less));
    assert_eq!(order.locus_order(kma, mb), Some(Ordering::Less));
    assert_eq!(order.locus_order(mb, kmb), Some(Ordering::Less));

    // Seeded misorder on each condition form: placing the condition var's locus
    // after its body local is caught by `violations()` (previously unchecked).
    let seeded: Vec<_> = [("xi", "yi"), ("xw", "yw"), ("xs", "ys"), ("fc", "yf")]
        .into_iter()
        .map(|(cond, body_local)| (cond, f(cond), f(body_local)))
        .collect();
    for (cond, c, bl) in seeded {
        let orig = tu.ast.decl_extent(c).unwrap().locus;
        let bl_loc = tu.ast.decl_extent(bl).unwrap().locus;
        tu.ast.decl_extents.get_mut(c).unwrap().locus = bl_loc;
        assert!(
            !tu.ast.decl_order_violations(&sm).is_empty(),
            "expected seeded misorder on `{cond}` condition var to violate"
        );
        tu.ast.decl_extents.get_mut(c).unwrap().locus = orig;
    }
    assert!(tu.ast.decl_order_violations(&sm).is_empty());
}
