//! WP-5436: token-less anchor rows and names after a qualified
//! declarator-id in the using-directive witness query ([namespace.udir],
//! [basic.lookup.unqual], [class.mfct], [namespace.memdef]).

use std::fmt::Write as _;
use std::path::Path;

use kiln_ast::DeclId;
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::written_refs::RefRole;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    DirectiveLookup, MovedDeclarations, UsingDirectiveWitnessIndex, UsingDirectiveWitnesses,
};

use super::scratch;

fn parse(path: &Path, std: &str, compat: u8, check: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
    let args = [
        format!("-std={std}"),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = true;
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, 0, "{:?} in {}", report.first_error, path.display());
    super::assert_witnesses_ignore_the_layout(&args);
}

/// Every declaration named `name` in the namespace at `path`.
pub(super) fn members(fe: &FrontEnd<'_, '_>, path: &[&str], name: &str) -> Vec<DeclId> {
    let ast = fe.ast;
    let ident = |s: &str| DeclName::ident(ast.symbols().get(s).unwrap());
    let mut ns = ast.tu;
    for step in path {
        ns = ast.primary_context(ast.lookup.lookup_local(ns, ident(step)).iter().next().unwrap());
    }
    let name = match name.strip_prefix("operator") {
        Some(op) => DeclName::operator(
            (0..=u8::MAX)
                .filter_map(OverloadedOperator::from_u8)
                .find(|o| o.spelling() == op)
                .unwrap(),
        ),
        None => ident(name),
    };
    ast.lookup.lookup_local(ns, name).iter().collect()
}

/// The using-directives of the main file, in source order.
pub(super) fn directives(fe: &FrontEnd<'_, '_>) -> Vec<DeclId> {
    fe.ast
        .written_refs
        .iter()
        .filter(|(_, r)| {
            r.role == RefRole::UsingDirective
                && fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo)).map(|(f, _)| f) == fe.main_file
        })
        .filter_map(|(_, r)| r.enclosing)
        .collect()
}

fn place(fe: &FrontEnd<'_, '_>, loc: kiln_source::Loc) -> String {
    // A row without a position (WP-5437).
    if !loc.is_valid() {
        return "-".to_owned();
    }
    let p = fe.sm.presumed_line_col(fe.sm.spelling_loc(loc)).unwrap();
    let name = Path::new(p.file_name).file_name().unwrap().to_string_lossy().into_owned();
    format!("{name}:{}:{}", p.line, p.col)
}

fn decl_name(fe: &FrontEnd<'_, '_>, d: DeclId) -> String {
    let ast = fe.ast;
    let mut parts = Vec::new();
    let mut cur = Some(d);
    while let Some(c) = cur {
        if c == ast.tu {
            break;
        }
        let name = ast.decls.get(c).name();
        parts.push(match (name.as_ident(), name.as_operator()) {
            (Some(sym), _) => ast.symbols().as_str(sym).to_owned(),
            (None, Some(op)) => format!("operator{}", op.spelling()),
            _ => "?".to_owned(),
        });
        cur = ast.semantic_parent(c);
    }
    parts.reverse();
    parts.join("::")
}

fn lookup(fe: &FrontEnd<'_, '_>, l: DirectiveLookup) -> String {
    let refs = &fe.ast.written_refs;
    match l {
        DirectiveLookup::Written(id) => {
            let r = refs.get(id);
            format!("Written({:?} @{})", r.role, place(fe, r.range.lo))
        }
        DirectiveLookup::Definition { entry, candidate } => format!(
            "Definition(@{} {})",
            place(fe, refs.get(entry).range.lo),
            decl_name(fe, candidate)
        ),
        DirectiveLookup::Spec(s) => {
            format!("Spec(@{})", place(fe, refs.get(refs.spec(s).entry).range.lo))
        }
        DirectiveLookup::Subst { key, row } => {
            let r = &refs.subst_rows(key)[row as usize];
            format!("Subst(@{})", place(fe, refs.get(r.entry).range.lo))
        }
        DirectiveLookup::TokenLess(id) => {
            let r = refs.token_less(id);
            format!("TokenLess({} @{})", r.role.spelling(), place(fe, r.loc))
        }
    }
}

/// The answer, one line per witness or gap.
pub(super) fn describe(fe: &FrontEnd<'_, '_>, answer: &UsingDirectiveWitnesses) -> String {
    let mut out = String::new();
    match answer {
        UsingDirectiveWitnesses::Exact(ws) => {
            out.push_str("Exact\n");
            for w in ws {
                let path: Vec<String> =
                    w.path.iter().map(|&d| place(fe, fe.ast.decls.get(d).loc())).collect();
                writeln!(
                    out,
                    "  {} found={} moved={} path={path:?} selected={}",
                    lookup(fe, w.lookup),
                    decl_name(fe, w.found),
                    decl_name(fe, w.moved),
                    w.selected
                )
                .unwrap();
            }
        }
        UsingDirectiveWitnesses::Unknown(gaps) => {
            out.push_str("Unknown\n");
            for g in gaps {
                let reason = match g.reason {
                    kiln_driver::DirectiveWitnessUnknown::NoRouteEvidence(d) => {
                        format!("NoRouteEvidence({})", decl_name(fe, d))
                    }
                    other => format!("{other:?}"),
                };
                let l = g.lookup.map_or_else(|| "unit".to_owned(), |l| lookup(fe, l));
                writeln!(out, "  {l} {reason}").unwrap();
            }
        }
    }
    out
}

/// The token-less rows of the unit, as `role@file:line:col`.
pub(super) fn token_less_rows(fe: &FrontEnd<'_, '_>) -> Vec<String> {
    fe.ast
        .written_refs
        .token_less_entries()
        .map(|(_, r)| format!("{}@{}", r.role.spelling(), place(fe, r.loc)))
        .collect()
}

/// A moved declaration: the names of its namespaces, then its own name.
pub(super) type Moved<'a> = (&'a [&'a str], &'a str);

/// The answer for each main-file directive of `use.cpp` in `files`, and the
/// unit's token-less rows. The answers under compat 19 and 22 must agree.
fn run(
    name: &str,
    std: &str,
    files: &[(&str, &str)],
    moved: &[Moved<'_>],
) -> (String, Vec<String>) {
    let dir = scratch(name);
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    let mut first: Option<(String, Vec<String>)> = None;
    for compat in [19, 22] {
        let mut answer = String::new();
        let mut rows = Vec::new();
        parse(&dir.join("use.cpp"), std, compat, |fe| {
            let moved: Vec<DeclId> =
                moved.iter().flat_map(|(path, name)| members(fe, path, name)).collect();
            assert!(!moved.is_empty());
            let mut index =
                UsingDirectiveWitnessIndex::new(fe.ast, fe.sm, MovedDeclarations::Decls(&moved));
            for d in directives(fe) {
                answer.push_str(&describe(fe, &index.query(d)));
            }
            rows = token_less_rows(fe);
        });
        match &first {
            None => first = Some((answer, rows)),
            Some((a, _)) => assert_eq!(*a, answer, "compat {compat} differs"),
        }
    }
    first.unwrap()
}

fn has_row(rows: &[String], row: &str) {
    assert!(rows.iter().any(|r| r == row), "no {row} row in {rows:#?}");
}

const FN_H: &str = "#pragma once
template <class F> struct fn;
template <class R> struct fn<R()> { int v = 0; };
inline int capture(fn<int()> f) { return [f] { return f.v; }(); }
";

const SUB_H: &str = "namespace legacy { namespace sub { constexpr int k() { return 7; } } }
";

const LEGACY_H: &str =
    "namespace legacy { struct Out { int n; }; struct P { int print(Out &o) const; }; }
";

const LEGACY_MOVED: &[Moved<'_>] = &[(&["legacy"], "Out"), (&["legacy"], "P")];

const K_WITNESS: &str = "Exact
  Written(Expr @use.cpp:4:15) found=legacy::sub::k moved=legacy::sub::k path=[\"use.cpp:3:1\"] selected=true
";

// -- (1) anchor rows ---------------------------------------------------------

/// Repro 1: the closure copy of `fn<int()>` in a header has a
/// `lambda-capture` anchor row, which looks up only the closure's and
/// `fn`'s constructors.
#[test]
fn clears_a_lambda_capture_anchor() {
    let (answer, rows) = run(
        "wp5436-capture",
        "c++20",
        &[
            ("fn.h", FN_H),
            ("legacy.h", SUB_H),
            (
                "use.cpp",
                "#include \"fn.h\"\n#include \"legacy.h\"\nusing namespace legacy::sub;\nstatic_assert(k() == 7);\n",
            ),
        ],
        &[(&["legacy", "sub"], "k")],
    );
    has_row(&rows, "lambda-capture@fn.h:4:43");
    assert_eq!(answer, K_WITNESS);
}

/// The same header included after the directive: the anchor row is still
/// clear, because it performs no lookup a directive can reach.
#[test]
fn clears_a_lambda_capture_anchor_in_a_header_after_the_directive() {
    let (answer, rows) = run(
        "wp5436-capture-after",
        "c++20",
        &[
            ("fn.h", FN_H),
            ("legacy.h", SUB_H),
            (
                "use.cpp",
                "#include \"legacy.h\"\nusing namespace legacy::sub;\n#include \"fn.h\"\nstatic_assert(k() == 7);\n",
            ),
        ],
        &[(&["legacy", "sub"], "k")],
    );
    has_row(&rows, "lambda-capture@fn.h:4:43");
    assert_eq!(
        answer,
        "Exact
  Written(Expr @use.cpp:4:15) found=legacy::sub::k moved=legacy::sub::k path=[\"use.cpp:2:1\"] selected=true
"
    );
}

/// `M`'s constructor template fails substitution, which places attempts on
/// anchor rows. `mason::count` is moved and reached by the directive, so
/// an anchor read as a lookup of any name is a gap.
const M_HEAD: &str = "namespace mason { constexpr int count(long) { return 1; } }
struct M { M() = default; template <class T, class = typename T::nope> M(T&&); M(const M&) = default; };
M glob;
M& pick(M& r, int);
int other = 0;
using namespace mason;
";

const COUNT: &[Moved<'_>] = &[(&["mason"], "count")];

fn anchors(name: &str, body: &str) -> (String, Vec<String>) {
    let src = format!("{M_HEAD}{body}");
    run(name, "c++23", &[("use.cpp", &src)], COUNT)
}

#[test]
fn clears_a_return_init_anchor() {
    let (answer, rows) = anchors("wp5436-return", "M ret(M& r) { return pick(r, other); }\n");
    has_row(&rows, "return-init@use.cpp:7:15");
    assert_eq!(answer, "Exact\n");
}

#[test]
fn clears_a_throw_init_anchor() {
    let (answer, rows) = anchors("wp5436-throw", "void thr(M& r) { throw pick(r, other); }\n");
    has_row(&rows, "throw-init@use.cpp:7:18");
    assert_eq!(answer, "Exact\n");
}

#[test]
fn clears_a_new_init_anchor() {
    let (answer, rows) =
        anchors("wp5436-new", "void nw(M& r) { delete new auto(pick(r, other)); }\n");
    has_row(&rows, "new-init@use.cpp:7:28");
    assert_eq!(answer, "Exact\n");
}

#[test]
fn clears_a_decl_init_anchor() {
    let (answer, rows) =
        anchors("wp5436-decl-init", "void dflt(decltype(M{}) x = pick(glob, other));\n");
    has_row(&rows, "decl-init@use.cpp:7:25");
    assert_eq!(answer, "Exact\n");
}

/// `decltype(e)::` completes `Box<int*>`, matching its partial
/// specialization.
#[test]
fn clears_a_decltype_scope_anchor() {
    let (answer, rows) = run(
        "wp5436-decltype-scope",
        "c++20",
        &[(
            "use.cpp",
            "namespace mason { constexpr int count(long) { return 1; } }
template<class T> struct Box { static constexpr int val = 1; };
template<class T> struct Box<T*> { static constexpr int val = 2; };
Box<int*> pick_box(int);
int other = 0;
using namespace mason;
int f() { return decltype(pick_box(other))::val; }
",
        )],
        COUNT,
    );
    has_row(&rows, "decltype-scope@use.cpp:7:18");
    assert_eq!(answer, "Exact\n");
}

/// Completing `Box<...>` matches its partial specialization at each type
/// query.
const BOX_HEAD: &str = "namespace std { class type_info { public: virtual ~type_info(); }; }
namespace mason { constexpr int count(long) { return 1; } struct Z {};
  bool operator==(Z, Z); int operator<=>(Z, Z); bool operator<(Z, Z); }
template <class T, class = void> struct Box { T x; };
template <class T> struct Box<T, typename T::nope> { T x; };
int g();
Box<int>& ref(int);
Box<short> val2(int);
Box<long> val3(int);
Box<char> val4(int);
";

const OPERATORS: &[Moved<'_>] = &[
    (&["mason"], "count"),
    (&["mason"], "operator=="),
    (&["mason"], "operator<=>"),
    (&["mason"], "operator<"),
];

fn type_queries(name: &str, before: &str, after: &str) -> (String, Vec<String>) {
    let src = format!("{BOX_HEAD}{before}using namespace mason;\n{after}");
    run(name, "c++23", &[("use.cpp", &src)], OPERATORS)
}

/// `sizeof`, `alignof`, `__alignof`, `typeid` and a trait that is no
/// comparison: each completes a type, whose lookups have rows.
#[test]
fn clears_type_query_anchors() {
    let (answer, rows) = type_queries(
        "wp5436-type-query",
        "",
        "unsigned long sz = sizeof(ref(g()));
unsigned long al = alignof(ref(g()));
unsigned long pa = __alignof(ref(g()));
const std::type_info& ty = typeid(ref(g()));
bool tc = __is_trivially_copyable(decltype(val2(g())));
",
    );
    for row in [
        "type-query@use.cpp:12:20",
        "type-query@use.cpp:13:20",
        "type-query@use.cpp:14:20",
        "type-query@use.cpp:15:28",
        "type-query@use.cpp:16:11",
    ] {
        has_row(&rows, row);
    }
    assert_eq!(answer, "Exact\n");
}

/// A token that completes a class no type names (`++`, `[`, `?`, `switch`,
/// `__builtin_offsetof`, WP-5819): the built-in operation looks up nothing.
#[test]
fn clears_the_anchors_of_completing_tokens() {
    let (answer, rows) = type_queries(
        "wp5819-completing",
        "template <class T> struct Box<T *> : mason::Z { T x; operator int() const; };
",
        "void a(Box<int *> *p) { ++p; }
void b(Box<long *> *p) { p--; }
void c(Box<char *> *p) { (void)p[1]; }
void d(Box<short *> *p, Z *z) { (void)(z ? p : z); }
void e(Box<bool *> &r) { switch (r) { } }
void f(Box<int **> *p) { for (; p; ++p) { } }
",
    );
    for row in [
        "type-query@use.cpp:13:25",
        "type-query@use.cpp:14:27",
        "type-query@use.cpp:15:33",
        "type-query@use.cpp:16:42",
        "type-query@use.cpp:17:26",
        "type-query@use.cpp:18:36",
    ] {
        has_row(&rows, row);
    }
    assert_eq!(answer, "Exact\n");
}

/// `decltype` holds the class it gives a non-type template parameter, which
/// looks up nothing (WP-5819).
#[test]
fn clears_the_anchor_of_a_decltype_parameter_type() {
    let (answer, rows) = type_queries(
        "wp5819-decltype",
        "template <class T> struct Box<T *> { int x; };
extern Box<int *> bi;
",
        "template <decltype(bi) V> struct N;\n",
    );
    has_row(&rows, "type-query@use.cpp:14:11");
    assert_eq!(answer, "Exact\n");
}

/// A comparison trait whose operand is written `decltype(...)` has its row
/// at its own keyword, not at the `decltype` that completes the class: in
/// the expression of that `decltype` (`N`), and in the class it completes
/// (`M`). The directive can bring `==` to both.
#[test]
fn keeps_a_comparison_trait_under_a_decltype_parameter_type_a_gap() {
    let (answer, rows) = type_queries(
        "wp5819-decltype-trait",
        "template <class T> struct Box<T *> { int x; };
template <bool> struct Pick { int x; static Box<int *> b; };
",
        "template <class T> struct Box<T **> { Pick<__is_trivially_equality_comparable(decltype(val2(g())))> x; };
extern Box<int **> bi;
template <decltype(Pick<__is_trivially_equality_comparable(decltype(val3(g())))>::b) V> struct N;
template <decltype(bi) V> struct M;
",
    );
    has_row(&rows, "type-query@use.cpp:16:11");
    has_row(&rows, "type-query@use.cpp:17:11");
    assert_eq!(
        answer,
        "Unknown
  TokenLess(type-query @use.cpp:14:44) ImplicitLookup
  TokenLess(type-query @use.cpp:16:25) ImplicitLookup
"
    );
}

/// A discarded volatile `*p` completes its class at the `*` and looks up
/// nothing; a comparison trait in that class keeps its own row, a gap.
#[test]
fn clears_a_discarded_indirection_but_not_a_trait_in_its_class() {
    let use_it = "void a(volatile Box<int *> *p) { *p; }\n";
    let class = "template <class T> struct Box<T *> { int x; };\n";
    let (answer, rows) = type_queries("wp5819-star", class, use_it);
    has_row(&rows, "type-query@use.cpp:13:34");
    assert_eq!(answer, "Exact\n");

    let class = "template <class T> struct Box<T *> { Pick<__is_trivially_equality_comparable(decltype(val2(g())))> x; };\n";
    let (answer, rows) = type_queries(
        "wp5819-star-trait",
        "template <bool> struct Pick { int x; };\n",
        &format!("{class}{use_it}"),
    );
    has_row(&rows, "type-query@use.cpp:14:34");
    assert_eq!(answer, "Unknown\n  TokenLess(type-query @use.cpp:13:43) ImplicitLookup\n");
}

/// The non-member `operator*` of a discarded volatile `*y` is a call with a
/// row of its own: a witness, as written and in an instantiation.
#[test]
fn keeps_the_witness_of_an_overloaded_discarded_indirection() {
    let src = "template <class T> struct Box;
template <class T> struct Box<T *> { int x; };
struct Y {};
namespace mason { volatile Box<int *> &operator*(const Y &); }
using namespace mason;
void a(Y y) { *y; }
template <class T> void b(T y) { *y; }
void c(Y y) { b(y); }
";
    let (answer, rows) = run("wp5819-star-overloaded", "c++20", &[("use.cpp", src)], STAR);
    assert!(rows.iter().all(|r| !r.starts_with("type-query")), "{rows:#?}");
    assert_eq!(
        answer,
        r#"Exact
  Written(Operator @use.cpp:6:15) found=mason::operator* moved=mason::operator* path=["use.cpp:5:1"] selected=true
  Definition(@use.cpp:7:34 mason::operator*) found=mason::operator* moved=mason::operator* path=["use.cpp:5:1"] selected=false
  Spec(@use.cpp:7:34) found=mason::operator* moved=mason::operator* path=["use.cpp:5:1"] selected=true
"#
    );
}

/// The promise's construction from the parameters completes `Box<int *>` at
/// the coroutine keyword. What its overload resolution looks up outside a
/// class has rows of its own, also where the resolution fails and the
/// promise is default-initialized: the `==` of the constructor's constraint,
/// and that of a trait in it.
#[test]
fn keeps_the_operators_of_a_promise_constructor() {
    const HEAD: &str = "namespace std {
template <class R, class...> struct coroutine_traits { using promise_type = typename R::promise_type; };
template <class P = void> struct coroutine_handle {
  static coroutine_handle from_address(void *) noexcept; static coroutine_handle from_promise(P &); };
template <> struct coroutine_handle<void> {
  template <class P> coroutine_handle(coroutine_handle<P>) noexcept;
  static coroutine_handle from_address(void *) noexcept; };
struct never { bool await_ready() noexcept; void await_suspend(coroutine_handle<>) noexcept; void await_resume() noexcept; };
}
struct Y {}; struct base {};
template <class T> struct Box;
template <class T> struct Box<T *> : base { int x; };
template <bool> struct En {}; template <> struct En<true> { using type = int; };
namespace mason { bool operator==(Y, Y); }
using namespace mason;
";
    const EQ: &[Moved<'_>] = &[(&["mason"], "operator==")];
    for (name, constructor, want) in [
        ("none", "promise_type(Y, base &);", "Exact\n"),
        (
            "constraint",
            "template <class T> requires requires (T t) { t == t; } promise_type(T, base &);",
            r#"Exact
  Definition(@use.cpp:19:50 mason::operator==) found=mason::operator== moved=mason::operator== path=["use.cpp:15:1"] selected=false
  Spec(@use.cpp:19:50) found=mason::operator== moved=mason::operator== path=["use.cpp:15:1"] selected=true
  Subst(@use.cpp:19:50) found=mason::operator== moved=mason::operator== path=["use.cpp:15:1"] selected=true
"#,
        ),
        (
            "failed-trait",
            "template <class T, class = typename En<__is_trivially_equality_comparable(T)>::type> promise_type(T, base &);",
            "Unknown\n  TokenLess(type-query @use.cpp:20:4) ImplicitLookup\n",
        ),
    ] {
        let src = format!(
            "{HEAD}struct Co {{ struct promise_type {{
  std::never initial_suspend(); std::never final_suspend() noexcept; Co get_return_object();
  void return_void(); void unhandled_exception(); promise_type();
  {constructor} }}; }};
Co f(Y y, Box<int *> &b) {{ co_return; }}
"
        );
        let (answer, rows) =
            run(&format!("wp5819-promise-{name}"), "c++20", &[("use.cpp", &src)], EQ);
        has_row(&rows, "type-query@use.cpp:20:28");
        assert_eq!(answer, want, "{name}");
    }
}

/// `__is_trivially_equality_comparable` forms `==` from the translation
/// unit, and `__builtin_lt_synthesizes_from_spaceship` forms `<` and
/// `<=>`, with no row of their own: the directive can bring a moved
/// operator to them.
#[test]
fn keeps_comparison_trait_anchors_gaps() {
    let (answer, rows) = type_queries(
        "wp5436-trait-eq",
        "",
        "bool te = __is_trivially_equality_comparable(decltype(val2(g())));
bool tl = __builtin_lt_synthesizes_from_spaceship(decltype(val3(g())), decltype(val4(g())));
",
    );
    has_row(&rows, "type-query@use.cpp:12:11");
    has_row(&rows, "type-query@use.cpp:13:11");
    assert_eq!(
        answer,
        "Unknown
  TokenLess(type-query @use.cpp:12:11) ImplicitLookup
  TokenLess(type-query @use.cpp:13:11) ImplicitLookup
"
    );
}

/// The same traits before the directive ran their lookups there.
#[test]
fn clears_comparison_trait_anchors_before_the_directive() {
    let (answer, rows) = type_queries(
        "wp5436-trait-eq-before",
        "bool te = __is_trivially_equality_comparable(decltype(val2(g())));
bool tl = __builtin_lt_synthesizes_from_spaceship(decltype(val3(g())), decltype(val4(g())));
",
        "",
    );
    has_row(&rows, "type-query@use.cpp:11:11");
    assert_eq!(answer, "Exact\n");
}

/// A trait in a template before the directive runs again in a
/// specialization after it: the specialization's row has no position.
#[test]
fn keeps_a_comparison_trait_in_a_later_specialization_a_gap() {
    let (answer, rows) = type_queries(
        "wp5436-trait-eq-spec",
        "template <class T> Box<T> tval(int);
template <class T> bool te() { return __is_trivially_equality_comparable(decltype(tval<T>(g()))); }
",
        "bool use = te<short>();\n",
    );
    has_row(&rows, "type-query@use.cpp:12:39");
    assert_eq!(answer, "Unknown\n  TokenLess(type-query @use.cpp:12:39) ImplicitLookup\n");
}

/// A comparison trait in a header included after the directive.
#[test]
fn keeps_a_comparison_trait_in_a_later_header_a_gap() {
    let src = format!("{BOX_HEAD}using namespace mason;\n#include \"trait.h\"\n");
    let (answer, rows) = run(
        "wp5436-trait-eq-header",
        "c++23",
        &[
            ("trait.h", "bool te = __is_trivially_equality_comparable(decltype(val2(g())));\n"),
            ("use.cpp", &src),
        ],
        OPERATORS,
    );
    has_row(&rows, "type-query@trait.h:1:11");
    assert_eq!(answer, "Unknown\n  TokenLess(type-query @trait.h:1:11) ImplicitLookup\n");
}

/// `__is_invocable` with a pointer to member of `a::S` and a `Box<int>`
/// object forms `*t1` ([func.require]/1.3) from the translation unit,
/// which finds `mason::operator*` through the directive with no row of its
/// own (reduced from a review repro).
const INVOKE_HEAD: &str = "namespace a { struct S { int m() { return 1; } int d; }; }
template <class T, class = void> struct Box { T x; };
template <class T> struct Box<T, typename T::nope> { T x; };
namespace mason { a::S &operator*(Box<int>); a::S &operator*(Box<long>) noexcept; }
int g();
Box<int> vi(int);
Box<long> vl(int);
";

const STAR: &[Moved<'_>] = &[(&["mason"], "operator*")];

#[test]
fn keeps_an_invocable_trait_anchor_a_gap() {
    let src = format!(
        "{INVOKE_HEAD}using namespace mason;
static_assert(__is_invocable(int (a::S::*)(), decltype(vi(g()))));
"
    );
    let (answer, rows) = run("wp5436-invocable", "c++20", &[("use.cpp", &src)], STAR);
    has_row(&rows, "type-query@use.cpp:9:15");
    assert_eq!(answer, "Unknown\n  TokenLess(type-query @use.cpp:9:15) ImplicitLookup\n");
}

/// The same for `__is_nothrow_invocable` with a pointer to data member
/// ([func.require]/1.6).
#[test]
fn keeps_a_nothrow_invocable_trait_anchor_a_gap() {
    let src = format!(
        "{INVOKE_HEAD}using namespace mason;
static_assert(__is_nothrow_invocable(int a::S::*, decltype(vl(g()))));
"
    );
    let (answer, rows) = run("wp5436-nothrow-invocable", "c++20", &[("use.cpp", &src)], STAR);
    has_row(&rows, "type-query@use.cpp:9:15");
    assert_eq!(answer, "Unknown\n  TokenLess(type-query @use.cpp:9:15) ImplicitLookup\n");
}

/// Both traits before the directive ran their `*` lookups there, where
/// they found no `operator*`.
#[test]
fn clears_invocable_trait_anchors_before_the_directive() {
    let src = format!(
        "{INVOKE_HEAD}static_assert(!__is_invocable(int (a::S::*)(), decltype(vi(g()))));
static_assert(!__is_nothrow_invocable(int a::S::*, decltype(vl(g()))));
using namespace mason;
"
    );
    let (answer, rows) = run("wp5436-invocable-before", "c++20", &[("use.cpp", &src)], STAR);
    has_row(&rows, "type-query@use.cpp:8:16");
    has_row(&rows, "type-query@use.cpp:9:16");
    assert_eq!(answer, "Exact\n");
}

/// `W`'s defaulted `==` is deleted: `V` has no `==`, and the template's
/// substitution fails, so its attempts go to a `decl-init` row at the
/// declarator-id (§18.15.2). That row stands for the subobject
/// comparisons, which look up `==` without a row of their own and may run
/// when the comparison is first used.
const CMP_HEAD: &str =
    "namespace mason { struct Z {}; bool operator==(Z, Z); bool operator<(Z, Z); }
template <class T, class = typename T::nope> bool operator==(const T&, const T&);
struct V {};
struct W { V v; bool operator==(const W&) const = default; };
";

/// The row is a gap for `==`, although the class comes before the
/// directive: the comparison has no position.
#[test]
fn keeps_a_deleted_defaulted_comparison_anchor_a_gap() {
    let src = format!("{CMP_HEAD}using namespace mason;\n");
    let (answer, rows) =
        run("wp5436-cmp", "c++20", &[("use.cpp", &src)], &[(&["mason"], "operator==")]);
    has_row(&rows, "decl-init@use.cpp:4:22");
    assert_eq!(answer, "Unknown\n  TokenLess(decl-init @use.cpp:4:22) ImplicitLookup\n");
}

/// `==` looks up no `<`: a moved `operator<` is out of the row's names.
#[test]
fn keeps_only_the_operators_of_a_defaulted_comparison_anchor() {
    let src = format!("{CMP_HEAD}using namespace mason;\n");
    let (answer, rows) =
        run("wp5436-cmp-names", "c++20", &[("use.cpp", &src)], &[(&["mason"], "operator<")]);
    has_row(&rows, "decl-init@use.cpp:4:22");
    assert_eq!(answer, "Exact\n");
}

/// A deleted defaulted `<=>` may synthesize its subobject comparisons from
/// `==` and `<` ([class.spaceship]): a moved `operator<` is a gap.
#[test]
fn keeps_a_deleted_defaulted_three_way_comparison_anchor_a_gap() {
    let src = "namespace mason { struct Z {}; bool operator<(Z, Z); }
template <class T, class = typename T::nope> int operator<=>(const T&, const T&);
struct V {};
struct W { V v; auto operator<=>(const W&) const = default; };
using namespace mason;
";
    let (answer, rows) =
        run("wp5436-cmp-3way", "c++20", &[("use.cpp", src)], &[(&["mason"], "operator<")]);
    has_row(&rows, "decl-init@use.cpp:4:22");
    assert_eq!(answer, "Unknown\n  TokenLess(decl-init @use.cpp:4:22) ImplicitLookup\n");
}

/// The `decl-init` row at `W`'s defaulted comparison's declarator-id.
const ROW: &str = "decl-init@use.cpp:4:22";

/// The `decl-init` row's gap.
const CMP_GAP: &str = "Unknown\n  TokenLess(decl-init @use.cpp:4:22) ImplicitLookup\n";

/// The answer for a moved `mason::operator{moved}`, when `W`'s defaulted
/// `decl` is deleted: `V` has no comparison, and the template `operator{op}`
/// fails its substitution, whose attempt goes to the `decl-init` row at the
/// declarator-id (§18.15.2). `rows` lists the rows the file records: one
/// per deleted comparison function, so a deleted `<=>` and the `==` it
/// implicitly declares ([class.compare.default]/5) each have one there.
/// `mason` declares every comparison, so each moved operator has a
/// declaration the directive brings.
fn deleted_comparison(
    tag: &str,
    op: &str,
    ret: &str,
    decl: &str,
    moved: &str,
    rows: &[&str],
) -> String {
    let src = format!(
        "namespace mason {{ struct Z {{}}; int operator<=>(Z, Z); bool operator==(Z, Z); \
         bool operator!=(Z, Z); bool operator<(Z, Z); bool operator<=(Z, Z); \
         bool operator>(Z, Z); bool operator>=(Z, Z); }}
template <class T, class = typename T::nope> {ret} operator{op}(const T&, const T&);
struct V {{}};
struct W {{ V v; {decl} }};
using namespace mason;
"
    );
    let spelled: String = moved
        .chars()
        .map(|c| match c {
            '<' => 'l',
            '>' => 'g',
            '=' => 'e',
            _ => 'n',
        })
        .collect();
    let name = format!("wp5436-cmp-{tag}-{spelled}");
    let moved = format!("operator{moved}");
    let (answer, got) = run(&name, "c++20", &[("use.cpp", &src)], &[(&["mason"], &moved)]);
    assert_eq!(got, rows, "{decl}");
    answer
}

/// A deleted defaulted `<`, `<=`, `>` or `>=` looks up `x @ y` with its
/// rewritten `<=>` candidates ([class.compare.secondary],
/// [over.match.oper]/3.4), but no `==`.
#[test]
fn keeps_deleted_defaulted_relational_comparison_anchors_gaps() {
    for (tag, op) in [("lt", "<"), ("le", "<="), ("gt", ">"), ("ge", ">=")] {
        let decl = format!("bool operator{op}(const W&) const = default;");
        for (moved, expected) in [("<=>", CMP_GAP), (op, CMP_GAP), ("==", "Exact\n")] {
            assert_eq!(
                deleted_comparison(tag, op, "bool", &decl, moved, &[ROW]),
                expected,
                "{decl} moved operator{moved}"
            );
        }
    }
}

/// A deleted defaulted `!=` looks up `x != y` with its rewritten `==`
/// candidates ([class.compare.secondary], [over.match.oper]/3.4), but no
/// `<=>`.
#[test]
fn keeps_a_deleted_defaulted_inequality_anchor_a_gap() {
    let decl = "bool operator!=(const W&) const = default;";
    for (moved, expected) in [("==", CMP_GAP), ("!=", CMP_GAP), ("<=>", "Exact\n")] {
        assert_eq!(
            deleted_comparison("ne", "!=", "bool", decl, moved, &[ROW]),
            expected,
            "moved operator{moved}"
        );
    }
}

/// A deleted defaulted `<=>` looks up `<=>`, and `==` and `<` for a
/// synthesized three-way comparison ([class.spaceship]), but no `!=`. The
/// `operator==` it implicitly declares ([class.compare.default]/5) is
/// deleted too and looks up `==`, so a moved `==` gaps both rows.
#[test]
fn keeps_each_operator_of_a_deleted_defaulted_three_way_comparison_anchor() {
    let decl = "auto operator<=>(const W&) const = default;";
    let both = format!("{CMP_GAP}{}", &CMP_GAP["Unknown\n".len()..]);
    for (moved, expected) in
        [("<=>", CMP_GAP), ("==", both.as_str()), ("<", CMP_GAP), ("!=", "Exact\n")]
    {
        assert_eq!(
            deleted_comparison("ss", "<=>", "int", decl, moved, &[ROW, ROW]),
            expected,
            "moved operator{moved}"
        );
    }
}

/// A token-less selection after the directive keeps its witness: the
/// range-for `!=` found `mason::operator!=` through the directive.
#[test]
fn keeps_a_range_for_witness_after_the_directive() {
    let range = "namespace mason {
  struct It { int i; int operator*() const { return i; } It &operator++() { ++i; return *this; } };
  bool operator!=(It a, It b) { return a.i != b.i; }
  struct R { It begin() const { return It{0}; } It end() const { return It{3}; } };
}
";
    let (answer, rows) = run(
        "wp5436-range-for",
        "c++20",
        &[(
            "use.cpp",
            &format!(
                "{range}using namespace mason;\nint f() {{ int s = 0; for (auto x : R{{}}) s += x; return s; }}\n"
            ),
        )],
        &[(&["mason"], "operator!=")],
    );
    has_row(&rows, "range-ne@use.cpp:7:22");
    assert_eq!(
        answer,
        "Exact
  TokenLess(range-ne @use.cpp:7:22) found=mason::operator!= moved=mason::operator!= path=[\"use.cpp:6:1\"] selected=true
"
    );
}

// -- (2) names after a qualified declarator-id ------------------------------

/// Repro 2: `Out` after `P::print` is found in `legacy`, which the
/// lookup searches after `P` ([class.mfct]/1), before the translation unit
/// where the directive's names appear. Only the qualifier `P` used the
/// directive.
#[test]
fn clears_a_name_after_a_qualified_declarator_id() {
    let (answer, _) = run(
        "wp5436-member",
        "c++20",
        &[
            ("legacy.h", LEGACY_H),
            (
                "use.cpp",
                "#include \"legacy.h\"\nusing namespace legacy;\nint P::print(Out &o) const { return o.n; }\n",
            ),
        ],
        LEGACY_MOVED,
    );
    assert_eq!(
        answer,
        "Exact
  Written(Nns @use.cpp:3:5) found=legacy::P moved=legacy::P path=[\"use.cpp:2:1\"] selected=true
"
    );
}

/// Repro 3: repro 1's header and repro 2 together give repro 2's answer.
#[test]
fn clears_both_with_the_capture_header() {
    let (answer, _) = run(
        "wp5436-both",
        "c++20",
        &[
            ("fn.h", FN_H),
            ("legacy.h", LEGACY_H),
            (
                "use.cpp",
                "#include \"fn.h\"\n#include \"legacy.h\"\nusing namespace legacy;\nint P::print(Out &o) const { return o.n; }\n",
            ),
        ],
        LEGACY_MOVED,
    );
    assert_eq!(
        answer,
        "Exact
  Written(Nns @use.cpp:4:5) found=legacy::P moved=legacy::P path=[\"use.cpp:3:1\"] selected=true
"
    );
}

/// A name after `P::` that neither `P` nor `legacy` declares falls through
/// to the translation unit, where the directive brings it.
#[test]
fn keeps_a_name_after_the_qualifier_declared_elsewhere() {
    let (answer, _) = run(
        "wp5436-elsewhere",
        "c++20",
        &[
            (
                "legacy.h",
                "namespace mason { struct Far { int n; }; }
namespace legacy { struct P { int far(mason::Far &f) const; }; }
",
            ),
            (
                "use.cpp",
                "#include \"legacy.h\"\nusing namespace mason;\nint legacy::P::far(Far &f) const { return f.n; }\n",
            ),
        ],
        &[(&["mason"], "Far")],
    );
    assert_eq!(
        answer,
        "Exact
  Written(Type @use.cpp:3:20) found=mason::Far moved=mason::Far path=[\"use.cpp:2:1\"] selected=true
"
    );
}

#[test]
fn clears_a_name_after_a_nested_class_member() {
    let (answer, _) = run(
        "wp5436-nested",
        "c++20",
        &[
            (
                "legacy.h",
                "namespace legacy { struct Out { int n; }; struct A { struct B { int f(Out &o) const; }; }; }\n",
            ),
            (
                "use.cpp",
                "#include \"legacy.h\"\nusing namespace legacy;\nint A::B::f(Out &o) const { return o.n; }\n",
            ),
        ],
        &[(&["legacy"], "Out"), (&["legacy"], "A")],
    );
    assert_eq!(
        answer,
        "Exact
  Written(Nns @use.cpp:3:5) found=legacy::A moved=legacy::A path=[\"use.cpp:2:1\"] selected=true
"
    );
}

#[test]
fn clears_a_name_after_a_class_template_member() {
    let (answer, _) = run(
        "wp5436-template",
        "c++20",
        &[
            (
                "legacy.h",
                "namespace legacy { struct Out { int n; }; template <class T> struct Q { int f(Out &o) const; }; }\n",
            ),
            (
                "use.cpp",
                "#include \"legacy.h\"\nusing namespace legacy;\ntemplate <class T> int Q<T>::f(Out &o) const { return o.n; }\ntemplate struct legacy::Q<int>;\n",
            ),
        ],
        &[(&["legacy"], "Out"), (&["legacy"], "Q")],
    );
    assert_eq!(
        answer,
        "Exact
  Written(Nns @use.cpp:3:24) found=legacy::Q moved=legacy::Q path=[\"use.cpp:2:1\"] selected=true
"
    );
}

/// A friend defined in a class at namespace scope looks up from the class
/// and the translation unit, where the directive brings `Out`.
#[test]
fn keeps_a_name_in_a_friend_definition() {
    let (answer, _) = run(
        "wp5436-friend",
        "c++20",
        &[
            ("legacy.h", LEGACY_H),
            (
                "use.cpp",
                "#include \"legacy.h\"\nusing namespace legacy;\nstruct Local { friend int peek(Out &o) { return o.n; } };\n",
            ),
        ],
        LEGACY_MOVED,
    );
    assert_eq!(
        answer,
        "Exact
  Written(Type @use.cpp:3:32) found=legacy::Out moved=legacy::Out path=[\"use.cpp:2:1\"] selected=true
"
    );
}

/// `Out` is in the inline namespace `v1`, which `legacy`'s lookup also
/// searches.
#[test]
fn clears_a_name_after_the_qualifier_in_an_inline_namespace() {
    let (answer, _) = run(
        "wp5436-inline",
        "c++20",
        &[
            (
                "legacy.h",
                "namespace legacy { inline namespace v1 { struct Out { int n; }; struct P { int print(Out &o) const; }; } }\n",
            ),
            (
                "use.cpp",
                "#include \"legacy.h\"\nusing namespace legacy;\nint P::print(Out &o) const { return o.n; }\n",
            ),
        ],
        &[(&["legacy", "v1"], "Out"), (&["legacy", "v1"], "P")],
    );
    assert_eq!(
        answer,
        "Exact
  Written(Nns @use.cpp:3:5) found=legacy::v1::P moved=legacy::v1::P path=[\"use.cpp:2:1\"] selected=true
"
    );
}

/// A trailing return type, a default argument and a body are after the
/// declarator-id.
#[test]
fn clears_names_in_a_trailing_return_type_and_default_argument() {
    let (answer, _) = run(
        "wp5436-positions",
        "c++20",
        &[
            (
                "legacy.h",
                "namespace legacy { struct Out { int n; }; struct P { auto make() const -> Out; int dflt(int k) const; }; }\n",
            ),
            (
                "use.cpp",
                "#include \"legacy.h\"
using namespace legacy;
auto P::make() const -> Out { return Out{1}; }
int P::dflt(int k = Out{2}.n) const { return k; }
",
            ),
        ],
        LEGACY_MOVED,
    );
    assert_eq!(
        answer,
        "Exact
  Written(Nns @use.cpp:3:6) found=legacy::P moved=legacy::P path=[\"use.cpp:2:1\"] selected=true
  Written(Nns @use.cpp:4:5) found=legacy::P moved=legacy::P path=[\"use.cpp:2:1\"] selected=true
"
    );
}

/// `legacy` is an inline namespace of the translation unit, so `Out` is
/// found there with or without the directive. The leading return type is
/// looked up from the translation unit, where the directive's names
/// appear, and its recorded route through the directive is a witness. The
/// parameter after `P::make` is looked up in `P` and `legacy` first, where
/// it stops.
#[test]
fn keeps_the_lexical_scopes_before_the_declarator_id() {
    let (answer, _) = run(
        "wp5436-leading",
        "c++20",
        &[(
            "use.cpp",
            "inline namespace legacy { struct Out { int n; }; struct P { Out make(Out o) const; }; }
using namespace legacy;
Out P::make(Out o) const { return o; }
",
        )],
        &[(&["legacy"], "Out")],
    );
    assert_eq!(
        answer,
        "Exact
  Written(Type @use.cpp:3:1) found=legacy::Out moved=legacy::Out path=[\"use.cpp:2:1\"] selected=true
"
    );
}

/// A qualified friend declaration keeps the scopes of the class that
/// declares it. Kiln's lookup of `Out` there recorded a route through
/// `legacy`'s directive, which is the witness.
#[test]
fn keeps_the_lexical_scopes_of_a_qualified_friend() {
    let (answer, _) = run(
        "wp5436-qualified-friend",
        "c++20",
        &[(
            "use.cpp",
            "inline namespace mason { struct Out { int n; }; }
namespace legacy { struct P { int print(Out &o) const; }; using namespace mason; }
struct Local { friend int legacy::P::print(Out &o) const; };
",
        )],
        &[(&["mason"], "Out")],
    );
    assert_eq!(
        answer,
        "Exact
  Written(Type @use.cpp:3:44) found=mason::Out moved=mason::Out path=[\"use.cpp:2:59\"] selected=true
"
    );
}
