//! The declaration-extent table (spec/ast.md §19): off by default, it
//! records nothing and reports no memory; on, every declaration the
//! parser parsed has a row, read through `Ast::decl_extent`.

use std::sync::Arc;

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::decl_extents::DeclEnd;
use kiln_ast::templates::SpecKind;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{SourceManager, Span};

/// Every kind of declaration kiln parses outside a module unit: the
/// declarations of a function body's statements (WP-2630) and
/// elaborated-type-specifiers that declare nothing (WP-2629) last.
const SRC: &str = "\
[[maybe_unused]] static const int a = 1, *b = nullptr;
namespace n::m { int v; }
namespace n { inline namespace i {} namespace {} namespace al = n::m; }
extern \"C\" int c_fn(int);
extern \"C\" { int c_var; }
struct S {
  S() : x(0) {}
  S(const S &) = default;
  virtual ~S();
  virtual void pure() = 0;
  operator int() const;
  S &operator=(const S &) = delete;
  int x, y : 3;
  static int z;
  enum E { e0, e1 = 2 };
  using T = int;
  friend void fr(S);
  friend class Other;
public:
  void late() { int in_body = 1; (void)in_body; }
  static_assert(true);
};
S::~S() {}
int S::z = 0;
template <class T, int N = 1> requires (N > 0) struct Tp { T t; template <class U> void f(U); };
template <class T, int N> requires (N > 0) template <class U> void Tp<T, N>::f(U) {}
template <> struct Tp<char, 1> {};
template <class T> struct Tp<T *, 1> {};
template <class T> concept C = true;
template <class T> using Al = T *;
template <class T> T tv = T();
template <class T> Tp(T) -> Tp<T, 1>;
typedef int Td, *TdP;
using namespace n;
using n::m::v;
enum class Ec : int { r, g };
int operator\"\"_k(unsigned long long);
void fn(int p, int = 2) try { struct Local { int l, k; }; auto [q, r] = Local{}; if (int c = 1) {} } catch (...) {}
namespace qn { struct QS {}; enum QE { qe }; template <class> struct QV {}; }
template <class T> struct QO { struct QI {}; };
struct qn::QS *qp;
enum qn::QE qe2;
struct QO<int>::QI *qi;
struct QF { friend struct qn::QS; friend struct QO<char>::QI; friend struct qn::QV<int>; };
struct Fresh *fresh;
struct Two { int t1, t2; };
void stmts(int (&ra)[2], Two (&rb)[1]) {
  for (int rx : ra) {}
  for (auto [ry, rz] : rb) {}
  try {} catch (int ce) {}
  template for (auto ex : {1, 2}) {}
  { __label__ ll; ll: goto ll; }
  lab: goto lab;
}
template <class T> concept RC = requires (T rt) { rt; };
int post_fn() post (res: res > 0) post (ra [[maybe_unused]] : ra != 1);
";

fn parse(on: bool) -> (SourceManager, kiln_source::FileId, kiln_parse::ParsedTu) {
    parse_src(SRC, on)
}

fn parse_src(src: &str, on: bool) -> (SourceManager, kiln_source::FileId, kiln_parse::ParsedTu) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { decl_extents: on, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source has errors: {:?}", sink.diagnostics());
    drop(engine);
    (sm, file, tu)
}

/// The declarations named `name` of kind `kind` (by `Debug`), in order.
fn find_all(ast: &Ast, name: &str, kind: &str) -> Vec<DeclId> {
    (1..=ast.decls.len() as u32)
        .map(DeclId::new)
        .filter(|&d| {
            let n = ast.decls.get(d);
            format!("{:?}", n.kind()) == kind
                && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .collect()
}

/// The first declaration named `name` of kind `kind`.
fn find(ast: &Ast, name: &str, kind: &str) -> DeclId {
    *find_all(ast, name, kind).first().unwrap_or_else(|| panic!("no {kind} '{name}'"))
}

fn text(sm: &SourceManager, s: Span) -> &str {
    sm.span_text(s).unwrap_or("?")
}

#[test]
fn off_records_nothing() {
    let (sm, file, tu) = parse(false);
    let t = &tu.ast.decl_extents;
    assert!(!t.is_on());
    assert_eq!(t.len(), 0);
    assert!(t.dump(&tu.ast, &sm, Some(file)).is_empty());
    assert!(!tu.ast.memory().rows.iter().any(|r| r.name == "decl_extents"));
}

/// The table holds no spare capacity once the parse ends (spec/ast.md
/// §19.8, WP-2092): what it reserves is what it uses.
#[test]
fn the_parse_trims_the_table() {
    let (_, _, tu) = parse(true);
    let mem = tu.ast.memory();
    let row = mem.rows.iter().find(|r| r.name == "decl_extents").expect("a decl_extents row");
    assert!(row.count > 0);
    assert_eq!(row.reserved_bytes, row.live_bytes);
}

/// An implicit specialization (named or instantiated, never declared)
/// or a member of one: no written declaration, so no row (spec/ast.md
/// §19.1).
fn instantiated(ast: &Ast, d: DeclId) -> bool {
    let implicit =
        |k: SpecKind| matches!(k, SpecKind::Undeclared | SpecKind::ImplicitInstantiation);
    ast.spec_info(d).is_some_and(|(_, i)| implicit(i.kind))
        || ast.member_spec_info(d).is_some_and(|(_, i)| implicit(i.kind))
}

/// Every declaration of the parse that is not implicit has a row, and
/// no instantiation has one (a reference through a specialization's
/// qualifier, `struct QO<int>::QI *`, made one, WP-2629).
#[test]
fn every_written_declaration_has_a_row() {
    let (sm, file, tu) = parse(true);
    let ast = &tu.ast;
    assert!(ast.memory().rows.iter().any(|r| r.name == "decl_extents"));
    let mut missing = Vec::new();
    let mut extra = Vec::new();
    // A copy of a written declaration made by instantiation (a
    // specialization's locals and parameters, an expansion statement's
    // copies of its body, a satisfaction check's requires-expression
    // parameters) has its pattern's kind and location and no row.
    let written: std::collections::HashSet<_> = (1..=ast.decls.len() as u32)
        .map(DeclId::new)
        .filter(|&d| ast.decl_extent(d).is_some())
        .map(|d| (ast.decls.get(d).kind(), ast.decls.get(d).loc()))
        .collect();
    for d in (1..=ast.decls.len() as u32).map(DeclId::new) {
        let n = ast.decls.get(d);
        if n.has(DeclFlags::IMPLICIT)
            || n.has(DeclFlags::INJECTED)
            || d == ast.tu
            || sm.line_col(n.loc()).is_none_or(|lc| lc.file != file)
            // An implicit function's parameters, and a requires-expression's
            // body (the scope of its parameters): declared by nothing
            // written (spec/ast.md §19.1).
            || n.ctx().is_some_and(|c| ast.decls.get(c).has(DeclFlags::IMPLICIT))
            || n.kind() == DeclKind::RequiresExprBody
        {
            continue;
        }
        if instantiated(ast, d) {
            if ast.decl_extent(d).is_some() {
                extra.push(format!("{:?}@{:?}", n.kind(), sm.line_col(n.loc())));
            }
            continue;
        }
        match ast.decl_extent(d) {
            None if written.contains(&(n.kind(), n.loc())) => {}
            None => missing.push(format!("{:?}@{:?}", n.kind(), sm.line_col(n.loc()))),
            Some(e) => {
                assert!(e.full.lo.is_valid() && e.full.hi.is_valid(), "{:?}", n.kind());
                assert!(e.full.lo.to_raw() <= e.own.lo.to_raw(), "{:?}", n.kind());
                assert!(e.own.hi.to_raw() <= e.full.hi.to_raw(), "{:?}", n.kind());
            }
        }
    }
    assert!(missing.is_empty(), "declarations without a row: {missing:#?}");
    assert!(extra.is_empty(), "instantiations with a row: {extra:#?}");
    ast.decl_extents.verify_namespace_defs(ast).expect("namespace_defs invariant");
}

#[test]
fn the_api_answers_from_the_row() {
    let (sm, _, tu) = parse(true);
    let ast = &tu.ast;
    // A declarator group: the shared prefix and each own range.
    let b = ast.decl_extent(find(ast, "b", "Var")).expect("b");
    assert_eq!(text(&sm, b.full), "[[maybe_unused]] static const int a = 1, *b = nullptr;");
    assert_eq!(text(&sm, b.own), "*b = nullptr");
    assert_eq!(text(&sm, b.name), "b");
    assert_eq!(text(&sm, b.prefix().expect("prefix")), "[[maybe_unused]] static const int");
    assert_eq!(text(&sm, b.semi().expect("semi")), ";");
    assert_eq!(b.end, DeclEnd::Semi);
    // A nested namespace definition: `m` qualified from `n`.
    let m = ast.decl_extent(find(ast, "m", "Namespace")).expect("m");
    assert_eq!(text(&sm, m.qualified_name()), "n::m");
    assert_eq!(text(&sm, m.body), "{ int v; }");
    assert_eq!(m.end, DeclEnd::Brace);
    // A member template declared in its class, then defined out of line:
    // each declaration has its own row.
    let fs = find_all(ast, "f", "CXXMethod");
    assert_eq!(fs.len(), 2, "f: the declaration and the definition");
    let fd = ast.decl_extent(fs[0]).expect("f in class");
    assert_eq!(text(&sm, fd.full), "template <class U> void f(U);");
    assert!(!fd.body.lo.is_valid());
    let fe = ast.decl_extent(fs[1]).expect("f out of line");
    assert!(text(&sm, fe.full).starts_with("template <class T, int N> requires (N > 0) template"));
    assert_eq!(text(&sm, fe.qualified_name()), "Tp<T, N>::f");
    assert_eq!(text(&sm, fe.body), "{}");
    // A template and its pattern share one row.
    let tp = find(ast, "Tp", "CXXRecord");
    let tt = ast.described_template(tp).expect("the class template");
    assert!(std::ptr::eq(ast.decl_extent(tp).unwrap(), ast.decl_extent(tt).unwrap()));
    // Bodies: a ctor-initializer, `= default`, `= 0`, a function-try-block.
    let ctor = ast.decl_extent(find_ctor(ast)).expect("S()");
    assert_eq!(text(&sm, ctor.body), ": x(0) {}");
    let pure = ast.decl_extent(find(ast, "pure", "CXXMethod")).expect("pure");
    assert_eq!(text(&sm, pure.body), "= 0");
    let fun = ast.decl_extent(find(ast, "fn", "Function")).expect("fn");
    assert!(
        text(&sm, fun.body).starts_with("try {") && text(&sm, fun.body).ends_with("catch (...) {}")
    );
}

/// The user-declared default constructor of `S`.
fn find_ctor(ast: &Ast) -> DeclId {
    (1..=ast.decls.len() as u32)
        .map(DeclId::new)
        .find(|&d| {
            let n = ast.decls.get(d);
            format!("{:?}", n.kind()) == "CXXConstructor" && !n.has(DeclFlags::IMPLICIT)
        })
        .expect("a constructor")
}

/// Declarations kiln gives one `DeclId` across redeclarations.
const REDECLS: &str = "\
template <class T> struct Q {};
template <> struct Q<int>;
template <> struct Q<int>;
template <> struct Q<int> { int m; };
template <class T> void t(T) {}
extern template void t(int);
template void t(int);
template void t(short);
";

/// One row per written declaration (spec/ast.md §19.1, WP-2470, WP-3874,
/// WP-4738): each explicit specialization redeclaration and each explicit
/// instantiation directive has its own `DeclId` and its own row.
#[test]
fn every_redeclaration_keeps_its_row() {
    let (sm, _, tu) = parse_src(REDECLS, true);
    let ast = &tu.ast;
    let t = &ast.decl_extents;
    let rows = |d: DeclId| -> Vec<&str> { t.rows_of(d).map(|e| text(&sm, e.full)).collect() };
    let q: Vec<DeclId> = find_all(ast, "Q", "CXXRecord")
        .into_iter()
        .filter(|&d| ast.spec_info(d).is_some())
        .collect();
    assert_eq!(q.len(), 3, "three declarations of specialization Q<int>");
    let q_rows: Vec<&str> = q.iter().flat_map(|&d| rows(d)).collect();
    assert_eq!(
        q_rows,
        [
            "template <> struct Q<int>;",
            "template <> struct Q<int>;",
            "template <> struct Q<int> { int m; };"
        ]
    );
    assert_eq!(text(&sm, ast.decl_extent(q[2]).expect("Q<int> def").body), "{ int m; }");
    let mut ts: Vec<Vec<&str>> = find_all(ast, "t", "Function")
        .into_iter()
        .map(rows)
        .filter(|r| !r.is_empty() && !r.iter().any(|x| x.contains('{')))
        .collect();
    ts.sort();
    assert_eq!(
        ts,
        [
            vec!["extern template void t(int);"],
            vec!["template void t(int);"],
            vec!["template void t(short);"],
        ]
    );
}

/// Explicit instantiations with attributes (WP-2541).
const INST_ATTRS: &str = "\
template <class T> void f(T) {}
template <class T> struct C {};
template <class T> T v = T();
extern template __attribute__((weak)) void f<int>(int);
template __attribute__((visibility(\"hidden\"))) void f<int>(int) __attribute__((weak));
template struct __attribute__((visibility(\"hidden\"))) C<long>;
template __attribute__((weak)) int v<int>;
";

/// An explicit instantiation declares nothing, so its row records its
/// attributes as written: each one's kind and extent, from its name to
/// its last token, the dropped one after the declarator too (spec/ast.md
/// §19.2; WP-2541). Sema merges the decl-specifier ones onto the
/// specialization.
#[test]
fn an_explicit_instantiation_row_keeps_its_attributes() {
    use kiln_ast::attr::{AttrKind, AttrSyntax};
    let (sm, file, tu) = parse_src(INST_ATTRS, true);
    let ast = &tu.ast;
    let table = &ast.decl_extents;
    let written = |x: DeclId, row: usize| -> Vec<(AttrKind, AttrSyntax, &str)> {
        table.row_attrs(x, row).map(|a| (a.kind, a.syntax, text(&sm, a.span))).collect()
    };
    let fs: Vec<DeclId> = find_all(ast, "f", "Function")
        .into_iter()
        .filter(|&x| table.rows_of(x).count() == 1 && ast.spec_info(x).is_some())
        .collect();
    assert_eq!(fs.len(), 2, "f<int>, written twice as distinct explicit instantiation directives");
    assert_eq!(ast.first(fs[0]), ast.first(fs[1]));
    let vis = (AttrKind::VISIBILITY, AttrSyntax::Gnu, "visibility(\"hidden\")");
    assert_eq!(written(fs[0], 0), [(AttrKind::WEAK, AttrSyntax::Gnu, "weak")]);
    assert_eq!(written(fs[1], 0), [vis, (AttrKind::WEAK, AttrSyntax::Gnu, "weak")]);
    let class = find_all(ast, "C", "CXXRecord")
        .into_iter()
        .find(|&x| table.row_attrs(x, 0).next().is_some() || table.row_attrs(x, 1).next().is_some())
        .expect("C<long> has a written attribute");
    let last = table.rows_of(class).count() - 1;
    assert_eq!(written(class, last), [vis]);
    let var = find_all(ast, "v", "Var")
        .into_iter()
        .find(|&x| table.row_attrs(x, 0).next().is_some())
        .expect("v<int> has a written attribute");
    assert_eq!(written(var, 0), [(AttrKind::WEAK, AttrSyntax::Gnu, "weak")]);
    // Merged: the decl-specifier attributes only (on the canonical specialization).
    let merged: Vec<AttrKind> = ast
        .lists
        .iter(ast.attrs.of_decl(ast.first(fs[0])))
        .map(|a| ast.attrs.get(a).kind)
        .collect();
    assert!(merged.contains(&AttrKind::WEAK) && merged.contains(&AttrKind::VISIBILITY));
    let dump = table.dump(ast, &sm, Some(file));
    assert!(dump.contains(" attr=Weak@4:32-4:36"), "{dump}");
    assert!(dump.contains(" attr=Visibility@5:25-5:45"), "{dump}");
}

/// An elaborated-type-specifier naming a class declared elsewhere, even
/// through a specialization's qualifier, leaves the definition's row
/// alone and adds none (WP-2629); one that declares the class has its
/// row. A label, a GNU local label and a postcondition's result name
/// have rows, a label declared by `__label__` and then defined two
/// (WP-2630).
#[test]
fn references_declare_nothing_and_statement_declarations_have_rows() {
    let (sm, _, tu) = parse(true);
    let ast = &tu.ast;
    let t = &ast.decl_extents;
    let rows = |d: DeclId| -> Vec<(&str, &str)> {
        t.rows_of(d).map(|e| (text(&sm, e.full), text(&sm, e.name))).collect()
    };
    let one = |name: &str, kind: &str| -> Vec<Vec<(&str, &str)>> {
        find_all(ast, name, kind).into_iter().map(rows).filter(|r| !r.is_empty()).collect()
    };
    assert_eq!(one("QS", "CXXRecord"), [[("struct QS {};", "QS")]]);
    assert!(t.get(find(ast, "QS", "CXXRecord")).is_some_and(|e| !e.qual.is_valid()));
    assert_eq!(one("QE", "Enum"), [[("enum QE { qe };", "QE")]]);
    assert_eq!(one("QI", "CXXRecord"), [[("struct QI {};", "QI")]]);
    assert_eq!(one("Fresh", "CXXRecord"), [[("struct Fresh *fresh;", "Fresh")]]);
    assert_eq!(one("ll", "Label"), [[("__label__ ll;", "ll"), ("ll:", "ll")]]);
    assert_eq!(one("lab", "Label"), [[("lab:", "lab")]]);
    assert_eq!(one("res", "ContractResultName"), [[("res:", "res")]]);
    assert_eq!(one("ra", "ContractResultName"), [[("ra [[maybe_unused]] :", "ra")]]);
    for (name, kind, full) in [
        ("rx", "Var", "int rx"),
        ("ce", "Var", "int ce"),
        ("ex", "Var", "auto ex"),
        ("rt", "ParmVar", "T rt"),
        ("ry", "Binding", "auto [ry, rz]"),
    ] {
        assert_eq!(one(name, kind), [[(full, name)]], "{kind} '{name}'");
    }
}

/// WP-3688: declaration-extent rows for label definitions and GNU `__label__`
/// declarations: a label defined after a forward `goto`, a `__label__`
/// declaration plus its later definition (one `LabelDecl`, two rows), a
/// label with a trailing GNU attribute, and a label with a leading C++11
/// attribute.
#[test]
fn label_decl_extents_forward_local_and_attributed() {
    let src = "\
void f() {
  goto after;
  after: ;
  {
    __label__ a, b;
    goto a;
    a: ;
    b: ;
  }
  gnu_attr: __attribute__((unused));
  [[maybe_unused]] cxx_attr: ;
}
";
    let (sm, _, tu) = parse_src(src, true);
    let ast = &tu.ast;
    let t = &ast.decl_extents;
    let rows = |d: DeclId| -> Vec<(&str, &str, &str)> {
        t.rows_of(d).map(|e| (text(&sm, e.full), text(&sm, e.own), text(&sm, e.name))).collect()
    };
    let one = |name: &str| -> Vec<Vec<(&str, &str, &str)>> {
        find_all(ast, name, "Label").into_iter().map(rows).filter(|r| !r.is_empty()).collect()
    };
    assert_eq!(one("after"), [[("after:", "after:", "after")]]);
    assert_eq!(
        one("a"),
        [[("__label__ a, b;", "a", "a"), ("a:", "a:", "a")]],
        "__label__ a plus its later definition"
    );
    assert_eq!(
        one("b"),
        [[("__label__ a, b;", "b", "b"), ("b:", "b:", "b")]],
        "__label__ b plus its later definition"
    );
    assert_eq!(
        one("gnu_attr"),
        [[("gnu_attr: __attribute__((unused))", "gnu_attr: __attribute__((unused))", "gnu_attr")]],
        "label with trailing GNU attribute"
    );
    assert_eq!(
        one("cxx_attr"),
        [[("[[maybe_unused]] cxx_attr:", "[[maybe_unused]] cxx_attr:", "cxx_attr")]],
        "label with leading C++11 attribute"
    );
}

/// The `inline` written on each namespace opening (spec/ast.md §19.4,
/// WP-3850): per opening, not the namespace's inlineness
/// ([namespace.def.general]/3: an extension may omit it), so the second
/// opening of `a` has none although `a` is inline; the inline component
/// of a nested definition, an unnamed inline namespace, and an `inline`
/// from a macro (spelled in the `#define`, expanded at its use). Off, no
/// opening has one.
#[test]
fn written_inline_is_per_opening() {
    const SRC: &str = "\
#define INL inline
inline namespace a {}
namespace a {}
namespace x::inline y {}
inline namespace {}
INL namespace m {}
";
    let at = |sm: &SourceManager, l: kiln_source::Loc| {
        let lc = sm.line_col(l).expect("a file location");
        (lc.line, lc.col)
    };
    let (sm, _, tu) = parse_src(SRC, true);
    let ast = &tu.ast;
    let a = find_all(ast, "a", "Namespace");
    assert_eq!(a.len(), 2, "two openings of a");
    let kw = ast.written_inline(a[0]).expect("the first opening writes inline");
    assert_eq!(at(&sm, kw), (2, 1));
    assert_eq!(ast.written_inline(a[1]), None, "the extension writes none");
    assert_eq!(ast.first(a[1]), a[0], "the extension redeclares a");
    assert!(
        ast.decls.namespace(a[1]).is_some_and(kiln_ast::decl::NamespaceData::is_inline),
        "a stays inline"
    );
    assert_eq!(ast.written_inline(find(ast, "x", "Namespace")), None);
    let y = ast.written_inline(find(ast, "y", "Namespace")).expect("y");
    assert_eq!(at(&sm, y), (4, 14));
    let anon = (1..=ast.decls.len() as u32)
        .map(DeclId::new)
        .find(|&d| {
            let n = ast.decls.get(d);
            n.kind() == DeclKind::Namespace && n.name() == kiln_ast::names::DeclName::EMPTY
        })
        .expect("the unnamed namespace");
    assert_eq!(at(&sm, ast.written_inline(anon).expect("unnamed")), (5, 1));
    let m = ast.written_inline(find(ast, "m", "Namespace")).expect("m");
    assert!(sm.is_macro_loc(m));
    assert_eq!(at(&sm, sm.spelling_loc(m)), (1, 13));
    assert_eq!(at(&sm, sm.expansion_loc(m)), (6, 1));
    let (_, _, off) = parse_src(SRC, false);
    let a_off = find(&off.ast, "a", "Namespace");
    assert_eq!(off.ast.written_inline(a_off), None);
}

/// A namespace opening's header (spec/ast.md §19.4, WP-3850): the
/// openings of `namespace a::inline b::c {` share one `namespace` keyword
/// and are listed together, each with its name in its row and its own
/// `inline`; an attribute sema drops (unknown `[[foo]]`) still marks the
/// header; a name from a macro marks it not spelled.
#[test]
fn namespace_header_shape() {
    const SRC: &str = "\
#define NS n
namespace a::inline b::c {}
namespace [[foo]] u {}
namespace NS {}
";
    let at = |sm: &SourceManager, l: kiln_source::Loc| {
        let lc = sm.line_col(l).expect("a file location");
        (lc.line, lc.col)
    };
    let (sm, _, tu) = parse_src(SRC, true);
    let ast = &tu.ast;
    let t = &ast.decl_extents;
    let c = find(ast, "c", "Namespace");
    let opened: Vec<DeclId> = t.namespace_openings(c).collect();
    assert_eq!(opened, [find(ast, "a", "Namespace"), find(ast, "b", "Namespace"), c]);
    let names: Vec<&str> =
        opened.iter().map(|&d| text(&sm, ast.decl_extent(d).expect("row").name)).collect();
    assert_eq!(names, ["a", "b", "c"]);
    let heads: Vec<_> = opened.iter().map(|&d| t.namespace_head(d).expect("head")).collect();
    assert!(heads.iter().all(|h| at(&sm, h.namespace_kw) == (2, 1) && h.flags == 0));
    let inl: Vec<_> = heads.iter().map(|h| h.inline().map(|l| at(&sm, l))).collect();
    assert_eq!(inl, [None, Some((2, 14)), None]);
    let u = t.namespace_head(find(ast, "u", "Namespace")).expect("u");
    assert!(u.has_attrs() && !u.not_spelled());
    let n = find(ast, "n", "Namespace");
    assert!(t.namespace_head(n).is_some_and(|h| h.not_spelled() && !h.has_attrs()));
    assert_eq!(t.namespace_openings(n).count(), 1);
    let (_, _, off) = parse_src(SRC, false);
    assert!(off.ast.decl_extents.namespace_head(find(&off.ast, "c", "Namespace")).is_none());
}

/// WP-4533 ([namespace.def.general], [dcl.attr.deprecated]): a post-name
/// spelling still belongs to the namespace opening, including its raw
/// specifier extent and position relative to the name.
#[test]
fn namespace_post_name_attributes() {
    use kiln_ast::clause_extents::AttrTarget;
    use kiln_ast::decl_extents::DeclExtents;
    use kiln_diag::{DiagId, Level};
    use kiln_snap::{Reader, Writer};

    const SRC: &str = "namespace [[]] before_attrs {}
namespace after_attrs [[deprecated]] { int value; }
namespace [[]] mixed_attrs __attribute__(()) [[]] {}
namespace plain_namespace {}
int use() { return after_attrs::value; }
";
    for clang_compat in [19, 22] {
        for pedantic in [false, true] {
            let sm = SourceManager::new();
            let file = sm.add_virtual("attrs.cpp", SRC.to_owned()).unwrap();
            let interner = Arc::new(Interner::new());
            let sink = MemorySink::new();
            let diag_opts = DiagOptions { clang_compat, pedantic, ..DiagOptions::default() };
            let engine = DiagEngine::new(&sm, &diag_opts, sink.clone());
            let opts = ParseOptions {
                clang_compat,
                decl_extents: true,
                clause_extents: true,
                ..ParseOptions::default()
            };
            let target = Target::for_arch(Arch::X86_64);
            let tu =
                parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
            let ast = &tu.ast;
            let diag = sink.diagnostics();
            assert!(diag.iter().all(|d| d.level == Level::Warning), "{diag:?}");
            let post = find(ast, "after_attrs", "Namespace");
            assert_eq!(
                diag.iter().filter(|d| d.group() == Some("deprecated-declarations")).count(),
                1
            );
            assert_eq!(
                diag.iter()
                    .filter(|d| d.id == Some(DiagId::parse_ext_namespace_post_name_attributes))
                    .count(),
                if pedantic { 2 } else { 0 },
            );
            let post_attrs: Vec<_> = ast
                .clause_extents
                .attr_specifiers()
                .iter()
                .filter(|a| a.target == AttrTarget::Decl(post))
                .collect();
            assert_eq!(post_attrs.len(), 1);
            assert_eq!(
                sm.span_text(Span::new(post_attrs[0].first, post_attrs[0].last.with_offset(1))),
                Some("[[deprecated]]")
            );

            let mut writer = Writer::new();
            writer.put(&ast.decl_extents);
            let restored: DeclExtents = Reader::new(&writer.into_bytes()).get().unwrap();
            for (name, before, after) in [
                ("before_attrs", true, false),
                ("after_attrs", false, true),
                ("mixed_attrs", true, true),
                ("plain_namespace", false, false),
            ] {
                let d = find(ast, name, "Namespace");
                let def = ast.namespace_def(d).unwrap();
                assert_eq!(
                    (def.has_attrs, def.attrs_before_name, def.attrs_after_name),
                    (before || after, before, after),
                    "{name}"
                );
                assert_eq!(restored.namespace_def(ast, d), Some(def), "{name}");
            }
        }
    }
}

fn parse_with_headers_and_resources(
    main_name: &str,
    main_src: &str,
    headers: &[(&str, &str)],
    resources: &[(&str, &[u8])],
    on: bool,
) -> (SourceManager, kiln_source::FileId, kiln_parse::ParsedTu) {
    let sm = SourceManager::new();
    let file = sm.add_virtual(main_name, main_src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { decl_extents: on, ..ParseOptions::default() };
    let mut ppo = kiln_pp::PpOptions::new(opts.std);
    ppo.parser_pragmas = true;
    ppo.modules = Some(kiln_pp::ModuleOptions::default());
    let mut resolver = kiln_pp::MemoryResolver::new();
    for &(name, text) in headers {
        resolver = resolver.with_header(name, text);
    }
    for &(name, bytes) in resources {
        resolver = resolver.with_resource(name, bytes);
    }
    let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &interner, ppo);
    pp.set_include_resolver(Box::new(resolver));
    pp.enter_main_file(file);
    let target = Target::for_arch(Arch::X86_64);
    let (tu, _) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        target,
        &opts,
        ConstexprLimits::default(),
    );
    assert_eq!(engine.error_count(), 0, "the source has errors: {:?}", sink.diagnostics());
    drop(engine);
    (sm, file, tu)
}

fn parse_with_headers(
    main_name: &str,
    main_src: &str,
    headers: &[(&str, &str)],
    on: bool,
) -> (SourceManager, kiln_source::FileId, kiln_parse::ParsedTu) {
    parse_with_headers_and_resources(main_name, main_src, headers, &[], on)
}

/// WP-3875 (a) & (b): multi-file namespace-definition repro (`b.h` / `n1.h` /
/// `a.cpp` / `c.cpp`). Raw token locations are never repaired into another
/// file, and a declaration spanning files reports `FileRangeError::SpansFiles`.
#[test]
fn namespace_defs_multifile_repro() {
    use kiln_ast::decl_extents::FileRangeError;

    const B_H: &str = "\
namespace
#ifdef ALT
#include \"n1.h\"
#endif
legacy { static constexpr int g() { return 2; } }
#ifdef ALT
;}
#endif
";
    const N1_H: &str = "other { struct\n";
    const A_CPP: &str = "#include \"b.h\"\n";
    const C_CPP: &str = "\
#define ALT
#include \"b.h\"
static_assert(other::legacy::g() == 2);
";

    let file_of = |sm: &SourceManager, loc: kiln_source::Loc| {
        let (f, off) = sm.offset_of(loc).expect("file loc");
        (sm.file_name(f).to_owned(), off)
    };

    // c.cpp: ONE namespace-definition row, for `other`.
    let (sm_c, _, tu_c) = parse_with_headers("c.cpp", C_CPP, &[("b.h", B_H), ("n1.h", N1_H)], true);
    let ast_c = &tu_c.ast;
    ast_c.decl_extents.verify_namespace_defs(ast_c).expect("invariant holds");
    let rows_c: Vec<_> = ast_c.namespace_defs().collect();
    assert_eq!(rows_c.len(), 1, "c.cpp must have exactly one namespace-definition row");
    let r = rows_c[0];
    let other = find(ast_c, "other", "Namespace");
    assert_eq!(r.decl, other);
    assert_eq!(ast_c.namespace_def(other), Some(r));
    assert_eq!(r.parent, ast_c.tu);
    assert_eq!(r.component_index, 0);
    assert_eq!(r.component_count, 1);
    assert_eq!(r.first_decl, other);
    assert_eq!(r.inline_kw, None);
    assert!(!r.has_attrs);
    assert!(r.not_spelled);
    assert_eq!(file_of(&sm_c, r.namespace_kw), ("b.h".into(), 0));
    let name_span = r.name.expect("named namespace");
    assert_eq!(text(&sm_c, name_span), "other");
    assert_eq!(file_of(&sm_c, name_span.lo).0, "n1.h");
    assert_eq!(file_of(&sm_c, r.lbrace).0, "n1.h");
    let rbrace = r.rbrace.expect("closing brace");
    assert_eq!(file_of(&sm_c, rbrace).0, "b.h");
    assert_eq!(sm_c.span_text(Span::new(rbrace, rbrace.with_offset(1))), Some("}"));
    // `legacy` is a struct in c.cpp, not a namespace.
    let legacy = find(ast_c, "legacy", "CXXRecord");
    assert_eq!(ast_c.namespace_def(legacy), None);
    // Part (b): both `other` and `legacy` span `b.h` and `n1.h`; `g` is wholly in `b.h`.
    assert_eq!(ast_c.decl_file_range(other, &sm_c), Err(FileRangeError::SpansFiles));
    assert_eq!(ast_c.decl_file_range(legacy, &sm_c), Err(FileRangeError::SpansFiles));
    let g = find(ast_c, "g", "CXXMethod");
    let g_range = ast_c.decl_file_range(g, &sm_c).expect("g is wholly in b.h");
    assert_eq!(sm_c.file_name(g_range.file), "b.h");
    assert_eq!(g_range.text(&sm_c), Some("static constexpr int g() { return 2; }"));

    // a.cpp: ONE namespace-definition row, for `legacy`, all tokens in `b.h`.
    let (sm_a, _, tu_a) = parse_with_headers("a.cpp", A_CPP, &[("b.h", B_H), ("n1.h", N1_H)], true);
    let ast_a = &tu_a.ast;
    ast_a.decl_extents.verify_namespace_defs(ast_a).expect("invariant holds");
    let rows_a: Vec<_> = ast_a.namespace_defs().collect();
    assert_eq!(rows_a.len(), 1, "a.cpp must have exactly one namespace-definition row");
    let ra = rows_a[0];
    let ns_legacy = find(ast_a, "legacy", "Namespace");
    assert_eq!(ra.decl, ns_legacy);
    assert_eq!(ra.parent, ast_a.tu);
    assert_eq!(file_of(&sm_a, ra.namespace_kw), ("b.h".into(), 0));
    let name_a = ra.name.expect("named");
    assert_eq!(text(&sm_a, name_a), "legacy");
    assert_eq!(file_of(&sm_a, name_a.lo).0, "b.h");
    assert_eq!(file_of(&sm_a, ra.lbrace).0, "b.h");
    assert_eq!(file_of(&sm_a, ra.rbrace.expect("rbrace")).0, "b.h");
    let legacy_range = ast_a.decl_file_range(ns_legacy, &sm_a).expect("legacy is wholly in b.h");
    assert_eq!(sm_a.file_name(legacy_range.file), "b.h");
    assert!(legacy_range.text(&sm_a).unwrap().starts_with("namespace"));
    assert!(legacy_range.text(&sm_a).unwrap().ends_with('}'));
}

/// WP-3875 (a): nested namespaces (`a::b::c`, `x::inline y::z`), inline
/// namespaces, attributes, macro-written namespaces, `extern "C++" {}`,
/// `export {}` (module unit), anonymous namespaces, digraph braces, and
/// zero recording when off.
#[test]
fn namespace_defs_all_forms_and_parents() {
    const SRC: &str = "\
export module wp3875_ns;
#define NS namespace from_macro {
namespace a::b::c {}
namespace x::inline y::z {}
inline namespace inl {}
namespace inl {}
namespace [[deprecated]] attr_pre {}
namespace attr_post __attribute__((visibility(\"default\"))) {}
NS int mv; }
extern \"C++\" { namespace in_linkage {} }
export { namespace in_export {} }
export namespace exported_ns {}
namespace {}
namespace wrap { inline namespace {} }
namespace dg <% %>
";
    let (sm, _, tu) = parse_src(SRC, true);
    let ast = &tu.ast;
    ast.decl_extents.verify_namespace_defs(ast).expect("invariant holds");

    // Nested `a::b::c`: indices 0, 1, 2; count 3; first_decl = ns_a; parent chain tu -> ns_a -> ns_b.
    let (ns_a, ns_b, ns_c) =
        (find(ast, "a", "Namespace"), find(ast, "b", "Namespace"), find(ast, "c", "Namespace"));
    for (idx, (&decl, parent)) in [ns_a, ns_b, ns_c].iter().zip([ast.tu, ns_a, ns_b]).enumerate() {
        let row = ast.namespace_def(decl).expect("row");
        assert_eq!(row.component_index, idx as u32);
        assert_eq!(row.component_count, 3);
        assert_eq!(row.first_decl, ns_a);
        assert_eq!(row.parent, parent);
        assert_eq!(row.inline_kw, None);
        assert!(!row.has_attrs);
        assert!(row.rbrace.is_some());
    }

    // Nested `x::inline y::z`: inline only on middle component `y`.
    let (ns_x, ns_y, ns_z) =
        (find(ast, "x", "Namespace"), find(ast, "y", "Namespace"), find(ast, "z", "Namespace"));
    assert_eq!(ast.namespace_def(ns_x).unwrap().inline_kw, None);
    assert!(ast.namespace_def(ns_y).unwrap().inline_kw.is_some());
    assert_eq!(ast.namespace_def(ns_z).unwrap().inline_kw, None);
    assert_eq!(ast.namespace_def(ns_z).unwrap().first_decl, ns_x);
    assert_eq!(ast.namespace_def(ns_z).unwrap().component_index, 2);
    assert_eq!(ast.namespace_def(ns_z).unwrap().component_count, 3);

    // `inline namespace inl {}` then `namespace inl {}`.
    let inls = find_all(ast, "inl", "Namespace");
    assert_eq!(inls.len(), 2);
    assert!(ast.namespace_def(inls[0]).unwrap().inline_kw.is_some());
    assert_eq!(ast.namespace_def(inls[1]).unwrap().inline_kw, None);

    // Attributes before and after name.
    assert!(ast.namespace_def(find(ast, "attr_pre", "Namespace")).unwrap().has_attrs);
    assert!(ast.namespace_def(find(ast, "attr_post", "Namespace")).unwrap().has_attrs);

    // Macro-written namespace: raw macro locs for header, file loc for `}`.
    let fm = ast.namespace_def(find(ast, "from_macro", "Namespace")).unwrap();
    assert!(sm.is_macro_loc(fm.namespace_kw));
    assert!(sm.is_macro_loc(fm.name.expect("name").lo));
    assert!(sm.is_macro_loc(fm.lbrace));
    assert!(!sm.is_macro_loc(fm.rbrace.expect("rbrace")));
    assert!(fm.not_spelled);
    let fm_range = ast.decl_file_range(fm.decl, &sm).expect("macro ns range");
    assert_eq!(fm_range.text(&sm), Some("NS int mv; }"));

    // Lexical parents: LinkageSpec and Export.
    let in_link = ast.namespace_def(find(ast, "in_linkage", "Namespace")).unwrap();
    assert_eq!(ast.decls.get(in_link.parent).kind(), DeclKind::LinkageSpec);
    let in_exp = ast.namespace_def(find(ast, "in_export", "Namespace")).unwrap();
    assert_eq!(ast.decls.get(in_exp.parent).kind(), DeclKind::Export);
    let exp_ns = ast.namespace_def(find(ast, "exported_ns", "Namespace")).unwrap();
    assert_eq!(ast.decls.get(exp_ns.parent).kind(), DeclKind::Export);

    // Anonymous namespaces: `name == None`.
    let anons: Vec<_> = ast.namespace_defs().filter(|r| r.name.is_none()).collect();
    assert_eq!(anons.len(), 2);
    assert_eq!(anons[0].inline_kw, None);
    assert!(anons[1].inline_kw.is_some());

    // Digraph braces `<% %>`: `rbrace` points directly at `%>`.
    let dg = ast.namespace_def(find(ast, "dg", "Namespace")).unwrap();
    assert_eq!(sm.span_text(Span::new(dg.lbrace, dg.lbrace.with_offset(2))), Some("<%"));
    let dg_rb = dg.rbrace.expect("dg rbrace");
    assert_eq!(sm.span_text(Span::new(dg_rb, dg_rb.with_offset(2))), Some("%>"));

    // Off: zero rows recorded.
    let (_, _, off) = parse_src(SRC, false);
    assert_eq!(off.ast.namespace_defs().len(), 0);
    assert_eq!(off.ast.namespace_def(find(&off.ast, "a", "Namespace")), None);
}

/// WP-3875 (b): the file range of a declaration's text, including whole
/// outermost macro invocations (object-like, function-like, multi-line,
/// arguments, nested macros, header-defined macros, multi-declarator groups).
#[test]
fn decl_file_range_macros() {
    use kiln_ast::decl_extents::DeclExtents;

    const DEFS_H: &str = "\
#define EXT_INT int
#define EXT_MAKE(n) int n = 7;
";
    const MAIN_CPP: &str = "\
#include \"defs.h\"
#define MY_INT int
#define MAKE_VAR(n) int n = 1;
#define MAKE_VAR_NOSEMI(n) int n = 2
#define DECL(name) int name;
#define MAKE_MULTI(a, b) int a = b;
#define VAL(x) x
#define INNER(x) x
#define OUTER(x) INNER(x)
#define TWO int t1; int t2;
int plain = 0;
MY_INT ty_macro;
MAKE_VAR(whole_macro)
MAKE_VAR_NOSEMI(macro_plus_semi);
DECL(arg_name)
MAKE_MULTI(
    multi_var,
    42
)
void fn_param(int p = VAL(
    99
));
int d1 = 1, d2 = 2;
OUTER(int nested_whole = 1;)
OUTER(int) nested_ty = 2;
TWO
EXT_INT from_hdr_ty;
EXT_MAKE(from_hdr_whole)
";

    let (sm, main_file, tu) = parse_with_headers("main.cpp", MAIN_CPP, &[("defs.h", DEFS_H)], true);
    let ast = &tu.ast;
    let range_text = |d: DeclId| -> String {
        let r = ast.decl_file_range(d, &sm).expect("single file range");
        assert_eq!(r.file, main_file);
        r.text(&sm).expect("valid utf-8").to_owned()
    };

    assert_eq!(range_text(find(ast, "plain", "Var")), "int plain = 0;");
    assert_eq!(range_text(find(ast, "ty_macro", "Var")), "MY_INT ty_macro;");
    assert_eq!(range_text(find(ast, "whole_macro", "Var")), "MAKE_VAR(whole_macro)");
    assert_eq!(
        range_text(find(ast, "macro_plus_semi", "Var")),
        "MAKE_VAR_NOSEMI(macro_plus_semi);"
    );
    assert_eq!(range_text(find(ast, "arg_name", "Var")), "DECL(arg_name)");
    assert_eq!(range_text(find(ast, "multi_var", "Var")), "MAKE_MULTI(\n    multi_var,\n    42\n)");
    assert_eq!(range_text(find(ast, "p", "ParmVar")), "int p = VAL(\n    99\n)");
    let d1 = find(ast, "d1", "Var");
    let d2 = find(ast, "d2", "Var");
    assert_eq!(range_text(d1), "int d1 = 1, d2 = 2;");
    assert_eq!(range_text(d2), "int d1 = 1, d2 = 2;");
    assert_eq!(
        DeclExtents::span_file_range(ast.decl_extent(d1).unwrap().own, &sm).unwrap().text(&sm),
        Some("d1 = 1")
    );
    assert_eq!(
        DeclExtents::span_file_range(ast.decl_extent(d2).unwrap().own, &sm).unwrap().text(&sm),
        Some("d2 = 2")
    );
    assert_eq!(range_text(find(ast, "nested_whole", "Var")), "OUTER(int nested_whole = 1;)");
    assert_eq!(range_text(find(ast, "nested_ty", "Var")), "OUTER(int) nested_ty = 2;");
    assert_eq!(range_text(find(ast, "t1", "Var")), "TWO");
    assert_eq!(range_text(find(ast, "t2", "Var")), "TWO");
    assert_eq!(range_text(find(ast, "from_hdr_ty", "Var")), "EXT_INT from_hdr_ty;");
    assert_eq!(range_text(find(ast, "from_hdr_whole", "Var")), "EXT_MAKE(from_hdr_whole)");
}

/// WP-3875 (b): explicit `Err(FileRangeError)` when a declaration or macro
/// invocation spans files, has no extent, or points to synthetic buffers.
#[test]
fn decl_file_range_errors() {
    use kiln_ast::decl_extents::{DeclExtents, FileRangeError};

    const HEAD_H: &str = "int\n";
    const TAIL_H: &str = "= 5;\n";
    const MID_H: &str = "mid_var = 9\n";
    const OPEN_H: &str = "F(\n";
    const MAIN_CPP: &str = "\
#define F(x) int bad_macro = x;
#include \"head.h\"
span_start = 1;
int span_end
#include \"tail.h\"
int
#include \"mid.h\"
;
#include \"open.h\"
3)
template <class T> struct Box { T v; };
Box<int> box_inst;
";

    let (sm, _, tu) = parse_with_headers(
        "main.cpp",
        MAIN_CPP,
        &[("head.h", HEAD_H), ("tail.h", TAIL_H), ("mid.h", MID_H), ("open.h", OPEN_H)],
        true,
    );
    let ast = &tu.ast;

    assert_eq!(
        ast.decl_file_range(find(ast, "span_start", "Var"), &sm),
        Err(FileRangeError::SpansFiles)
    );
    assert_eq!(
        ast.decl_file_range(find(ast, "span_end", "Var"), &sm),
        Err(FileRangeError::SpansFiles)
    );
    assert_eq!(
        ast.decl_file_range(find(ast, "mid_var", "Var"), &sm),
        Err(FileRangeError::SpansFiles)
    );
    assert_eq!(
        ast.decl_file_range(find(ast, "bad_macro", "Var"), &sm),
        Err(FileRangeError::MacroSpansFiles)
    );
    let box_inst_spec = find_all(ast, "Box", "CXXRecord")
        .into_iter()
        .find(|&d| ast.decl_extent(d).is_none())
        .expect("Box<int> instantiation has no extent");
    assert_eq!(ast.decl_file_range(box_inst_spec, &sm), Err(FileRangeError::NoExtent));
    assert_eq!(DeclExtents::span_file_range(Span::INVALID, &sm), Err(FileRangeError::Synthetic));
    let builtin_file = sm.add_virtual("<built-in>", "int bi;".to_owned()).unwrap();
    assert_eq!(
        DeclExtents::span_file_range(sm.file_span(builtin_file), &sm),
        Err(FileRangeError::Synthetic)
    );

    // Off: `NoExtent` for every declaration.
    let (sm_off, _, off) = parse_src("int x = 1;", false);
    assert_eq!(
        off.ast.decl_file_range(find(&off.ast, "x", "Var"), &sm_off),
        Err(FileRangeError::NoExtent)
    );
}

/// WP-3875 (b): interior `#include`, `#embed`, and cross-file macro
/// invocations inside a declaration whose endpoints are in one file must
/// still be rejected, while normal interior macros and adjacent `#include`s
/// continue to succeed.
#[test]
fn decl_file_range_interior_directives_and_macros() {
    use kiln_ast::decl_extents::{DeclExtents, FileRangeError};

    const V_H: &str = "5\n";
    const MEMBERS_H: &str = "int m1; int m2;\n";
    const EMPTY_H: &str = "\n";
    const BEFORE_H: &str = "int before_decl = 1;\n";
    const AFTER_H: &str = "int after_decl = 2;\n";
    const OPEN_MID_H: &str = "VAL(\n";
    const MAIN_CPP: &str = "\
#define ADD(a, b) ((a) + (b))
#define VAL(x) (x)
#define HDR \"v.h\"
int inc_expr = (
#include \"v.h\"
);
int inc_macro_hdr = (
#include HDR
);
int inc_empty = (
#include \"empty.h\"
1);
struct IncMembers {
#include \"members.h\"
};
const unsigned char embedded[] = {
#embed \"bytes.bin\"
};
int cross_open = 1 +
#include \"open_mid.h\"
2) + 3;
int ok_macro = ADD(1, 2);
#include \"before.h\"
int ok_between = 7;
#include \"after.h\"
";

    let (sm, main_file, tu) = parse_with_headers_and_resources(
        "main.cpp",
        MAIN_CPP,
        &[
            ("v.h", V_H),
            ("members.h", MEMBERS_H),
            ("empty.h", EMPTY_H),
            ("before.h", BEFORE_H),
            ("after.h", AFTER_H),
            ("open_mid.h", OPEN_MID_H),
        ],
        &[("bytes.bin", &[1, 2, 3])],
        true,
    );
    let ast = &tu.ast;

    assert_eq!(
        ast.decl_file_range(find(ast, "inc_expr", "Var"), &sm),
        Err(FileRangeError::SpansFiles),
        "interior #include in expression"
    );
    assert_eq!(
        ast.decl_file_range(find(ast, "inc_macro_hdr", "Var"), &sm),
        Err(FileRangeError::SpansFiles),
        "interior macro-expanded #include"
    );
    assert_eq!(
        ast.decl_file_range(find(ast, "inc_empty", "Var"), &sm),
        Err(FileRangeError::SpansFiles),
        "conservative rejection of empty interior #include"
    );
    let inc_members = find(ast, "IncMembers", "CXXRecord");
    assert_eq!(
        ast.decl_file_range(inc_members, &sm),
        Err(FileRangeError::SpansFiles),
        "interior #include of struct members"
    );
    assert_eq!(
        DeclExtents::span_file_range(ast.decl_extent(inc_members).unwrap().body, &sm),
        Err(FileRangeError::SpansFiles),
        "span_file_range rejects interior #include in body"
    );
    assert_eq!(
        ast.decl_file_range(find(ast, "embedded", "Var"), &sm),
        Err(FileRangeError::SpansFiles),
        "interior #embed inside braces"
    );
    assert_eq!(
        ast.decl_file_range(find(ast, "cross_open", "Var"), &sm),
        Err(FileRangeError::MacroSpansFiles),
        "interior macro opening in header and closing in main file"
    );

    // Positive controls.
    let ok_macro = ast.decl_file_range(find(ast, "ok_macro", "Var"), &sm).expect("ok_macro");
    assert_eq!(ok_macro.file, main_file);
    assert_eq!(ok_macro.text(&sm), Some("int ok_macro = ADD(1, 2);"));

    let ok_between = ast.decl_file_range(find(ast, "ok_between", "Var"), &sm).expect("ok_between");
    assert_eq!(ok_between.file, main_file);
    assert_eq!(ok_between.text(&sm), Some("int ok_between = 7;"));
}

/// WP-3875 (a): an unclosed namespace at EOF has `rbrace == None`, passes
/// `verify_namespace_defs`, and dumps `rbrace=none`.
#[test]
fn namespace_unclosed_eof_dumps_rbrace_none() {
    let sm = SourceManager::new();
    let file = sm.add_virtual("eof.cpp", "namespace unclosed {\nint x = 1;\n".to_owned()).unwrap();
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink);
    let opts = ParseOptions { decl_extents: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert!(engine.error_count() > 0, "unclosed namespace reports a parse error");
    drop(engine);

    let ast = &tu.ast;
    ast.decl_extents.verify_namespace_defs(ast).expect("invariant holds on unclosed EOF");
    let ns = find(ast, "unclosed", "Namespace");
    let def = ast.namespace_def(ns).expect("NamespaceDef present");
    assert_eq!(def.rbrace, None);
    let dumped = ast.decl_extents.dump(ast, &sm, Some(file));
    assert!(
        dumped.lines().any(|l| l.starts_with("Namespace 'unclosed'") && l.contains(" rbrace=none")),
        "expected rbrace=none in dump:\n{dumped}"
    );
}

/// `-fkiln-dump-decl-extents` uses exact float template-argument spelling
/// (WP-3883) so `S<1.0>::k` and `S<1.0f>::k` print distinctly.
#[test]
fn dump_distinguishes_float_nttp_specializations() {
    const SRC: &str = "\
template <auto V> struct S { static const int k; };
template <> const int S<1.0>::k = 1;
template <> const int S<1.0f>::k = 2;
template <> struct S<1.0000000000000002> { static constexpr int k = 3; };
";
    let (sm, file, tu) = parse_src(SRC, true);
    let dump = tu.ast.decl_extents.dump(&tu.ast, &sm, Some(file));
    assert!(dump.contains("Var 'S<1e0>::k'"), "expected S<1e0>::k in dump:\n{dump}");
    assert!(dump.contains("Var 'S<1e0f>::k'"), "expected S<1e0f>::k in dump:\n{dump}");
    assert!(
        dump.contains("Var 'S<1.0000000000000002e0>::k'"),
        "expected S<1.0000000000000002e0>::k in dump:\n{dump}"
    );
}

/// [temp.expl.spec]/7 (WP-3996): the written specialization begins the
/// redeclaration chain even when its template lives in a shared header.
#[test]
fn explicit_function_specialization_first_decl_is_written() {
    const HEADER: &str =
        include_str!("../../../tests/codegen/Inputs/explicit-specialization-first.hpp");
    const SOURCE: &str =
        include_str!("../../../tests/codegen/explicit_specialization_first_decl.cpp");
    for main_name in ["a.cpp", "b.cpp"] {
        let (sm, main, tu) = parse_with_headers(
            main_name,
            SOURCE,
            &[("Inputs/explicit-specialization-first.hpp", HEADER)],
            true,
        );
        let ast = &tu.ast;
        let mut first_lines = Vec::new();
        for d in ast.decls.ids() {
            if !ast.spec_info(d).is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization) {
                continue;
            }
            let first = ast.first(d);
            let node = ast.decls.get(first);
            assert!(!node.has(DeclFlags::IMPLICIT));
            assert!(ast.prev(first).is_none(), "{main_name}: first declaration has a predecessor");
            let lc = sm.line_col(node.loc()).expect("written specialization location");
            assert_eq!(sm.file_name(lc.file), main_name, "{main_name}: first declaration file");
            assert_eq!(lc.file, main);
            if d != first {
                continue;
            }
            first_lines.push(lc.line);
            if lc.line == 9 {
                let def = ast.definition(first).expect("forward specialization defined");
                assert_eq!(ast.prev(def), Some(first));
                assert_eq!(sm.line_col(ast.decls.get(def).loc()).unwrap().line, 10);
            } else if lc.line == 11 {
                assert!(ast.definition(first).is_none(), "the declaration-only specialization");
            }
        }
        first_lines.sort_unstable();
        assert_eq!(first_lines, [7, 8, 9, 11, 12, 13]);
    }
}

#[test]
fn file_scope_asm_has_its_own_extent() {
    let src = "asm(\"root\");\nnamespace legacy { asm(\"inner\"); struct S { int x; }; }\n\
               extern \"C++\" { asm(\"braced\"); }\nextern \"C++\" asm(\"single\");";
    let (sm, _, tu) = parse_src(src, true);
    let ast = &tu.ast;
    let asms: Vec<_> = ast
        .decls
        .ids()
        .filter(|&d| ast.decls.get(d).kind() == DeclKind::FileScopeAsm)
        .map(|d| {
            let extent = ast.decl_extent(d).expect("file-scope asm extent");
            assert_eq!(extent.end, DeclEnd::Semi);
            text(&sm, extent.full)
        })
        .collect();
    assert_eq!(
        asms,
        [
            "asm(\"root\");",
            "asm(\"inner\");",
            "asm(\"braced\");",
            "extern \"C++\" asm(\"single\");"
        ]
    );
}
