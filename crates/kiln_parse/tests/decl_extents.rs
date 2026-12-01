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
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { decl_extents: on, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source has errors");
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

/// One row per written declaration (spec/ast.md §19.1, WP-2470, WP-3874):
/// each explicit specialization redeclaration has its own `DeclId` and its
/// own row, while explicit instantiations sharing one `DeclId` keep every row
/// in source order, and `decl_extent` answers from the last.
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
            vec!["extern template void t(int);", "template void t(int);"],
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
        .filter(|&x| table.rows_of(x).count() == 2)
        .collect();
    assert_eq!(fs.len(), 1, "f<int>, written twice");
    let vis = (AttrKind::VISIBILITY, AttrSyntax::Gnu, "visibility(\"hidden\")");
    assert_eq!(written(fs[0], 0), [(AttrKind::WEAK, AttrSyntax::Gnu, "weak")]);
    assert_eq!(written(fs[0], 1), [vis, (AttrKind::WEAK, AttrSyntax::Gnu, "weak")]);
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
    // Merged: the decl-specifier attributes only.
    let merged: Vec<AttrKind> =
        ast.lists.iter(ast.attrs.of_decl(fs[0])).map(|a| ast.attrs.get(a).kind).collect();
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
