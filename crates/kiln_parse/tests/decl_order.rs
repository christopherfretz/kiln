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
    let sm = SourceManager::new();
    let main = sm.add_virtual(name, src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { decl_extents: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, main, &engine, target, &opts, ConstexprLimits::default());
    (engine.error_count() == 0).then(|| check(&tu, &sm))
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
