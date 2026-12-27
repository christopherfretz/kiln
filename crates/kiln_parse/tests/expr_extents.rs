//! Written extents of expressions (spec/ast.md §21): every kind of §21.2
//! has the extent of its text, the nodes with nothing written have none,
//! and macro locations map by the rule of `kiln_lex::token_range`.

use std::sync::Arc;

use kiln_ast::dump::written_exprs;
use kiln_ast::expr_extent::WrittenExtents;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::LexOptions;
use kiln_parse::{ConstexprLimits, ExprExtents, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

const SRC: &str = r#"
#define ID(x) x
#define PAREN(x) (x)
#define ONE 1
#define CAT(a, b) a##b
#define PLUS(a, b) a + b
#define ADD1(x) x + 1
namespace n { int v = 0; template <class T> T tv = T(); }
struct S {
  int x = 4;
  int m(int a, int b = 2) { return x + a * b; }
  S(int v) : x(v) {}
  S() = default;
  bool operator==(const S &o) const { return x == o.x; }
  S operator+(const S &o) const { return S(x + o.x); }
  int operator[](int i) const { return i; }
  operator int() const { return x; }
  static int sm() { return 3; }
  int m2() const { return this->x; }
};
unsigned long long operator""_k(unsigned long long v) { return v; }
int f(int a, int b = 3) { return a - b; }
template <class... Ts> int sum(Ts... ts) { return (ts + ... + 0) + sizeof...(Ts); }
template <class T> concept Small = sizeof(T) < 8;
template <class... Ts> int fwd(Ts... ts) { return sum(ts...) + ts...[0]; }
typedef float f2 __attribute__((ext_vector_type(2)));
int user(S s, S t, int *p) {
  int arr[3] = {1, 2, 3};
  const char *str = "ab" "cd";
  int k = f(1) + s.m(arr[1]) + sizeof(int) + static_cast<int>(1.5) + (int)2.5;
  k += -k;
  k++;
  bool ne = s != t;
  S u = s + t;
  int ix = s[k];
  int conv = s;
  k = k ? k : n::v;
  k = ID(k + 1) + PAREN(k) + ONE + CAT(k, );
  int pl = PLUS(k, 2);
  int a1 = ADD1(k * 3);
  auto l = [&] { return k; };
  int *q = new int(3);
  delete q;
  unsigned long long lit = 12_k;
  int tv = n::tv<int>;
  int st = S::sm();
  int pk = (k);
  int hb = __has_builtin(__builtin_expect);
  bool sm = Small<int>;
  int bc = __builtin_bit_cast(int, 1.0f) + __builtin_choose_expr(1, 2, 3) + __builtin_LINE();
  unsigned long rk = __array_rank(int[2][3]) + __is_lvalue_expr(k);
  f2 v2 = {1.0f, 2.0f};
  float vx = v2.x;
  int so = sizeof(k) + sizeof k;
  return k + l() + *q + int(lit) + tv + st + pk + pl + a1 + hb + sm + bc + int(rk) + int(vx) + so + fwd(1, 2) + noexcept(f(1)) + alignof(int) + sum(1, 2);
}
"#;

struct Parsed {
    sm: SourceManager,
    interner: Arc<Interner>,
    tu: kiln_parse::ParsedTu,
}

fn parse() -> Parsed {
    parse_src(SRC)
}

fn parse_src(src: &str) -> Parsed {
    parse_with_errors(src, 0)
}

/// Parses `src`, which has `errors` errors.
fn parse_with_errors(src: &str, errors: u32) -> Parsed {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions::default();
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), errors, "the errors of the source");
    drop(engine);
    Parsed { sm, interner, tu }
}

/// Every expression with an extent, as `(kind, text)`, and the kinds of
/// those without one.
fn extents(p: &Parsed) -> (Vec<(String, String)>, Vec<String>) {
    let x = ExprExtents::new(
        &p.tu.ast,
        &p.sm,
        &p.interner,
        LexOptions::new(ParseOptions::default().std),
    );
    let mut some = Vec::new();
    let mut none = Vec::new();
    for e in written_exprs(&p.tu.ast) {
        let kind = format!("{:?}", p.tu.ast.exprs.get(e).kind());
        if let Some((f, b, end)) = x.written_range(e) {
            assert!(x.written_extent(e).is_some(), "{kind}: a range is an extent");
            let text = &p.sm.text(f)[b as usize..end as usize];
            some.push((kind, text.to_owned()));
        } else {
            assert!(x.written_extent(e).is_none(), "{kind}: an extent is a range");
            none.push(kind);
        }
    }
    (some, none)
}

#[test]
fn inherited_specialization_default_keeps_its_pattern_extent() {
    let p = parse_src(include_str!(
        "../../../tests/conformance/temp.expl.spec/member-template-delayed-defaults-run.cpp"
    ));
    let (some, _) = extents(&p);
    let mut kinds: Vec<_> = some
        .iter()
        .filter(|(_, text)| matches!(text.as_str(), "sizeof" | "sizeof...(Ts)"))
        .map(|(kind, text)| (kind.as_str(), text.as_str()))
        .collect();
    kinds.sort_unstable();
    assert_eq!(kinds, [("ImplicitCastExpr", "sizeof...(Ts)"), ("SizeOfPackExpr", "sizeof...(Ts)")]);
}

#[test]
fn every_kind_has_its_text() {
    let p = parse();
    let (some, none) = extents(&p);
    let has = |kind: &str, text: &str| {
        assert!(
            some.iter().any(|(k, t)| k == kind && t == text),
            "no {kind} `{text}` among {:?}",
            some.iter().filter(|(k, _)| k == kind).collect::<Vec<_>>()
        );
    };
    has("DeclRefExpr", "k");
    has("DeclRefExpr", "n::v");
    has("IntegerLiteral", "1");
    has("StringLiteral", r#""ab" "cd""#);
    has("CallExpr", "f(1)");
    has("CXXMemberCallExpr", "s.m(arr[1])");
    has("ArraySubscriptExpr", "arr[1]");
    has("UnaryExprOrTypeTraitExpr", "sizeof(int)");
    has("UnaryExprOrTypeTraitExpr", "alignof(int)");
    has("UnaryExprOrTypeTraitExpr", "sizeof(k)");
    has("UnaryExprOrTypeTraitExpr", "sizeof k");
    has("CXXStaticCastExpr", "static_cast<int>(1.5)");
    has("CStyleCastExpr", "(int)2.5");
    has("CXXFunctionalCastExpr", "int(lit)");
    has("CompoundAssignOperator", "k += -k");
    has("UnaryOperator", "-k");
    has("UnaryOperator", "k++");
    has("UnaryOperator", "*q");
    has("CXXRewrittenBinaryOperator", "s != t");
    has("CXXOperatorCallExpr", "s + t");
    has("CXXOperatorCallExpr", "s[k]");
    has("ConditionalOperator", "k ? k : n::v");
    has("LambdaExpr", "[&] { return k; }");
    has("CXXOperatorCallExpr", "l()");
    has("CXXNewExpr", "new int(3)");
    has("CXXDeleteExpr", "delete q");
    has("InitListExpr", "{1, 2, 3}");
    has("CXXFoldExpr", "(ts + ... + 0)");
    has("SizeOfPackExpr", "sizeof...(Ts)");
    has("CXXNoexceptExpr", "noexcept(f(1))");
    has("CXXThisExpr", "this");
    has("ParenExpr", "(k)");
    has("PackExpansionExpr", "ts...");
    has("PackIndexingExpr", "ts...[0]");
    has("ConceptSpecializationExpr", "Small<int>");
    has("BuiltinBitCastExpr", "__builtin_bit_cast(int, 1.0f)");
    has("ChooseExpr", "__builtin_choose_expr(1, 2, 3)");
    has("SourceLocExpr", "__builtin_LINE()");
    has("ArrayTypeTraitExpr", "__array_rank(int[2][3])");
    has("ExpressionTraitExpr", "__is_lvalue_expr(k)");
    has("ExtVectorElementExpr", "v2.x");
    // A user-defined literal is a call: the literal token.
    has("CallExpr", "12_k");
    // An implicit conversion function call: the object.
    has("CXXMemberCallExpr", "s");
    // An implicit `this` member access begins at the member's name.
    has("MemberExpr", "x");
    // Macros: an argument maps to its spelling, a whole invocation to
    // itself (also when the body is the argument), a parenthesized body to
    // the invocation.
    has("BinaryOperator", "k * 3");
    has("BinaryOperator", "ID(k + 1)");
    has("BinaryOperator", "ADD1(k * 3)");
    has("ParenExpr", "PAREN(k)");
    has("IntegerLiteral", "ONE");
    has("BinaryOperator", "PLUS(k, 2)");
    // A builtin macro's result is its whole invocation.
    has("IntegerLiteral", "__has_builtin(__builtin_expect)");
    // Nothing written: a default argument, a default member initializer
    // at its use, an implicit `this`.
    assert!(none.iter().any(|k| k == "CXXDefaultArgExpr"));
    assert!(!some.iter().any(|(k, _)| k == "CXXDefaultArgExpr" || k == "CXXDefaultInitExpr"));
    // An implicit capture's initializer is not written; the use is.
    assert!(!some.iter().any(|(k, t)| k == "DeclRefExpr" && t == "&"));
    has("DeclRefExpr", "k");
    // A pasted token's spelling is a scratch buffer: no extent.
    assert!(!some.iter().any(|(_, t)| t.contains("CAT")));
}

/// A `Some` of the tree's own extent is a pair of token starts; the
/// client's view drops exactly the pairs that are no file range.
#[test]
fn client_extents_are_the_mappable_tree_extents() {
    let p = parse();
    let x = ExprExtents::new(
        &p.tu.ast,
        &p.sm,
        &p.interner,
        LexOptions::new(ParseOptions::default().std),
    );
    let tree = WrittenExtents::new(&p.tu.ast);
    let mut dropped = 0;
    for e in written_exprs(&p.tu.ast) {
        match (tree.get(e), x.written_extent(e)) {
            (Some(a), Some(b)) => assert_eq!(a, b),
            (Some(_), None) => dropped += 1,
            (None, Some(_)) => panic!("an extent the tree does not have"),
            (None, None) => {}
        }
    }
    // The pasted `CAT(k, )` and the parts of macro bodies.
    assert!(dropped > 0);
}

#[test]
fn the_dump_has_a_line_per_expression() {
    let p = parse();
    let x = ExprExtents::new(
        &p.tu.ast,
        &p.sm,
        &p.interner,
        LexOptions::new(ParseOptions::default().std),
    );
    let dump = x.dump();
    assert_eq!(dump.lines().count(), written_exprs(&p.tu.ast).len());
    for line in dump.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), 4, "{line}");
        assert_ne!(fields[1], "!", "{line}");
        if fields[3] != "-" {
            let (begin, end): (u32, u32) = (fields[2].parse().unwrap(), fields[3].parse().unwrap());
            assert!(begin < end && fields[1] == "t.cpp", "{line}");
        }
    }
    assert!(dump.contains("CXXDefaultArgExpr\t-\t-\t-\n"));
}

/// Names, destroyed types, designators and parenthesized aggregate
/// initializations whose ends or begins sema records (spec/ast.md
/// §21.3): dependent template-ids end at their `>`, operator names at
/// their last token, a qualifier through an implicit `this` and of a
/// concept-id begins the name, a pseudo-destructor ends at its destroyed
/// type, a designated clause begins at its `.` or `[`, a parenthesized
/// aggregate initialization at its `(` or its cast, and the value of a
/// non-type template argument is the parameter's name.
const NAMES: &str = r"
namespace ns { template <class T> concept C = sizeof(T) > 0; }
struct B { int f; int g() { return 0; } };
struct D : B { int h() { return B::f + B::g(); } };
template <class T> struct X : T {
  template <class U> int f() { return 0; }
  int k() { return this->template f<T>() + T::template v<int>; }
};
struct G { template <int N> int get() { return N; } };
template <class T> struct E : G {
  int g() { return G::get<0>() + get<1>() + this->get<2>(); }
};
struct R {};
bool operator==(R, R) { return true; }
struct Q {
  bool operator==(const Q &) const { return true; }
  template <int N> int operator()() const { return N; }
};
bool eq(Q a, Q b, R c) { return operator==(c, c) || a.operator==(b); }
int call(Q q) { return q.operator()<1>(); }
template <class T> bool teq(T a, T b) { return operator==(a, b); }
template <class T> int tcall(T q) { return q.template operator()<1>(); }
template <class T> requires ns::C<T> void cc(T) {}
template <class T> void pd(T *p, T x) { p->~T(); x.~decltype(x)(); }
void pd2(int *p) { typedef int I; p->~I(); }
struct A { int a, b; };
template <class T> T des() { return T{.a = 1, [0] = 2}; }
template <class T> T old() { return T{a: 1}; }
struct M { A m; M() : m(1, 2) {} };
A *pn() { return new A(1, 2); }
int pl() {
  A s(1, 2);
  int arr[2](1, 2);
  auto r = static_cast<int[3]>(42);
  A x = static_cast<A>(1);
  A y = A(1, 2);
  A z = (A)3;
  A w = A(5);
  return s.a + arr[0] + r[0] + x.a + y.b + z.a + w.a;
}
template <int N> struct V { int x{N}; };
V<3> v3{};
";

#[test]
fn recorded_ends_and_begins_have_their_text() {
    let p = parse_src(NAMES);
    let (some, none) = extents(&p);
    let has = |kind: &str, text: &str| {
        assert!(
            some.iter().any(|(k, t)| k == kind && t == text),
            "no {kind} `{text}` among {:?}",
            some.iter().filter(|(k, _)| k == kind).collect::<Vec<_>>()
        );
    };
    // WP-2350: a dependent template-id's `>`, an operator name's end.
    has("CXXDependentScopeMemberExpr", "this->template f<T>");
    has("DependentScopeDeclRefExpr", "T::template v<int>");
    has("DeclRefExpr", "operator==");
    has("MemberExpr", "a.operator==");
    has("MemberExpr", "q.operator()<1>");
    has("UnresolvedLookupExpr", "operator==");
    has("CXXDependentScopeMemberExpr", "q.template operator()<1>");
    // A template-id through an implicit (dependent) `this`.
    has("CXXDependentScopeMemberExpr", "G::get<0>");
    has("CXXDependentScopeMemberExpr", "get<1>");
    has("CXXDependentScopeMemberExpr", "this->get<2>");
    // WP-2351: a qualifier through an implicit `this`, of a concept-id.
    has("MemberExpr", "B::f");
    has("MemberExpr", "B::g");
    has("ConceptSpecializationExpr", "ns::C<T>");
    // WP-2352: a destroyed type's end, a designator, the parentheses.
    has("CXXPseudoDestructorExpr", "p->~T");
    has("CXXPseudoDestructorExpr", "x.~decltype(x)");
    has("CXXPseudoDestructorExpr", "p->~I");
    has("DesignatedInitExpr", ".a = 1");
    has("DesignatedInitExpr", "[0] = 2");
    has("DesignatedInitExpr", "a: 1");
    has("CXXParenListInitExpr", "(1, 2)");
    has("CXXParenListInitExpr", "static_cast<int[3]>(42)");
    has("CXXParenListInitExpr", "static_cast<A>(1)");
    has("CXXParenListInitExpr", "(A)3");
    // A functional cast of one operand begins it at the type, as clang.
    has("CXXParenListInitExpr", "A(5)");
    // WP-2353: the argument's value at the parameter's name.
    has("SubstNonTypeTemplateParmExpr", "N");
    for k in [
        "CXXPseudoDestructorExpr",
        "DesignatedInitExpr",
        "CXXParenListInitExpr",
        "SubstNonTypeTemplateParmExpr",
    ] {
        assert!(!none.iter().any(|n| n == k), "a {k} without an extent");
    }
    let parens = some.iter().filter(|(k, _)| k == "CXXParenListInitExpr").count();
    // `m(1, 2)`, `new A(1, 2)`, `s(1, 2)`, `arr[2](1, 2)`, `A(1, 2)` and
    // the four casts.
    assert_eq!(parens, 9, "{some:?}");
}

/// The five shapes WP-2350 left without a begin or an end (WP-2460..
/// WP-2464): an implicit `this->operator T*`, a member named by a
/// dependent using-declarator, `&B::f` of an overloaded member and a
/// static member template's specialization through an implicit `this`, an
/// array `new`'s parenthesized aggregate initialization, and
/// `&this->sf<int>`.
const LEFT: &str = r"
template <class T> struct C {
  operator T*() const;
  T* g() const { return operator T*(); }
};
template <class T> struct U : T {
  using T::f;
  int h() { return f(); }
};
struct B {
  int f();
  int f(int);
  template <int N> static int s(int);
  template <int N> int s(long);
};
struct D : B {
  int h() { int (B::*q)() = &B::f; return s<0>(0) + B::s<1>(0) + (this->*q)(); }
};
struct S { template <class V> static int sf(); };
template <class T> struct X : S { auto g() { return &this->sf<int>; } };
struct Y : S { auto g() { return &this->sf<int>; } };
struct R { int v; };
int *pn() { return new int[2](1, 2); }
int *pu() { return new int[](1, 2, 3); }
R (*pr())[2] { return new R[2][2]({R(4)}); }
";

#[test]
fn the_left_shapes_have_their_text() {
    let p = parse_src(LEFT);
    let (some, _) = extents(&p);
    let count =
        |kind: &str, text: &str| some.iter().filter(|(k, t)| k == kind && t == text).count();
    let has = |kind: &str, text: &str| {
        assert!(
            count(kind, text) > 0,
            "no {kind} `{text}` among {:?}",
            some.iter().filter(|(k, _)| k == kind).collect::<Vec<_>>()
        );
    };
    // WP-2460: the conversion-type-id's last token ends the name.
    has("CXXDependentScopeMemberExpr", "operator T*");
    has("CallExpr", "operator T*()");
    // WP-2461: the written name begins it.
    has("CXXDependentScopeMemberExpr", "f");
    has("CallExpr", "f()");
    // WP-2462: the qualifier begins the reference, `&` the address-of.
    has("DeclRefExpr", "B::f");
    has("UnaryOperator", "&B::f");
    has("DeclRefExpr", "s<0>");
    has("DeclRefExpr", "B::s<1>");
    // WP-2463: an array `new`'s list begins at its `(`.
    has("CXXParenListInitExpr", "(1, 2)");
    has("CXXParenListInitExpr", "(1, 2, 3)");
    has("CXXParenListInitExpr", "({R(4)})");
    // WP-2464: `this` begins the access, the `>` ends it.
    assert_eq!(count("MemberExpr", "this->sf<int>"), 2, "{some:?}");
    assert_eq!(count("UnaryOperator", "&this->sf<int>"), 2, "{some:?}");
}

/// Template-ids closed by the first `>` of a `>>`, a `>=` or a `>>=`
/// ([temp.names]/4), and by a `>>` then a `>` (`>>>`).
const SPLITS: &str = r"
template <class T> struct W { static const int v = 1; };
template <class T> int tv = 0;
void f() {
  int a = tv<W<int>>;
  tv<int>= 5;
  tv<W<int>>= 6;
  int c = tv<W<W<int>>>;
}
";

/// The parse of `src`, whatever it diagnoses (kiln accepts a `>=` or a
/// `>>=` closing a template argument list, where clang asks for a space
/// and recovers by the same split).
fn parse_any(src: &str) -> Parsed {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions::default();
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    drop(engine);
    Parsed { sm, interner, tu }
}

/// WP-2542 (spec/ast.md §21.2, spec/lex.md "End of a token"): the AST
/// carries the split `>` locations, so the public token-end query and
/// the client's extents end a template-id at its own `>`.
#[test]
fn a_split_greater_ends_at_its_own_character() {
    let p = parse_any(SPLITS);
    let opts = LexOptions::new(ParseOptions::default().std);
    let splits = &p.tu.ast.split_greaters;
    // Every split location is a `>` that began or continued a longer token.
    let first = *splits.iter().next().expect("split locations");
    let text = p.sm.text(p.sm.offset_of(first).expect("a file location").0);
    for &l in splits {
        let (_, off) = p.sm.offset_of(l).expect("a file location");
        assert_eq!(&text[off as usize..=off as usize], ">");
        let end = kiln_lex::token_end_split(&p.sm, &p.interner, l, opts, splits).unwrap();
        assert_eq!(end, l.with_offset(1));
        // The split-unaware query measures the whole lexed token.
        let whole = kiln_lex::token_end(&p.sm, &p.interner, l, opts).unwrap();
        let (_, we) = p.sm.offset_of(whole).unwrap();
        assert!(we > off + 1 || text.as_bytes()[off as usize - 1] == b'>', "at {off}");
    }
    // `>>` (both halves), `>=`, `>>=` (the `>` and the `>` of the `>=`
    // rest), `>>` + `>` (the `>>` halves).
    let at = |needle: &str, k: usize| -> u32 {
        let base = text.find(needle).expect(needle) + k;
        u32::try_from(base).unwrap()
    };
    let split_offs: std::collections::BTreeSet<u32> =
        splits.iter().map(|&l| p.sm.offset_of(l).unwrap().1).collect();
    for (needle, k) in [
        ("tv<W<int>>;", 8),
        ("tv<W<int>>;", 9),
        ("tv<int>=", 6),
        ("tv<W<int>>=", 8),
        ("tv<W<int>>=", 9),
        ("tv<W<W<int>>>", 10),
        ("tv<W<W<int>>>", 11),
    ] {
        assert!(split_offs.contains(&at(needle, k)), "{needle} +{k}: {split_offs:?}");
    }
    let (some, _) = extents(&p);
    let refs: Vec<&str> =
        some.iter().filter(|(k, _)| k == "DeclRefExpr").map(|(_, t)| t.as_str()).collect();
    for t in ["tv<W<int>>", "tv<int>", "tv<W<W<int>>>"] {
        assert!(refs.contains(&t), "no DeclRefExpr `{t}` among {refs:?}");
    }
    assert!(!refs.iter().any(|t| t.ends_with('=')), "{refs:?}");
}

/// WP-2543 (spec/ast.md §19): a user-defined literal's call and the
/// expression it begins start at the literal token, as clang's
/// `UserDefinedLiteral`; the callee stays at the ud-suffix.
const UDLS: &str = r#"
unsigned long long operator""_k(unsigned long long v) { return v; }
long double operator""_f(long double v) { return v; }
int operator""_s(const char *, unsigned long) { return 1; }
int operator""_c(char) { return 2; }
template <char...> int operator""_t() { return 3; }
int operator""_r(const char *) { return 4; }
auto a = 12_k + 1;
auto b = 1.5_f + 1;
auto c = "ab"_s + 1;
auto d = "a" "b"_s + 1;
auto e = 'x'_c + 1;
auto g = 42_t + 1;
auto h = 7_r + 1;
"#;

#[test]
fn a_user_defined_literal_begins_at_its_token() {
    let p = parse_src(UDLS);
    let ast = &p.tu.ast;
    let lc = |l: kiln_source::Loc| {
        let x = p.sm.line_col(l).expect("a file location");
        (x.line, x.col)
    };
    let mut calls = Vec::new();
    let mut binops = Vec::new();
    for e in written_exprs(ast) {
        match ast.exprs.get(e).kind() {
            kiln_ast::expr::ExprKind::CallExpr => {
                assert!(ast.is_udl_call(e));
                let callee = ast.exprs.callee(e);
                calls.push((lc(ast.begin_loc(e)), lc(ast.end_loc(e)), lc(ast.begin_loc(callee))));
            }
            kiln_ast::expr::ExprKind::BinaryOperator => binops.push(lc(ast.begin_loc(e))),
            _ => {}
        }
    }
    // (begin, end, callee) per line; the callee at the suffix (clang 19
    // and 22 alike), a concatenated string's end at its last piece.
    let want = [
        ((8, 10), (8, 10), (8, 12)),
        ((9, 10), (9, 10), (9, 13)),
        ((10, 10), (10, 10), (10, 14)),
        ((11, 10), (11, 14), (11, 17)),
        ((12, 10), (12, 10), (12, 13)),
        ((13, 10), (13, 10), (13, 12)),
        ((14, 10), (14, 10), (14, 11)),
    ];
    assert_eq!(calls, want);
    assert_eq!(binops, (8..=14).map(|l| (l, 10)).collect::<Vec<_>>());
}

/// WP-2544 (spec/pp.md "`#embed`"): an `#embed`'s bytes are spelled in a
/// scratch buffer behind one `Embed` expansion entry whose expansion is
/// the directive's `#`, so every byte leads back to the directive (clang
/// gives each byte the `#`'s location): the whole run is the `#`, one
/// byte of it has no file range of its own.
#[test]
fn embed_bytes_lead_back_to_their_directive() {
    let src = "int a[] = {\n#embed \"d.bin\"\n};\nint b[] = {\n  #  embed \"d.bin\" limit(1)\n};\n";
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions::default();
    let mut ppo = kiln_pp::PpOptions::new(opts.std);
    ppo.parser_pragmas = true;
    let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &interner, ppo);
    pp.set_include_resolver(Box::new(
        kiln_pp::MemoryResolver::new().with_resource("d.bin", b"\x01\x02\x03"),
    ));
    pp.enter_main_file(file);
    let target = Target::for_arch(Arch::X86_64);
    let (tu, pp) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        target,
        &opts,
        ConstexprLimits::default(),
    );
    drop(pp);
    assert_eq!(engine.error_count(), 0);
    drop(engine);
    let p = Parsed { sm, interner, tu };
    let hashes = [src.find('#').unwrap(), src.rfind('#').unwrap()];
    // One entry per directive, a root, over the `#`.
    let entries: Vec<_> = p.sm.expansion_entries(0).collect();
    let embeds: Vec<_> =
        entries.iter().filter(|e| e.info.kind == kiln_source::ExpansionKind::Embed).collect();
    assert_eq!(embeds.len(), 2);
    for (e, &h) in embeds.iter().zip(&hashes) {
        assert_eq!(e.parent, None);
        let (f, lo) = p.sm.offset_of(e.info.expansion.lo).unwrap();
        let (_, hi) = p.sm.offset_of(e.info.expansion.hi).unwrap();
        assert_eq!((f, lo as usize, hi as usize), (file, h, h + 1));
    }
    // Every byte's literal is in an `Embed` entry: the bytes of the first
    // directive, then the one of the second.
    let ast = &p.tu.ast;
    let lits: Vec<_> = written_exprs(ast)
        .into_iter()
        .filter(|&e| ast.exprs.get(e).kind() == kiln_ast::expr::ExprKind::IntegerLiteral)
        .collect();
    assert_eq!(lits.len(), 4);
    for &e in &lits {
        let x = p.sm.expansion_info(ast.exprs.get(e).loc()).expect("a macro location");
        assert_eq!(x.kind, kiln_source::ExpansionKind::Embed);
    }
    let lexo = LexOptions::new(opts.std);
    let range = |a: kiln_source::Loc, b: kiln_source::Loc| {
        kiln_lex::token_range(&p.sm, &p.interner, a, b, lexo)
            .map(|(f, lo, hi)| (f, lo as usize, hi as usize))
    };
    let loc = |e| ast.exprs.get(e).loc();
    // The whole run of the first embed: its `#`; one byte alone: none.
    assert_eq!(range(loc(lits[0]), loc(lits[2])), Some((file, hashes[0], hashes[0] + 1)));
    assert_eq!(range(loc(lits[1]), loc(lits[1])), None);
    // A one-byte resource is the whole run.
    assert_eq!(range(loc(lits[3]), loc(lits[3])), Some((file, hashes[1], hashes[1] + 1)));
    // The braced lists keep their written text.
    let (some, _) = extents(&p);
    assert!(some.iter().any(|(k, t)| k == "InitListExpr" && t == "{\n#embed \"d.bin\"\n}"));
}

/// WP-2722..WP-2724: a qualified name rebuilt from an overload set of
/// static and non-static members, a single-element braced list argument,
/// and a member access naming a member variable template's
/// specialization.
const LISTS: &str = r"
struct Q {
  static int f(const Q&, int);
  int f(int) const;
  template <class T> static int t(const Q&, T);
  template <class T> int t(T) const;
  int g() const { return Q::f(*this, 1) + Q::f(2) + Q::t<int>(*this, 3) + Q::t<int>(4); }
};
struct O { bool a = false; long b = 0; };
int f(const O&);
int g(O);
int use(O x) { O v{x}; return f({x}) + g({x}) + v.a; }
struct N { N(int); int a; };
int nuse() { N n{2}; return n.a; }
struct V { template <int N> static constexpr int twice = 2 * N; };
int k(int);
int vuse(V d, V* p) { return k(d.twice<7>) + k(p->twice<2>); }
";

/// Every expression's `(kind, client extent text, Ast::begin_loc..end_loc
/// text)` of `src` parsed with the written-reference table `on` or off.
fn both_views(src: &str, on: bool) -> Vec<(String, Option<String>, Option<String>)> {
    views(src, &ParseOptions { written_refs: on, ..ParseOptions::default() })
}

/// [`both_views`] with any options.
fn views(src: &str, opts: &ParseOptions) -> Vec<(String, Option<String>, Option<String>)> {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source has errors");
    drop(engine);
    let lexo = LexOptions::new(opts.std);
    let x = ExprExtents::new(&tu.ast, &sm, &interner, lexo);
    let text = |f, b: u32, e: u32| sm.text(f)[b as usize..e as usize].to_owned();
    written_exprs(&tu.ast)
        .into_iter()
        .map(|e| {
            let kind = format!("{:?}", tu.ast.exprs.get(e).kind());
            let client = x.written_range(e).map(|(f, b, end)| text(f, b, end));
            let (b, end) = (tu.ast.begin_loc(e), tu.ast.end_loc(e));
            let ast = kiln_lex::token_range(&sm, &interner, b, end, lexo)
                .map(|(f, lo, hi)| text(f, lo, hi));
            (kind, client, ast)
        })
        .collect()
}

#[test]
fn rebuilt_names_lists_and_member_variable_templates_have_their_text() {
    for on in [false, true] {
        let v = both_views(LISTS, on);
        let has = |kind: &str, text: &str| {
            assert!(
                v.iter().any(|(k, c, a)| k == kind
                    && c.as_deref() == Some(text)
                    && a.as_deref() == Some(text)),
                "written refs {on}: no {kind} `{text}` among {:?}",
                v.iter().filter(|(k, _, _)| k == kind).collect::<Vec<_>>()
            );
        };
        // WP-2722: the qualifier begins the name the call resolves to.
        has("DeclRefExpr", "Q::f");
        has("CallExpr", "Q::f(*this, 1)");
        has("MemberExpr", "Q::f");
        has("CXXMemberCallExpr", "Q::f(2)");
        has("DeclRefExpr", "Q::t<int>");
        has("MemberExpr", "Q::t<int>");
        // WP-2723: a copy from a list's single element is the list's
        // construction, braces included; a direct-list-initialized
        // variable's begins at its name.
        has("CXXConstructExpr", "{x}");
        has("CXXConstructExpr", "v{x}");
        has("CXXConstructExpr", "n{2}");
        // WP-2724: the `>` ends the access.
        has("MemberExpr", "d.twice<7>");
        has("MemberExpr", "p->twice<2>");
    }
}

/// WP-5987: a written `Y{y}` of a non-aggregate class is a
/// `CXXTemporaryObjectExpr` from its type to its `}` at both levels, in a
/// template, in its instantiation and outside; only a list without a type
/// (`Y v{y}`, `return {y}`) is a `CXXConstructExpr`. An aggregate's
/// `A{a}` keeps the functional cast around the copy.
#[test]
fn a_braced_temporary_of_its_own_class_is_a_temporary_object() {
    let src = r"
struct Y { Y(); Y(int); };
struct A { int a; };
void take(const Y&);
Y f(Y y) { take(Y{y}); Y v{y}; return {y}; }
template <class T> void g(T, Y z) { take(Y{z}); }
template void g(int, Y);
A h(A a) { return A{a}; }
";
    for clang_compat in [19, 22] {
        for written_refs in [false, true] {
            let opts = ParseOptions { clang_compat, written_refs, ..ParseOptions::default() };
            let v = views(src, &opts);
            let kinds = |text: &str| -> Vec<&str> {
                let whole = |e: &Option<String>| e.as_deref() == Some(text);
                let mut k: Vec<&str> = v
                    .iter()
                    .filter(|(k, c, a)| k.starts_with("CXX") && whole(c) && whole(a))
                    .map(|(k, ..)| k.as_str())
                    .collect();
                k.sort_unstable();
                k.dedup();
                k
            };
            let at = format!("level {clang_compat}, written refs {written_refs}");
            assert_eq!(kinds("Y{y}"), ["CXXTemporaryObjectExpr"], "{at}");
            assert_eq!(kinds("Y{z}"), ["CXXTemporaryObjectExpr"], "{at}");
            assert_eq!(kinds("v{y}"), ["CXXConstructExpr"], "{at}");
            assert_eq!(kinds("{y}"), ["CXXConstructExpr"], "{at}");
            assert_eq!(kinds("A{a}"), ["CXXConstructExpr", "CXXFunctionalCastExpr"], "{at}");
        }
    }
}

/// The classes of the WP-6087 tests: `C` has constructors, `G` is an
/// aggregate, `B` a template whose argument ends in `>>`.
const TEMPORARIES: &str = r"
#define RB }
#define GG >>
#define ID(...) __VA_ARGS__
using size_t = decltype(sizeof 0);
inline void *operator new(size_t, void *p) noexcept { return p; }
struct C {
  C(); C(int); C(const C &); ~C();
  int n;
  C m() const; bool operator!() const; C operator+(const C &) const;
};
struct G { int n; C c; };
template <int I> struct Id {};
template <class T> struct B { B(); B(int); int n; };
struct Any { template <class T> Any(T &&); };
int f(Any); int f(int, Any);
bool k; C c; void *p;
";

/// Every `x` put for `@` in `places` is an expression with exactly that
/// text, at both levels: in a function and in a template's pattern, which
/// its instantiation shares or repeats.
fn whole_text_in(places: &[&str], x: &str, std: kiln_lex::Std, at: &str) {
    use std::fmt::Write;
    let missing = |places: &[&str], clang_compat: u32| {
        let mut src = TEMPORARIES.to_owned();
        for (i, place) in places.iter().enumerate() {
            let body = place.replace('@', x);
            let _ = write!(
                src,
                "auto plain{i}() {{ {body} }}\n\
                 template <class T> auto tmpl{i}(T) {{ {body} }}\n\
                 template auto tmpl{i}(int);\n"
            );
        }
        let opts = ParseOptions { clang_compat, std, ..ParseOptions::default() };
        let found: Vec<String> =
            views(&src, &opts).into_iter().filter_map(|(_, client, _)| client).collect();
        let want: usize = places.iter().map(|p| 2 * p.matches('@').count()).sum();
        let whole = found.iter().filter(|t| *t == x).count();
        let cut = x.strip_suffix(">>").map(|t| format!("{t}>"));
        whole < want || cut.is_some_and(|c| found.contains(&c))
    };
    for clang_compat in [19, 22] {
        if missing(places, clang_compat) {
            let bad: Vec<_> = places.iter().filter(|p| missing(&[**p], clang_compat)).collect();
            panic!("{at} level {clang_compat}: `{x}` is no expression's text in {bad:?}");
        }
    }
}

/// WP-6087: a `new` without an initializer ends at the last token of its
/// type, also when that is the second `>` of a split `>>`.
#[test]
fn a_new_expression_without_initializer_ends_at_its_types_last_token() {
    let news = [
        "new B<Id<21>>",
        "new B<Id<21> >",
        "new B<B<Id<21>>>",
        "new B<B<B<Id<21>>>>",
        "new (p) B<Id<21>>",
        "::new B<Id<21>>",
        "new B<Id<21>>*",
        "new B<Id<21>>[3]",
        "new const B<Id<21>>",
        "new (B<Id<21>>)",
        "new B<Id<21>>()",
        "new B<Id<21>>{}",
        "new C",
    ];
    let places = [
        "f(@);",
        "f(1, @);",
        "auto v = @; (void)v;",
        "return @;",
        "(void)@;",
        "static_cast<void>(@);",
        "(void)(k ? @ : @);",
        "throw @;",
        "(void)(1, @);",
        "(void)!@;",
        "(void)(@ > (@));",
        "(void)(@ >= (@));",
        "delete @;",
    ];
    for x in news {
        whole_text_in(&places, x, kiln_lex::Std::Cxx20, "C++20");
        if !x.ends_with('*') {
            whole_text_in(&["(void)(@)->n;"], x, kiln_lex::Std::Cxx20, "C++20");
        }
    }
}

/// WP-6087: `T{y}` with a prvalue `y` of the class is a node from `T` to
/// its `}`, though `y` initializes the object itself.
#[test]
fn a_braced_prvalue_of_the_class_has_its_own_node() {
    let lists = [
        "C{C{}}",
        "C{(C{})}",
        "C{((C{}))}",
        "C{C{C{}}}",
        "C{C{C{(C{C{}})}}}",
        "C{C{},}",
        "C{C{1}}",
        "C{C(1)}",
        "C{C()}",
        "C{k ? C{} : C{}}",
        "C{c + c}",
        "C{c.m()}",
        "C{static_cast<C>(c)}",
        "C<%C<%%>%>",
        "C{C{} RB",
        "B<Id<21>>{B<Id<21>>{}}",
        "B<Id<21>>{(B<Id<21>>())}",
        "G{G{}}",
        "G{(G{})}",
        "C((C{}))",
        "C{c}",
        "C{}",
    ];
    let places = [
        "f(@);",
        "f(1, @);",
        "auto v = @; (void)v;",
        "const auto &v = @; (void)v;",
        "return @;",
        "(void)@;",
        "static_cast<void>(@);",
        "(void)(k ? @ : @);",
        "throw @;",
        "(void)(1, @);",
        "(void)(@, 1);",
        "(void)@.n;",
        "(void)sizeof(@);",
    ];
    for x in lists {
        for (std, at) in [(kiln_lex::Std::Cxx17, "C++17"), (kiln_lex::Std::Cxx20, "C++20")] {
            whole_text_in(&places, x, std, at);
        }
        if x.starts_with('C') {
            let operands = ["(void)!@;", "(void)(@ + @);", "(void)@.m();"];
            whole_text_in(&operands, x, kiln_lex::Std::Cxx20, "C++20");
        }
    }
}

/// A name after a `decltype(...)::` or splice specifier
/// ([dcl.type.decltype], [expr.prim.id.qual]/1, [temp.names]/3).
const SPECIFIERS: &str = r"
struct S {
  static int m;
  static int f() { return 1; }
  struct N { static int k; };
};
template <class T> struct X { static int v; };
template <class T> int X<T>::v = 0;
S s;
int y = decltype(s)::m;
int z = decltype(s)::N::k;
int (*pf)() = &decltype(s)::f;
int c = decltype(s)::f();
template <class T> int g(T t) { return decltype(t)::m; }
int u = g(s);
int a = [:^^S:]::m;
int b = template [:^^X:]<int>::v;
";

/// WP-2828 (spec/ast.md §21.1): the specifier begins the qualified name,
/// as clang's `getBeginLoc` (19 and 22) begins `decltype(s)::m` at the
/// `decltype`; a splice's begins at its `[:`, or at the `template` of a
/// splice-specialization-specifier.
#[test]
fn a_specifier_begins_the_name_it_qualifies() {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", SPECIFIERS.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { reflection: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source has errors");
    drop(engine);
    let p = Parsed { sm, interner, tu };
    let (some, _) = extents(&p);
    let has = |kind: &str, text: &str| {
        assert!(
            some.iter().any(|(k, t)| k == kind && t == text),
            "no {kind} `{text}` among {:?}",
            some.iter().filter(|(k, _)| k == kind).collect::<Vec<_>>()
        );
    };
    has("DeclRefExpr", "decltype(s)::m");
    has("DeclRefExpr", "decltype(s)::N::k");
    has("DeclRefExpr", "decltype(s)::f");
    has("UnaryOperator", "&decltype(s)::f");
    has("CallExpr", "decltype(s)::f()");
    has("DependentScopeDeclRefExpr", "decltype(t)::m");
    has("DeclRefExpr", "[:^^S:]::m");
    has("DeclRefExpr", "template [:^^X:]<int>::v");
}

/// WP-3691 (spec/ast.md §21.1): a call to an explicit-object member function
/// written with member syntax (`s.f(2)`, `(*p).f(2)`, `p->f(2)`, `this->f(2)`,
/// instantiated `t.f(2)`) begins at the object argument, while an implicit-
/// object call (`f(2)`) begins at `f`, a non-member call (`(&S::f)(s, 2)`)
/// begins at its callee, and an explicit-object `operator()` (`s(2)`) already
/// begins at `s`.
#[test]
fn explicit_object_member_calls_begin_at_the_object() {
    let src = r"
struct S {
  int f(this S, int);
  int operator()(this S, int);
  int m() { return f(2) + this->f(2); }
};
int g(S s, S *p) {
  return s.f(2) + (*p).f(2) + p->f(2) + (&S::f)(s, 2) + s(2);
}
template <class T> int tmpl(T t) { return t.f(2); }
int h(S s) { return tmpl(s); }
";
    let parsed = parse_src(src);
    let (some, _) = extents(&parsed);
    let has = |kind: &str, text: &str| {
        assert!(
            some.iter().any(|(k, t)| k == kind && t == text),
            "no {kind} `{text}` among {:?}",
            some.iter().filter(|(k, _)| k == kind).collect::<Vec<_>>()
        );
    };
    has("CallExpr", "s.f(2)");
    has("CallExpr", "(*p).f(2)");
    has("CallExpr", "p->f(2)");
    has("CallExpr", "this->f(2)");
    has("CallExpr", "f(2)");
    has("CallExpr", "(&S::f)(s, 2)");
    has("CXXOperatorCallExpr", "s(2)");
    // Also verify the instantiated `t.f(2)` inside `tmpl<S>` (not walked by
    // `written_exprs`, which visits patterns only).
    let expr_extents = ExprExtents::new(
        &parsed.tu.ast,
        &parsed.sm,
        &parsed.interner,
        LexOptions::new(ParseOptions::default().std),
    );
    let inst_calls: Vec<String> = (1..=parsed.tu.ast.exprs.len())
        .map(|idx| kiln_ast::ExprId::new(u32::try_from(idx).unwrap()))
        .filter(|&expr| parsed.tu.ast.exprs.get(expr).kind() == kiln_ast::expr::ExprKind::CallExpr)
        .filter_map(|expr| {
            let (file, begin, end) = expr_extents.written_range(expr)?;
            let text = &parsed.sm.text(file)[begin as usize..end as usize];
            (text == "t.f(2)").then(|| text.to_owned())
        })
        .collect();
    // Pattern `t.f(2)` + instantiated `tmpl<S>` `t.f(2)` = 2 CallExprs.
    assert_eq!(
        inst_calls.len(),
        2,
        "expected both pattern and instantiated t.f(2): {inst_calls:?}"
    );
    // `Ast::begin_loc` agrees with `WrittenExtents::get` on every member-syntax
    // explicit-object call.
    let written = WrittenExtents::new(&parsed.tu.ast);
    let mut member_syntax = 0usize;
    for idx in 1..=parsed.tu.ast.exprs.len() {
        let expr = kiln_ast::ExprId::new(u32::try_from(idx).unwrap());
        let node = parsed.tu.ast.exprs.get(expr);
        if node.kind() == kiln_ast::expr::ExprKind::CallExpr
            && node.has(kiln_ast::expr::ExprFlags::MEMBER_SYNTAX)
        {
            member_syntax += 1;
            let (first, _) = written.get(expr).expect("member-syntax call has a written extent");
            assert_eq!(parsed.tu.ast.begin_loc(expr), first);
        }
    }
    // `f(2)`, `this->f(2)`, `s.f(2)`, `(*p).f(2)`, `p->f(2)`, and instantiated `t.f(2)`.
    assert_eq!(member_syntax, 6);
}

/// WP-3704 (spec/ast.md §21): written extents of instantiated expressions
/// across a function template and a class template member, each instantiated
/// three ways (sharing non-dependent nodes, rebuilding with the same kind,
/// and rebuilding with a different kind).
const INSTANTIATED: &str = r"
namespace n {
  int f(int x) { return x + 1; }
  int v = 10;
  template <class U> int gt(U u) { return int(u); }
  template <class U> constexpr int nv = int(sizeof(U));
  template <class U> concept Small = sizeof(U) <= 16;
}

template <class U> int g(U u) { return int(u); }

int h() { return 0; }
int h(int a) { return a; }
int h(int a, int b) { return a + b; }
int def(int a, int b = 3) { return a + b; }

struct RefWrap { const int &r; };
struct Pair { int a, b; };

struct M {
  int ov(int x) const { return x; }
  int ov(double x) const { return int(x); }
};

struct Ops {
  int v;
  static constexpr int x = 11;
  template <class U> static constexpr int tv = int(sizeof(U));
  Ops() : v(0) {}
  Ops(int a) : v(a) {}
  operator int() const { return v; }
  Ops operator+(const Ops &o) const { return Ops(v + o.v); }
  bool operator==(const Ops &o) const { return v == o.v; }
  template <class U> int f() const { return v + int(sizeof(U)); }
};

struct Alt {
  int v;
  enum { x = 22 };
  template <class U> static constexpr int tv = int(sizeof(U)) + 1;
  Alt() : v(1) {}
  Alt(int a) : v(a) {}
  operator int() const { return v; }
  template <class U> int f(this Alt self) { return self.v + int(sizeof(U)); }
};
Alt operator+(Alt a, Alt b) { return Alt(a.v + b.v); }
bool operator==(Alt a, Alt b) { return a.v == b.v; }

struct StaticMem {
  int v;
  static constexpr int x = 33;
  template <class U> static constexpr int tv = int(sizeof(U)) + 2;
  StaticMem() : v(2) {}
  StaticMem(int a) : v(a) {}
  operator int() const { return v; }
  template <class U> static int f() { return int(sizeof(U)) + 3; }
};

int fn_ptr_target(int x) { return x + 2; }
int alt_fn_target(Alt a) { return a.v + 3; }

struct Functor {
  int operator()(Ops o) const { return o.v + 4; }
};

int h(Ops a, Ops b) { return a.v + b.v; }

template <class T, class Call, int N, class... Ts>
int fn_tmpl(T t, Call c, Ts... xs) {
  M m;
  const int &r_nd = 1 + 2;
  const RefWrap &rw = RefWrap(1);
  const T &r_dep = T{};
  Pair pr = Pair(1, N);
  T tmp = T{};
  tmp.~T();
  bool small = n::Small<T>;
  int shared = n::f(1) + n::v;
  int ov = m.ov(t);
  int arith = int(t + t) + int(t != t);
  int called = c(t);
  int tid = g<T>(t) + n::gt<T>(t) + n::nv<T>;
  int packed = h(xs...) + h(int(xs)...);
  int folded = int((xs + ... + t));
  bool empty_or_all = (bool(xs) && ...);
  int d = def(int(t));
  auto lam = [&](int a) { return a + N + n::f(1) + int(t); };
  return shared + ov + arith + called + tid + packed + folded
         + int(empty_or_all) + int(small) + d + lam(N) + r_nd + rw.r + pr.b + int(r_dep);
}

struct Base {
  int bm = 5;
  int bm_fn() const { return bm; }
  int ov(int x) const { return x; }
  int ov(double x) const { return int(x); }
};

template <class T, int N>
struct Box : Base {
  int member(T t, int k) {
    M m;
    const int &r_nd = 1 + 2;
    const T &r_dep = T{};
    int shared = n::f(1) + Base::bm + Base::bm_fn();
    int qual = T::x + T::template tv<int>;
    int mem_tid = t.template f<int>() + t.operator int();
    int tid = g<T>(t) + n::gt<T>(t);
    int ov = m.ov(t) + Base::ov(t);
    auto lam = [&](int a) { return a + N + k + n::f(1); };
    return shared + qual + mem_tid + tid + ov + lam(N) + r_nd + int(r_dep);
  }
};

int use_all() {
  int a = fn_tmpl<int, int(*)(int), 3>(1, &fn_ptr_target, 10, 20);
  int b = fn_tmpl<Ops, Functor, 5>(Ops(2), Functor{}, Ops(3), Ops(4));
  int c = fn_tmpl<Alt, int(*)(Alt), 7>(Alt(5), &alt_fn_target);
  Box<Ops, 1> b1;
  Box<Alt, 2> b2;
  Box<StaticMem, 3> b3;
  return a + b + c + b1.member(Ops(1), 1) + b2.member(Alt(2), 2) + b3.member(StaticMem(3), 3);
}
";

/// Every expression node reachable from `body` (statements, local variable
/// initializers, expression children, lambda capture initializers and bodies).
fn body_exprs(ast: &kiln_ast::Ast, body: kiln_ast::StmtId) -> Vec<kiln_ast::ExprId> {
    reachable_exprs(ast, Some(body), None)
}

/// `e` and every expression node reachable from it, as [`body_exprs`].
fn expr_subtree(ast: &kiln_ast::Ast, e: kiln_ast::ExprId) -> Vec<kiln_ast::ExprId> {
    reachable_exprs(ast, None, Some(e))
}

/// The expressions reachable from `body` and from `expr` ([`body_exprs`]).
fn reachable_exprs(
    ast: &kiln_ast::Ast,
    body: Option<kiln_ast::StmtId>,
    expr: Option<kiln_ast::ExprId>,
) -> Vec<kiln_ast::ExprId> {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;
    use kiln_ast::stmt::StmtKind;
    use kiln_source::fx::FxHashSet;

    enum Item {
        Stmt(kiln_ast::StmtId),
        Expr(kiln_ast::ExprId),
        Decl(kiln_ast::DeclId),
    }

    let mut out = Vec::new();
    let mut seen = FxHashSet::default();
    let mut stack: Vec<_> = body.map(Item::Stmt).into_iter().chain(expr.map(Item::Expr)).collect();
    let mut kids = Vec::new();
    while let Some(item) = stack.pop() {
        match item {
            Item::Stmt(s) => match ast.stmts.get(s).kind() {
                StmtKind::CompoundStmt => {
                    let stmts: Vec<_> =
                        ast.lists.iter::<kiln_ast::StmtId>(ast.stmts.compound_body(s)).collect();
                    stack.extend(stmts.into_iter().rev().map(Item::Stmt));
                }
                StmtKind::DeclStmt => {
                    let decls: Vec<_> =
                        ast.lists.iter::<kiln_ast::DeclId>(ast.stmts.decl_stmt_decls(s)).collect();
                    stack.extend(decls.into_iter().rev().map(Item::Decl));
                }
                StmtKind::ExprStmt => stack.push(Item::Expr(ast.stmts.expr_stmt_expr(s))),
                StmtKind::ReturnStmt => {
                    if let Some(e) = ast.stmts.return_value(s) {
                        stack.push(Item::Expr(e));
                    }
                }
                StmtKind::IfStmt => {
                    let i = *ast.stmts.if_data(s);
                    stack.extend(i.els.into_iter().map(Item::Stmt));
                    stack.extend(i.then.into_iter().map(Item::Stmt));
                    stack.extend(i.cond.into_iter().map(Item::Expr));
                    stack.extend(i.cond_var.into_iter().map(Item::Decl));
                    stack.extend(i.init.into_iter().map(Item::Stmt));
                }
                other => panic!("unexpected statement kind in test body: {other:?}"),
            },
            Item::Decl(d) => {
                if ast.decls.get(d).kind() == DeclKind::Var
                    && let Some(init) = ast.decls.var(d).and_then(|v| v.init)
                {
                    stack.push(Item::Expr(init));
                }
            }
            Item::Expr(e) => {
                if !seen.insert(e) {
                    continue;
                }
                out.push(e);
                let n = ast.exprs.get(e);
                match n.kind() {
                    ExprKind::LambdaExpr => {
                        let data = ast.exprs.lambdas.get(ast.exprs.lambda_id(e));
                        stack.extend(data.body.into_iter().map(Item::Stmt));
                        if let Some(inits) = data.inits {
                            let list: Vec<_> = ast.lists.iter::<kiln_ast::ExprId>(inits).collect();
                            stack.extend(list.into_iter().rev().map(Item::Expr));
                        }
                    }
                    // Do not descend into a callee parameter's default expression
                    // (which lives on the callee declaration, outside this body).
                    ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr => {}
                    ExprKind::SubstNonTypeTemplateParmExpr => {
                        stack.extend(kiln_ast::ExprId::try_new(n.b()).map(Item::Expr));
                    }
                    ExprKind::CXXRewrittenBinaryOperator => {
                        stack.extend(kiln_ast::ExprId::try_new(n.a()).map(Item::Expr));
                    }
                    _ => {
                        kids.clear();
                        ast.exprs.children_into(e, &ast.lists, &mut kids);
                        stack.extend(kids.iter().rev().copied().map(Item::Expr));
                    }
                }
            }
        }
    }
    out
}

/// Whether `e` is one of spec/ast.md §21.2's nothing-written or implicit kinds
/// (whose `WrittenExtents::get` is legitimately `None`).
fn is_legitimately_unwritten(
    ast: &kiln_ast::Ast,
    e: kiln_ast::ExprId,
    implicit_captures: &kiln_source::fx::FxHashSet<kiln_ast::ExprId>,
) -> bool {
    use kiln_ast::expr::ExprKind;
    if implicit_captures.contains(&e) {
        return true;
    }
    let n = ast.exprs.get(e);
    match n.kind() {
        ExprKind::CXXDefaultArgExpr
        | ExprKind::CXXDefaultInitExpr
        | ExprKind::ImplicitValueInitExpr
        | ExprKind::NoInitExpr
        | ExprKind::ArrayInitIndexExpr
        | ExprKind::ArrayInitLoopExpr
        | ExprKind::OpaqueValueExpr => true,
        ExprKind::CXXThisExpr => ast.exprs.this_is_implicit(e),
        ExprKind::CXXConstructExpr => {
            ast.exprs.end_loc(e).is_none() && ast.exprs.children(e, &ast.lists).len() != 1
        }
        // Compiler-synthesized callee of an overloaded operator or implicit
        // conversion function call (when no written name end was recorded).
        ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
            ast.exprs.end_loc(e).is_none()
                && matches!(
                    ast.decls.get(ast.exprs.decl(e)).name().kind(),
                    kiln_ast::names::DeclNameKind::Operator
                        | kiln_ast::names::DeclNameKind::Conversion
                )
        }
        ExprKind::ImplicitCastExpr
        | ExprKind::MaterializeTemporaryExpr
        | ExprKind::CXXBindTemporaryExpr
        | ExprKind::ExprWithCleanups
        | ExprKind::ConstantExpr
        | ExprKind::CXXStdInitializerListExpr => ast
            .exprs
            .first_child(e, &ast.lists)
            .is_some_and(|c| is_legitimately_unwritten(ast, c, implicit_captures)),
        _ => false,
    }
}

/// Every expression inside an implicit lambda capture initializer in `ast`.
fn implicit_capture_inits(ast: &kiln_ast::Ast) -> kiln_source::fx::FxHashSet<kiln_ast::ExprId> {
    use kiln_ast::ids::LambdaId;
    use kiln_ast::lambda::CaptureKind;
    let mut out = kiln_source::fx::FxHashSet::default();
    let mut stack = Vec::new();
    for i in 1..=ast.exprs.lambdas.len() {
        let l = ast.exprs.lambdas.get(LambdaId::new(u32::try_from(i).unwrap()));
        let Some(inits) = l.inits else { continue };
        let inits = ast.lists.get(inits);
        if inits.len() != l.captures.len() {
            continue;
        }
        for (c, &init) in l.captures.iter().zip(inits) {
            if c.implicit || c.kind == CaptureKind::VlaBound {
                stack.push(kiln_ast::ExprId::new(init));
            }
        }
    }
    let mut kids = Vec::new();
    while let Some(e) = stack.pop() {
        if out.insert(e) {
            kids.clear();
            ast.exprs.children_into(e, &ast.lists, &mut kids);
            stack.extend_from_slice(&kids);
        }
    }
    out
}

type SpecNodeList = Vec<(kiln_ast::ExprId, kiln_ast::expr::ExprKind, Option<String>)>;

fn assert_has_node(nodes: &SpecNodeList, kind: kiln_ast::expr::ExprKind, text: &str) {
    assert!(
        nodes.iter().any(|(_, k, t)| *k == kind && t.as_deref() == Some(text)),
        "missing {kind:?} `{text}` in {:?}",
        nodes.iter().filter(|(_, k, _)| *k == kind).map(|(_, _, t)| t).collect::<Vec<_>>()
    );
}

#[allow(clippy::too_many_arguments)]
fn check_group_all_nodes(
    p: &Parsed,
    tree: &WrittenExtents<'_>,
    client: &ExprExtents<'_>,
    implicit_captures: &kiln_source::fx::FxHashSet<kiln_ast::ExprId>,
    label: &str,
    pat_fn: kiln_ast::DeclId,
    specs: &[kiln_ast::DeclId],
    extra_synthesized: &[(&str, &str)],
) {
    use kiln_ast::expr::ExprKind;
    use kiln_source::fx::{FxHashMap, FxHashSet};

    let ast = &p.tu.ast;
    let text_of = |e: kiln_ast::ExprId| -> Option<String> {
        let (f, b, end) = client.written_range(e)?;
        Some(p.sm.text(f)[b as usize..end as usize].to_owned())
    };
    let pat_body = ast.decls.function(pat_fn).and_then(|f| f.body).expect("pattern body");
    let pat_nodes = body_exprs(ast, pat_body);
    let pat_ids: FxHashSet<_> = pat_nodes.iter().copied().collect();
    let mut pat_extents: FxHashMap<(kiln_source::Loc, kiln_source::Loc), Vec<ExprKind>> =
        FxHashMap::default();
    for &pe in &pat_nodes {
        if let Some(ext) = tree.get(pe) {
            pat_extents.entry(ext).or_default().push(ast.exprs.get(pe).kind());
        }
    }
    let mut problems = Vec::new();
    let (mut any_shared, mut any_rebuilt_same, mut any_rebuilt_diff) = (false, false, false);
    for (idx, &sp) in specs.iter().enumerate() {
        let body = ast.decls.function(sp).and_then(|f| f.body).expect("specialization body");
        for e in body_exprs(ast, body) {
            let kind = ast.exprs.get(e).kind();
            let ext = tree.get(e);
            let txt = text_of(e);
            assert_eq!(ext, client.written_extent(e), "{label}[{idx}] {kind:?}");
            if pat_ids.contains(&e) {
                any_shared = true;
                continue;
            }
            match ext {
                Some(ext) => {
                    if let Some(pat_kinds) = pat_extents.get(&ext) {
                        if pat_kinds.contains(&kind) {
                            any_rebuilt_same = true;
                        } else {
                            any_rebuilt_diff = true;
                        }
                    } else {
                        let kstr = format!("{kind:?}");
                        let allowed = txt.as_deref().is_some_and(|t| {
                            extra_synthesized.iter().any(|&(ek, et)| ek == kstr && et == t)
                        });
                        if !allowed {
                            problems.push(format!(
                                "{label}[{idx}] {kind:?} rebuilt extent {txt:?} not in pattern"
                            ));
                        }
                    }
                }
                None if !is_legitimately_unwritten(ast, e, implicit_captures) => {
                    let lc = p.sm.line_col(ast.exprs.get(e).loc());
                    problems.push(format!(
                        "{label}[{idx}] {kind:?} at {lc:?} has None extent (not legitimately unwritten)"
                    ));
                }
                None => {}
            }
        }
    }
    assert!(any_shared, "{label}: expected shared nodes");
    assert!(any_rebuilt_same, "{label}: expected rebuilt same-kind nodes");
    assert!(any_rebuilt_diff, "{label}: expected rebuilt different-kind nodes");
    assert!(problems.is_empty(), "{label} extent discrepancies:\n{}", problems.join("\n"));
}

fn check_fn_tmpl_constructs(
    p: &Parsed,
    client: &ExprExtents<'_>,
    fn_pat: kiln_ast::DeclId,
    fn_specs: &[kiln_ast::DeclId],
) {
    use kiln_ast::expr::ExprKind;
    use kiln_source::fx::FxHashSet;

    let ast = &p.tu.ast;
    let text_of = |e: kiln_ast::ExprId| -> Option<String> {
        let (f, b, end) = client.written_range(e)?;
        Some(p.sm.text(f)[b as usize..end as usize].to_owned())
    };
    let spec_nodes = |fn_decl: kiln_ast::DeclId| -> SpecNodeList {
        let body = ast.decls.function(fn_decl).and_then(|f| f.body).expect("body");
        body_exprs(ast, body)
            .into_iter()
            .map(|e| (e, ast.exprs.get(e).kind(), text_of(e)))
            .collect()
    };
    let fn_pat_ids: FxHashSet<_> =
        body_exprs(ast, ast.decls.function(fn_pat).unwrap().body.unwrap()).into_iter().collect();
    let [fn0, fn1, fn2] =
        [spec_nodes(fn_specs[0]), spec_nodes(fn_specs[1]), spec_nodes(fn_specs[2])];

    for nodes in [&fn0, &fn1, &fn2] {
        let nf_calls: Vec<_> = nodes
            .iter()
            .filter(|(_, k, t)| *k == ExprKind::CallExpr && t.as_deref() == Some("n::f(1)"))
            .collect();
        assert!(nf_calls.len() >= 2, "expected n::f(1) in body and lambda");
        assert!(
            nf_calls.iter().all(|(e, _, _)| fn_pat_ids.contains(e)),
            "n::f(1) should be shared"
        );
        let mov: Vec<_> = nodes
            .iter()
            .filter(|(_, k, t)| *k == ExprKind::MemberExpr && t.as_deref() == Some("m.ov"))
            .collect();
        assert_eq!(mov.len(), 1);
        assert!(!fn_pat_ids.contains(&mov[0].0), "m.ov must be rebuilt, not shared");
        let mat_nd: Vec<_> = nodes
            .iter()
            .filter(|(_, k, t)| {
                *k == ExprKind::MaterializeTemporaryExpr && t.as_deref() == Some("1 + 2")
            })
            .collect();
        assert_eq!(mat_nd.len(), 1);
        assert!(!fn_pat_ids.contains(&mat_nd[0].0), "extended temporary must be unshared");
        for (k, text) in [
            (ExprKind::CXXParenListInitExpr, "RefWrap(1)"),
            (ExprKind::CXXParenListInitExpr, "(1, N)"),
            (ExprKind::CXXFunctionalCastExpr, "Pair(1, N)"),
            (ExprKind::MaterializeTemporaryExpr, "T{}"),
            (ExprKind::DeclRefExpr, "g<T>"),
            (ExprKind::CallExpr, "g<T>(t)"),
            (ExprKind::DeclRefExpr, "n::gt<T>"),
            (ExprKind::CallExpr, "n::gt<T>(t)"),
            (ExprKind::DeclRefExpr, "n::nv<T>"),
            (ExprKind::ConceptSpecializationExpr, "n::Small<T>"),
            (ExprKind::SubstNonTypeTemplateParmExpr, "N"),
            (ExprKind::LambdaExpr, "[&](int a) { return a + N + n::f(1) + int(t); }"),
            (ExprKind::CallExpr, "h(xs...)"),
            (ExprKind::CallExpr, "h(int(xs)...)"),
            (ExprKind::ParenExpr, "(xs + ... + t)"),
        ] {
            assert_has_node(nodes, k, text);
        }
        assert!(nodes.iter().any(|(_, k, t)| *k == ExprKind::CXXDefaultArgExpr && t.is_none()));
    }

    for (nodes, kind, text) in [
        (&fn0, ExprKind::BinaryOperator, "t + t"),
        (&fn0, ExprKind::BinaryOperator, "t != t"),
        (&fn0, ExprKind::CallExpr, "c(t)"),
        (&fn0, ExprKind::CXXPseudoDestructorExpr, "tmp.~T"),
        (&fn0, ExprKind::ParenExpr, "(bool(xs) && ...)"),
        (&fn0, ExprKind::BinaryOperator, "bool(xs)"),
        (&fn1, ExprKind::CXXOperatorCallExpr, "t + t"),
        (&fn1, ExprKind::CXXRewrittenBinaryOperator, "t != t"),
        (&fn1, ExprKind::CXXOperatorCallExpr, "c(t)"),
        (&fn1, ExprKind::MemberExpr, "tmp.~T"),
        (&fn1, ExprKind::ParenExpr, "(bool(xs) && ...)"),
        (&fn1, ExprKind::BinaryOperator, "bool(xs)"),
        (&fn2, ExprKind::CXXOperatorCallExpr, "t + t"),
        (&fn2, ExprKind::CXXRewrittenBinaryOperator, "t != t"),
        (&fn2, ExprKind::CallExpr, "c(t)"),
        (&fn2, ExprKind::MemberExpr, "tmp.~T"),
        (&fn2, ExprKind::CXXBoolLiteralExpr, "..."),
    ] {
        assert_has_node(nodes, kind, text);
    }

    for (nodes, expected_args) in [(&fn0, 2usize), (&fn1, 2usize), (&fn2, 0usize)] {
        for (call_text, elem_text) in [("h(xs...)", "xs"), ("h(int(xs)...)", "int(xs)")] {
            let call = nodes
                .iter()
                .find(|(_, k, t)| *k == ExprKind::CallExpr && t.as_deref() == Some(call_text))
                .unwrap()
                .0;
            let args: Vec<_> =
                ast.lists.iter::<kiln_ast::ExprId>(ast.exprs.call_args(call)).collect();
            assert_eq!(args.len(), expected_args);
            for a in args {
                assert_eq!(text_of(a).as_deref(), Some(elem_text));
            }
        }
    }
}

fn check_box_member_constructs(
    p: &Parsed,
    client: &ExprExtents<'_>,
    box_specs: &[kiln_ast::DeclId],
) {
    use kiln_ast::expr::ExprKind;
    let ast = &p.tu.ast;
    let spec_nodes = |fn_decl: kiln_ast::DeclId| -> SpecNodeList {
        let body = ast.decls.function(fn_decl).and_then(|f| f.body).expect("body");
        body_exprs(ast, body)
            .into_iter()
            .map(|e| {
                let txt = client
                    .written_range(e)
                    .map(|(f, b, end)| p.sm.text(f)[b as usize..end as usize].to_owned());
                (e, ast.exprs.get(e).kind(), txt)
            })
            .collect()
    };
    let [box0, box1, box2] =
        [spec_nodes(box_specs[0]), spec_nodes(box_specs[1]), spec_nodes(box_specs[2])];
    for nodes in [&box0, &box1, &box2] {
        for (k, text) in [
            (ExprKind::DeclRefExpr, "T::x"),
            (ExprKind::DeclRefExpr, "T::template tv<int>"),
            (ExprKind::MemberExpr, "Base::bm"),
            (ExprKind::MemberExpr, "Base::bm_fn"),
            (ExprKind::CXXMemberCallExpr, "Base::bm_fn()"),
            (ExprKind::MemberExpr, "Base::ov"),
            (ExprKind::CXXMemberCallExpr, "Base::ov(t)"),
            (ExprKind::MemberExpr, "t.operator int"),
            (ExprKind::CXXMemberCallExpr, "t.operator int()"),
            (ExprKind::DeclRefExpr, "g<T>"),
            (ExprKind::DeclRefExpr, "n::gt<T>"),
            (ExprKind::SubstNonTypeTemplateParmExpr, "N"),
        ] {
            assert_has_node(nodes, k, text);
        }
    }
    assert_has_node(&box0, ExprKind::CXXMemberCallExpr, "t.template f<int>()");
    assert_has_node(&box0, ExprKind::MemberExpr, "t.template f<int>");
    assert_has_node(&box1, ExprKind::CallExpr, "t.template f<int>()");
    assert_has_node(&box2, ExprKind::CallExpr, "t.template f<int>()");
    assert_has_node(&box2, ExprKind::MemberExpr, "t.template f<int>");
}

#[test]
fn instantiated_expressions_keep_pattern_written_extents() {
    use kiln_ast::decl::DeclKind;

    let p = parse_src(INSTANTIATED);
    let ast = &p.tu.ast;
    let tree = WrittenExtents::new(ast);
    let client =
        ExprExtents::new(ast, &p.sm, &p.interner, LexOptions::new(ParseOptions::default().std));
    let implicit_captures = implicit_capture_inits(ast);
    let find_decl = |kind: DeclKind, name: &str| -> kiln_ast::DeclId {
        (1..=ast.decls.len())
            .map(|i| kiln_ast::DeclId::new(u32::try_from(i).unwrap()))
            .find(|&d| {
                ast.decls.get(d).kind() == kind
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|id| p.interner.as_str(id) == name)
            })
            .unwrap_or_else(|| panic!("missing {kind:?} `{name}`"))
    };

    let fn_tmpl = find_decl(DeclKind::FunctionTemplate, "fn_tmpl");
    let fn_pat = ast.template_info(fn_tmpl).unwrap().pattern.unwrap();
    let fn_specs: Vec<_> = ast.templates.specs_of(fn_tmpl).to_vec();
    assert_eq!(fn_specs.len(), 3, "expected 3 specializations of fn_tmpl");

    let box_tmpl = find_decl(DeclKind::ClassTemplate, "Box");
    let box_pat = ast.template_info(box_tmpl).unwrap().pattern.unwrap();
    let member_of = |rec: kiln_ast::DeclId| -> kiln_ast::DeclId {
        ast.members(rec)
            .find(|&m| {
                ast.decls.get(m).kind() == DeclKind::CXXMethod
                    && ast
                        .decls
                        .get(m)
                        .name()
                        .as_ident()
                        .is_some_and(|id| p.interner.as_str(id) == "member")
            })
            .expect("Box::member")
    };
    let box_pat_member = member_of(box_pat);
    let box_specs: Vec<_> =
        ast.templates.specs_of(box_tmpl).iter().map(|&c| member_of(c)).collect();
    assert_eq!(box_specs.len(), 3, "expected 3 specializations of Box::member");

    check_group_all_nodes(
        &p,
        &tree,
        &client,
        &implicit_captures,
        "fn_tmpl",
        fn_pat,
        &fn_specs,
        &[
            ("BinaryOperator", "xs + ... + t"),
            ("CXXOperatorCallExpr", "xs + ... + t"),
            ("MaterializeTemporaryExpr", "xs + ... + t"),
            ("ImplicitCastExpr", "xs + ... + t"),
            ("CXXBoolLiteralExpr", "..."),
        ],
    );
    check_group_all_nodes(
        &p,
        &tree,
        &client,
        &implicit_captures,
        "Box::member",
        box_pat_member,
        &box_specs,
        &[("DeclRefExpr", "f")],
    );
    check_fn_tmpl_constructs(&p, &client, fn_pat, &fn_specs);
    check_box_member_constructs(&p, &client, &box_specs);
}

/// WP-3724: every form of `CXXUnresolvedConstructExpr` (`T(a, b)`, `T(a)`,
/// `T()`, `T{a, b}`, `T{a}`, `T{}`, pack expansion `T(as...)`, dependent
/// argument `A(u, b)`, multi-token dependent type, nested template, and
/// aggregate with non-trivial destructor) keeps its written extent in both
/// the pattern and every specialization, matching the direct non-template
/// expression.
const DEPENDENT_CONSTRUCT: &str = r"
struct A { int x, y; };
struct D { int v; ~D() {} };
struct AD { D d; int y; };
struct C {
  int x, y;
  C() : x(0), y(0) {}
  C(int a) : x(a), y(0) {}
  C(int a, int b) : x(a), y(b) {}
};
struct Wrap { using type = A; };
template <class U> struct Pair { U x, y; };
using R = int&;

// Direct non-template baselines:
A direct_agg_2(int a, int b) { return A(a, b); }
A direct_agg_1(int a) { return A(a); }
A direct_agg_0() { return A(); }
A direct_agg_brace_2(int a, int b) { return A{a, b}; }
A direct_agg_brace_0() { return A{}; }
AD direct_agg_dtor_2(int a, int b) { return AD(D{a}, b); }

C direct_ctor_2(int a, int b) { return C(a, b); }
C direct_ctor_1(int a) { return C(a); }
C direct_ctor_0() { return C(); }
C direct_ctor_brace_2(int a, int b) { return C{a, b}; }
C direct_ctor_brace_0() { return C{}; }

int direct_scalar_1(int a) { return int(a); }
int direct_scalar_0() { return int(); }
int direct_scalar_brace_1(int a) { return int{a}; }
int direct_scalar_brace_0() { return int{}; }

int& direct_ref_1(int& x) { return R(x); }
int& direct_ref_brace(int& x) { return R{x}; }

// Template patterns:
template <class T> T t_2(int a, int b) { return T(a, b); }
template <class T> T t_1(int a) { return T(a); }
template <class T> T t_0() { return T(); }
template <class T> T t_brace_2(int a, int b) { return T{a, b}; }
template <class T> T t_brace_1(int a) { return T{a}; }
template <class T> T t_brace_0() { return T{}; }
template <class T> T t_ref_1(int& x) { return T(x); }
template <class T> T t_ref_brace(int& x) { return T{x}; }
template <class T> T t_dtor_2(int a, int b) { return T(D{a}, b); }
template <class T, class... As> T t_pack(As... as) { return T(as...); }
template <class U> A t_dep_arg(U u, int b) { return A(u, b); }
template <class W> typename W::type t_nested_ty(int a, int b) { return typename W::type(a, b); }
template <class U> struct Outer {
  template <class T> static T make(U a, int b) { return T(a, b); }
};
template <class U> A t_nested_lambda(U a, int b) {
  auto f = [&](auto tag) { using T = decltype(tag); return T(a, b); };
  return f(A{});
}
template <class U> auto t_ctad(U a, U b) { return Pair(a, b); }

void use_dependent_constructs(int a, int b) {
  (void)t_2<A>(a, b);
  (void)t_1<A>(a);
  (void)t_0<A>();
  (void)t_brace_2<A>(a, b);
  (void)t_brace_0<A>();
  (void)t_dtor_2<AD>(a, b);
  (void)t_pack<A>(a, b);
  (void)t_pack<A>(a);
  (void)t_pack<A>();
  (void)t_dep_arg(a, b);
  (void)t_nested_ty<Wrap>(a, b);
  (void)Outer<int>::make<A>(a, b);
  (void)t_nested_lambda(a, b);
  (void)t_ctad(a, b);

  (void)t_2<C>(a, b);
  (void)t_1<C>(a);
  (void)t_0<C>();
  (void)t_brace_2<C>(a, b);
  (void)t_brace_0<C>();

  (void)t_1<int>(a);
  (void)t_0<int>();
  (void)t_brace_1<int>(a);
  (void)t_brace_0<int>();

  (void)t_ref_1<R>(a);
  (void)t_ref_brace<R>(a);
}
";

fn assert_no_none_construct_nodes(label: &str, nodes: &SpecNodeList) {
    use kiln_ast::expr::ExprKind;
    for &(_, k, ref t) in nodes {
        if matches!(
            k,
            ExprKind::CXXUnresolvedConstructExpr
                | ExprKind::CXXParenListInitExpr
                | ExprKind::CXXFunctionalCastExpr
                | ExprKind::CXXTemporaryObjectExpr
                | ExprKind::CXXScalarValueInitExpr
                | ExprKind::InitListExpr
        ) {
            assert!(t.is_some(), "{label}: {k:?} has None extent in {nodes:?}");
        }
    }
}

fn fn_body_nodes(p: &Parsed, client: &ExprExtents<'_>, fn_decl: kiln_ast::DeclId) -> SpecNodeList {
    let ast = &p.tu.ast;
    let body = ast.decls.function(fn_decl).and_then(|f| f.body).expect("body");
    body_exprs(ast, body)
        .into_iter()
        .map(|e| {
            let txt = client
                .written_range(e)
                .map(|(f, b, end)| p.sm.text(f)[b as usize..end as usize].to_owned());
            (e, ast.exprs.get(e).kind(), txt)
        })
        .collect()
}

fn find_named_decl(p: &Parsed, kind: kiln_ast::decl::DeclKind, name: &str) -> kiln_ast::DeclId {
    let ast = &p.tu.ast;
    (1..=ast.decls.len())
        .map(|i| kiln_ast::DeclId::new(u32::try_from(i).unwrap()))
        .find(|&d| {
            ast.decls.get(d).kind() == kind
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|id| p.interner.as_str(id) == name)
        })
        .unwrap_or_else(|| panic!("missing {kind:?} `{name}`"))
}

fn check_direct_construct_baselines(p: &Parsed, client: &ExprExtents<'_>) {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;

    let direct_cases: &[(&str, &[(ExprKind, &str)])] = &[
        (
            "direct_agg_2",
            &[
                (ExprKind::CXXFunctionalCastExpr, "A(a, b)"),
                (ExprKind::CXXParenListInitExpr, "(a, b)"),
            ],
        ),
        (
            "direct_agg_1",
            &[(ExprKind::CXXFunctionalCastExpr, "A(a)"), (ExprKind::CXXParenListInitExpr, "A(a)")],
        ),
        ("direct_agg_0", &[(ExprKind::CXXTemporaryObjectExpr, "A()")]),
        (
            "direct_agg_brace_2",
            &[(ExprKind::CXXFunctionalCastExpr, "A{a, b}"), (ExprKind::InitListExpr, "{a, b}")],
        ),
        (
            "direct_agg_brace_0",
            &[(ExprKind::CXXFunctionalCastExpr, "A{}"), (ExprKind::InitListExpr, "{}")],
        ),
        (
            "direct_agg_dtor_2",
            &[
                (ExprKind::CXXFunctionalCastExpr, "AD(D{a}, b)"),
                (ExprKind::CXXParenListInitExpr, "(D{a}, b)"),
            ],
        ),
        ("direct_ctor_2", &[(ExprKind::CXXTemporaryObjectExpr, "C(a, b)")]),
        (
            "direct_ctor_1",
            &[(ExprKind::CXXFunctionalCastExpr, "C(a)"), (ExprKind::CXXConstructExpr, "a")],
        ),
        ("direct_ctor_0", &[(ExprKind::CXXTemporaryObjectExpr, "C()")]),
        ("direct_ctor_brace_2", &[(ExprKind::CXXTemporaryObjectExpr, "C{a, b}")]),
        ("direct_ctor_brace_0", &[(ExprKind::CXXTemporaryObjectExpr, "C{}")]),
        ("direct_scalar_1", &[(ExprKind::CXXFunctionalCastExpr, "int(a)")]),
        ("direct_scalar_0", &[(ExprKind::CXXScalarValueInitExpr, "int()")]),
        (
            "direct_scalar_brace_1",
            &[(ExprKind::CXXFunctionalCastExpr, "int{a}"), (ExprKind::InitListExpr, "{a}")],
        ),
        (
            "direct_scalar_brace_0",
            &[(ExprKind::CXXFunctionalCastExpr, "int{}"), (ExprKind::InitListExpr, "{}")],
        ),
        ("direct_ref_1", &[(ExprKind::CXXFunctionalCastExpr, "R(x)")]),
        ("direct_ref_brace", &[(ExprKind::CXXFunctionalCastExpr, "R{x}")]),
    ];
    for &(name, expected) in direct_cases {
        let nodes = fn_body_nodes(p, client, find_named_decl(p, DeclKind::Function, name));
        assert_no_none_construct_nodes(name, &nodes);
        for &(k, txt) in expected {
            assert_has_node(&nodes, k, txt);
        }
    }
}

fn check_tmpl_construct(
    p: &Parsed,
    client: &ExprExtents<'_>,
    name: &str,
    pat_expected: &[(kiln_ast::expr::ExprKind, &str)],
    spec_expected: &[&[(kiln_ast::expr::ExprKind, &str)]],
) {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;

    let ast = &p.tu.ast;
    let tmpl = find_named_decl(p, DeclKind::FunctionTemplate, name);
    let pat = ast.template_info(tmpl).unwrap().pattern.unwrap();
    let pat_nodes = fn_body_nodes(p, client, pat);
    assert_no_none_construct_nodes(&format!("{name} pattern"), &pat_nodes);
    for &(e, k, ref txt) in &pat_nodes {
        if k == ExprKind::CXXUnresolvedConstructExpr {
            let open = ast
                .exprs
                .unresolved_construct_open_loc(e)
                .unwrap_or_else(|| panic!("{name} pattern: missing open_loc on {txt:?}"));
            let (f, off) = p.sm.offset_of(open).expect("valid file offset for open_loc");
            let ch = p.sm.text(f).as_bytes()[off as usize] as char;
            let expected_open = if ast.exprs.get(e).aux() != 0 { '{' } else { '(' };
            assert_eq!(
                ch, expected_open,
                "{name} pattern: open_loc points at {ch:?}, expected {expected_open:?} for {txt:?}"
            );
        }
    }
    for &(k, txt) in pat_expected {
        assert_has_node(&pat_nodes, k, txt);
    }
    let specs = ast.templates.specs_of(tmpl);
    assert_eq!(specs.len(), spec_expected.len(), "{name}: unexpected specialization count");
    for (i, (&sp, &exp)) in specs.iter().zip(spec_expected.iter()).enumerate() {
        let nodes = fn_body_nodes(p, client, sp);
        assert_no_none_construct_nodes(&format!("{name}[{i}]"), &nodes);
        for &(k, txt) in exp {
            assert_has_node(&nodes, k, txt);
        }
    }
}

fn check_nested_dependent_constructs(p: &Parsed, client: &ExprExtents<'_>) {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;

    let ast = &p.tu.ast;
    let outer_tmpl = find_named_decl(p, DeclKind::ClassTemplate, "Outer");
    let outer_pat = ast.template_info(outer_tmpl).unwrap().pattern.unwrap();
    let find_make = |rec: kiln_ast::DeclId| -> kiln_ast::DeclId {
        ast.members(rec)
            .find(|&m| {
                ast.decls.get(m).kind() == DeclKind::FunctionTemplate
                    && ast
                        .decls
                        .get(m)
                        .name()
                        .as_ident()
                        .is_some_and(|id| p.interner.as_str(id) == "make")
            })
            .expect("Outer::make")
    };
    let outer_pat_make = ast.template_info(find_make(outer_pat)).unwrap().pattern.unwrap();
    let outer_pat_nodes = fn_body_nodes(p, client, outer_pat_make);
    assert_no_none_construct_nodes("Outer::make pattern", &outer_pat_nodes);
    assert_has_node(&outer_pat_nodes, ExprKind::CXXUnresolvedConstructExpr, "T(a, b)");
    let outer_spec = ast.templates.specs_of(outer_tmpl)[0];
    let make_spec = ast.templates.specs_of(find_make(outer_spec))[0];
    let make_spec_nodes = fn_body_nodes(p, client, make_spec);
    assert_no_none_construct_nodes("Outer<int>::make<A>", &make_spec_nodes);
    assert_has_node(&make_spec_nodes, ExprKind::CXXFunctionalCastExpr, "T(a, b)");
    assert_has_node(&make_spec_nodes, ExprKind::CXXParenListInitExpr, "(a, b)");

    let lam_tmpl = find_named_decl(p, DeclKind::FunctionTemplate, "t_nested_lambda");
    let lam_spec = ast.templates.specs_of(lam_tmpl)[0];
    let lam_spec_nodes = fn_body_nodes(p, client, lam_spec);
    let lam_expr = lam_spec_nodes
        .iter()
        .find(|(_, k, _)| *k == ExprKind::LambdaExpr)
        .expect("instantiated generic lambda")
        .0;
    let lam_class = ast.exprs.lambdas.get(ast.exprs.lambda_id(lam_expr)).closure;
    let call_op_tmpl = ast
        .members(lam_class)
        .find(|&m| ast.decls.get(m).kind() == DeclKind::FunctionTemplate)
        .expect("generic lambda operator() template");
    let call_op_spec = ast.templates.specs_of(call_op_tmpl)[0];
    let call_op_nodes = fn_body_nodes(p, client, call_op_spec);
    assert_no_none_construct_nodes("t_nested_lambda operator()<A>", &call_op_nodes);
    assert_has_node(&call_op_nodes, ExprKind::CXXFunctionalCastExpr, "T(a, b)");
    assert_has_node(&call_op_nodes, ExprKind::CXXParenListInitExpr, "(a, b)");
}

#[test]
fn dependent_construct_instantiations_keep_extents() {
    use kiln_ast::expr::ExprKind;

    let p = parse_src(DEPENDENT_CONSTRUCT);
    let client = ExprExtents::new(
        &p.tu.ast,
        &p.sm,
        &p.interner,
        LexOptions::new(ParseOptions::default().std),
    );
    check_direct_construct_baselines(&p, &client);

    let check = |name, pat, specs| check_tmpl_construct(&p, &client, name, pat, specs);
    check(
        "t_2",
        &[(ExprKind::CXXUnresolvedConstructExpr, "T(a, b)")],
        &[
            &[
                (ExprKind::CXXFunctionalCastExpr, "T(a, b)"),
                (ExprKind::CXXParenListInitExpr, "(a, b)"),
            ],
            &[(ExprKind::CXXTemporaryObjectExpr, "T(a, b)")],
        ],
    );
    check(
        "t_1",
        &[(ExprKind::CXXUnresolvedConstructExpr, "T(a)")],
        &[
            &[(ExprKind::CXXFunctionalCastExpr, "T(a)"), (ExprKind::CXXParenListInitExpr, "T(a)")],
            &[(ExprKind::CXXFunctionalCastExpr, "T(a)"), (ExprKind::CXXConstructExpr, "a")],
            &[(ExprKind::CXXFunctionalCastExpr, "T(a)")],
        ],
    );
    check(
        "t_0",
        &[(ExprKind::CXXUnresolvedConstructExpr, "T()")],
        &[
            &[(ExprKind::CXXTemporaryObjectExpr, "T()")],
            &[(ExprKind::CXXTemporaryObjectExpr, "T()")],
            &[(ExprKind::CXXScalarValueInitExpr, "T()")],
        ],
    );
    check(
        "t_brace_2",
        &[(ExprKind::CXXUnresolvedConstructExpr, "T{a, b}"), (ExprKind::InitListExpr, "{a, b}")],
        &[
            &[(ExprKind::CXXFunctionalCastExpr, "T{a, b}"), (ExprKind::InitListExpr, "{a, b}")],
            &[(ExprKind::CXXTemporaryObjectExpr, "T{a, b}")],
        ],
    );
    check(
        "t_brace_1",
        &[(ExprKind::CXXUnresolvedConstructExpr, "T{a}"), (ExprKind::InitListExpr, "{a}")],
        &[&[(ExprKind::CXXFunctionalCastExpr, "T{a}"), (ExprKind::InitListExpr, "{a}")]],
    );
    check(
        "t_brace_0",
        &[(ExprKind::CXXUnresolvedConstructExpr, "T{}"), (ExprKind::InitListExpr, "{}")],
        &[
            &[(ExprKind::CXXFunctionalCastExpr, "T{}"), (ExprKind::InitListExpr, "{}")],
            &[(ExprKind::CXXTemporaryObjectExpr, "T{}")],
            &[(ExprKind::CXXFunctionalCastExpr, "T{}"), (ExprKind::InitListExpr, "{}")],
        ],
    );
    check(
        "t_ref_1",
        &[(ExprKind::CXXUnresolvedConstructExpr, "T(x)")],
        &[&[(ExprKind::CXXFunctionalCastExpr, "T(x)")]],
    );
    check(
        "t_ref_brace",
        &[(ExprKind::CXXUnresolvedConstructExpr, "T{x}"), (ExprKind::InitListExpr, "{x}")],
        &[&[(ExprKind::CXXFunctionalCastExpr, "T{x}")]],
    );
    check_extra_dependent_constructs(&p, &client);
    check_nested_dependent_constructs(&p, &client);
}

fn check_extra_dependent_constructs(p: &Parsed, client: &ExprExtents<'_>) {
    use kiln_ast::expr::ExprKind;
    let check = |name, pat, specs| check_tmpl_construct(p, client, name, pat, specs);
    check(
        "t_dtor_2",
        &[(ExprKind::CXXUnresolvedConstructExpr, "T(D{a}, b)")],
        &[&[
            (ExprKind::CXXFunctionalCastExpr, "T(D{a}, b)"),
            (ExprKind::CXXParenListInitExpr, "(D{a}, b)"),
        ]],
    );
    check(
        "t_pack",
        &[(ExprKind::CXXUnresolvedConstructExpr, "T(as...)")],
        &[
            &[
                (ExprKind::CXXFunctionalCastExpr, "T(as...)"),
                (ExprKind::CXXParenListInitExpr, "(as...)"),
            ],
            &[
                (ExprKind::CXXFunctionalCastExpr, "T(as...)"),
                (ExprKind::CXXParenListInitExpr, "T(as...)"),
            ],
            &[(ExprKind::CXXTemporaryObjectExpr, "T(as...)")],
        ],
    );
    check(
        "t_dep_arg",
        &[(ExprKind::CXXUnresolvedConstructExpr, "A(u, b)")],
        &[&[
            (ExprKind::CXXFunctionalCastExpr, "A(u, b)"),
            (ExprKind::CXXParenListInitExpr, "(u, b)"),
        ]],
    );
    check(
        "t_nested_ty",
        &[(ExprKind::CXXUnresolvedConstructExpr, "typename W::type(a, b)")],
        &[&[
            (ExprKind::CXXFunctionalCastExpr, "typename W::type(a, b)"),
            (ExprKind::CXXParenListInitExpr, "(a, b)"),
        ]],
    );
    check(
        "t_ctad",
        &[(ExprKind::CXXUnresolvedConstructExpr, "Pair(a, b)")],
        &[&[
            (ExprKind::CXXFunctionalCastExpr, "Pair(a, b)"),
            (ExprKind::CXXParenListInitExpr, "(a, b)"),
        ]],
    );
}

fn parse_src_std(src: &str, std: kiln_lex::Std) -> Parsed {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { std, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source has errors: {:?}", sink.take());
    drop(engine);
    Parsed { sm, interner, tu }
}

enum WalkItem {
    Stmt(kiln_ast::StmtId),
    Decl(kiln_ast::DeclId),
    Expr(kiln_ast::ExprId),
}

fn push_stmt_children(ast: &kiln_ast::Ast, s: kiln_ast::StmtId, stack: &mut Vec<WalkItem>) {
    use kiln_ast::stmt::StmtKind;
    match ast.stmts.get(s).kind() {
        StmtKind::CompoundStmt => {
            let list: Vec<_> =
                ast.lists.iter::<kiln_ast::StmtId>(ast.stmts.compound_body(s)).collect();
            stack.extend(list.into_iter().rev().map(WalkItem::Stmt));
        }
        StmtKind::DeclStmt => {
            let list: Vec<_> =
                ast.lists.iter::<kiln_ast::DeclId>(ast.stmts.decl_stmt_decls(s)).collect();
            stack.extend(list.into_iter().rev().map(WalkItem::Decl));
        }
        StmtKind::ExprStmt => stack.push(WalkItem::Expr(ast.stmts.expr_stmt_expr(s))),
        StmtKind::ReturnStmt => {
            if let Some(e) = ast.stmts.return_value(s) {
                stack.push(WalkItem::Expr(e));
            }
        }
        StmtKind::CXXExpansionStmt => {
            let x = *ast.stmts.expansion_data(s);
            let mut items: Vec<WalkItem> = x.init.into_iter().map(WalkItem::Stmt).collect();
            items.push(WalkItem::Decl(x.decl));
            items.extend(ast.lists.iter::<kiln_ast::ExprId>(x.exprs).map(WalkItem::Expr));
            items.extend(x.range_init.into_iter().map(WalkItem::Expr));
            items.push(WalkItem::Stmt(x.body));
            items.extend(ast.lists.iter::<kiln_ast::StmtId>(x.prelude).map(WalkItem::Stmt));
            items.extend(ast.lists.iter::<kiln_ast::StmtId>(x.expansions).map(WalkItem::Stmt));
            stack.extend(items.into_iter().rev());
        }
        _ => {}
    }
}

/// Every expression inside a function body, including all expressions inside
/// an expanded `CXXExpansionStmt`'s `prelude` and `expansions` (and any
/// `BindingDecl` expressions or holding variable initializers).
fn all_body_exprs(ast: &kiln_ast::Ast, root: kiln_ast::StmtId) -> Vec<kiln_ast::ExprId> {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;

    let mut out = Vec::new();
    let mut seen_e = kiln_source::fx::FxHashSet::default();
    let mut seen_d = kiln_source::fx::FxHashSet::default();
    let mut seen_s = kiln_source::fx::FxHashSet::default();
    let mut stack = vec![WalkItem::Stmt(root)];
    let mut kids = Vec::new();
    while let Some(it) = stack.pop() {
        match it {
            WalkItem::Stmt(s) if seen_s.insert(s) => push_stmt_children(ast, s, &mut stack),
            WalkItem::Decl(d) if seen_d.insert(d) => {
                if let Some(v) = ast.decls.var(d) {
                    if let Some(list) = ast.decls.decomp_bindings(d) {
                        let bs: Vec<_> = ast.lists.iter::<kiln_ast::DeclId>(list).collect();
                        stack.extend(bs.into_iter().rev().map(WalkItem::Decl));
                    }
                    if let Some(init) = v.init {
                        stack.push(WalkItem::Expr(init));
                    }
                } else if ast.decls.get(d).kind() == DeclKind::Binding {
                    if let Some(e) = ast.decls.binding_expr(d) {
                        stack.push(WalkItem::Expr(e));
                    }
                    if let Some(h) = ast.decls.binding_var(d) {
                        stack.push(WalkItem::Decl(h));
                    }
                } else if let Some(sa) = ast.decls.static_assert(d) {
                    if let Some(msg) = sa.message {
                        stack.push(WalkItem::Expr(msg));
                    }
                    stack.push(WalkItem::Expr(sa.cond));
                }
            }
            WalkItem::Expr(e) if seen_e.insert(e) => {
                out.push(e);
                match ast.exprs.get(e).kind() {
                    ExprKind::CXXRewrittenBinaryOperator => {
                        stack.push(WalkItem::Expr(ast.exprs.rewritten_semantic(e)));
                    }
                    ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr => {}
                    _ => {
                        kids.clear();
                        ast.exprs.children_into(e, &ast.lists, &mut kids);
                        stack.extend(kids.iter().rev().copied().map(WalkItem::Expr));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

const REWRITTEN_SRC: &str = r"
struct R { int r; };
struct X { int i; };
struct Y { int j; };
bool operator<(R, int);
bool operator>(R, int);
bool operator<=(R, int);
bool operator>=(R, int);
bool operator<(int, R);
bool operator>(int, R);
bool operator<=(int, R);
bool operator>=(int, R);
R operator<=>(int, R);
R operator<=>(X, X);
R operator<=>(X, Y);
R operator<=>(X, int);

struct Z { int k; };
int operator<=>(Z, Z);
int operator<=>(Z, Y);

struct E { int v; };
bool operator==(E, E);
bool operator==(E, Y);

struct Zero { consteval Zero(int) {} };
struct S { int s; };
bool operator<(S, Zero);
bool operator<(Zero, S);
S operator<=>(S, S);
S operator<=>(S, Y);

struct M {
  int v;
  R operator<=>(const M&) const;
  bool operator==(const M&) const;
};

struct ConvR {
  int r;
  operator int() const;
};
struct C { int v; };
ConvR operator<=>(C, C);

struct D {
  int r;
  ~D();
};
bool operator<(const D&, int);
bool operator<(int, const D&);
struct DT { int v; };
D operator<=>(DT, DT);
D operator<=>(DT, Y);

bool f_lt(X a, X b) { return a < b; }
bool f_gt(X a, X b) { return a > b; }
bool f_le(X a, X b) { return a <= b; }
bool f_ge(X a, X b) { return a >= b; }
bool f_rev_lt_lit(X a) { return 0 < a; }
bool f_rev_lt_xy(Y b, X a) { return b < a; }
R f_rev_sp_xy(Y b, X a) { return b <=> a; }
bool f_builtin_lt(Z a, Z b) { return a < b; }
bool f_builtin_rev_lt(Y b, Z a) { return b < a; }
bool f_ne(E a, E b) { return a != b; }
bool f_rev_ne(Y b, E a) { return b != a; }
bool f_rev_eq(Y b, E a) { return b == a; }
bool f_zero_tag(S a, S b) { return a < b; }
bool f_rev_zero_tag(Y b, S a) { return b < a; }
bool f_member_lt(M a, M b) { return a < b; }
bool f_member_ne(M a, M b) { return a != b; }
bool f_conv_r(C a, C b) { return a < b; }
bool f_dt_lt(DT a, DT b) { return a < b; }
bool f_dt_rev_lt(Y b, DT a) { return b < a; }

template <class T, class U>
bool f_tmpl_lt(T a, U b) { return a < b; }
bool f_tmpl_use(X a, X b, Y y) { return f_tmpl_lt(a, b) && f_tmpl_lt(y, a); }
";

fn fn_body_extents(
    p: &Parsed,
    tree: &WrittenExtents<'_>,
    client: &ExprExtents<'_>,
    name: &str,
) -> Vec<(kiln_ast::expr::ExprKind, Option<String>)> {
    use kiln_ast::decl::DeclKind;
    let ast = &p.tu.ast;
    let d = (1..=ast.decls.len())
        .map(|i| kiln_ast::DeclId::new(u32::try_from(i).unwrap()))
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Function
                && ast.spec_info(d).is_none()
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|id| p.interner.as_str(id) == name)
        })
        .unwrap_or_else(|| panic!("missing function {name}"));
    let body = ast.decls.function(d).and_then(|f| f.body).expect("body");
    all_body_exprs(ast, body)
        .into_iter()
        .map(|e| {
            let txt = client
                .written_range(e)
                .map(|(f, b, end)| p.sm.text(f)[b as usize..end as usize].to_owned());
            assert_eq!(
                tree.get(e).is_some(),
                txt.is_some(),
                "{name}: tree vs client mismatch on {:?}: tree={:?} client={txt:?}",
                ast.exprs.get(e).kind(),
                tree.get(e),
            );
            (ast.exprs.get(e).kind(), txt)
        })
        .collect()
}

fn check_overloaded_spaceship_rewrites(
    p: &Parsed,
    tree: &WrittenExtents<'_>,
    client: &ExprExtents<'_>,
) {
    use kiln_ast::expr::ExprKind;
    for (name, full, op_tok, has_written_zero) in [
        ("f_lt", "a < b", "<", false),
        ("f_gt", "a > b", ">", false),
        ("f_le", "a <= b", "<=", false),
        ("f_ge", "a >= b", ">=", false),
        ("f_rev_lt_lit", "0 < a", "<", true),
        ("f_rev_lt_xy", "b < a", "<", false),
        ("f_rev_sp_xy", "b <=> a", "<=>", false),
        ("f_zero_tag", "a < b", "<", false),
        ("f_rev_zero_tag", "b < a", "<", false),
        ("f_member_lt", "a < b", "<", false),
        ("f_dt_lt", "a < b", "<", false),
        ("f_dt_rev_lt", "b < a", "<", false),
    ] {
        let nodes = fn_body_extents(p, tree, client, name);
        assert!(
            nodes
                .iter()
                .any(|(k, t)| *k == ExprKind::CXXRewrittenBinaryOperator
                    && t.as_deref() == Some(full)),
            "{name}: missing CXXRewrittenBinaryOperator {full:?} in {nodes:#?}"
        );
        let op_calls: Vec<_> =
            nodes.iter().filter(|(k, _)| *k == ExprKind::CXXOperatorCallExpr).collect();
        assert_eq!(op_calls.len(), 2, "{name}: expected 2 CXXOperatorCallExprs: {nodes:#?}");
        for (_, t) in &op_calls {
            assert_eq!(t.as_deref(), Some(full), "{name}: CXXOperatorCallExpr wrong: {nodes:#?}");
        }
        assert!(
            !nodes.iter().any(|(_, t)| t.as_deref() == Some(op_tok)),
            "{name}: synthesized 0 got operator token {op_tok:?}: {nodes:#?}"
        );
        let int_lits: Vec<_> =
            nodes.iter().filter(|(k, _)| *k == ExprKind::IntegerLiteral).collect();
        assert!(int_lits.iter().any(|(_, t)| t.is_none()), "{name}: synthesized 0 must be None");
        if has_written_zero {
            assert!(
                int_lits.iter().any(|(_, t)| t.as_deref() == Some("0")),
                "{name}: written 0 must keep extent \"0\": {nodes:#?}"
            );
        } else {
            assert!(int_lits.iter().all(|(_, t)| t.is_none()), "{name}: only synthesized 0");
        }
    }
}

#[test]
fn rewritten_comparison_semantic_forms_cover_written_extent() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;

    let p = parse_src_std(REWRITTEN_SRC, kiln_lex::Std::Cxx20);
    let ast = &p.tu.ast;
    let tree = WrittenExtents::new(ast);
    let client = ExprExtents::new(ast, &p.sm, &p.interner, LexOptions::new(kiln_lex::Std::Cxx20));

    let dump = client.dump();
    assert!(!dump.contains("\t!\t"), "unmapped line in dump:\n{dump}");

    check_overloaded_spaceship_rewrites(&p, &tree, &client);

    for (name, full) in
        [("f_builtin_lt", "a < b"), ("f_builtin_rev_lt", "b < a"), ("f_conv_r", "a < b")]
    {
        let nodes = fn_body_extents(&p, &tree, &client, name);
        assert!(
            nodes.iter().any(|(k, t)| *k == ExprKind::BinaryOperator && t.as_deref() == Some(full)),
            "{name}: outer BinaryOperator must be {full:?}: {nodes:#?}"
        );
        assert!(
            nodes
                .iter()
                .any(|(k, t)| *k == ExprKind::CXXOperatorCallExpr && t.as_deref() == Some(full)),
            "{name}: inner CXXOperatorCallExpr must be {full:?}: {nodes:#?}"
        );
        assert!(
            nodes.iter().filter(|(k, _)| *k == ExprKind::IntegerLiteral).all(|(_, t)| t.is_none()),
            "{name}: synthesized 0 must be None: {nodes:#?}"
        );
        assert!(!nodes.iter().any(|(_, t)| t.as_deref() == Some("<")));
    }

    for (name, full, expect_unary) in [
        ("f_ne", "a != b", true),
        ("f_rev_ne", "b != a", true),
        ("f_rev_eq", "b == a", false),
        ("f_member_ne", "a != b", true),
    ] {
        let nodes = fn_body_extents(&p, &tree, &client, name);
        assert!(
            nodes
                .iter()
                .any(|(k, t)| *k == ExprKind::CXXRewrittenBinaryOperator
                    && t.as_deref() == Some(full)),
            "{name}: missing CXXRewrittenBinaryOperator {full:?}: {nodes:#?}"
        );
        if expect_unary {
            assert!(
                nodes
                    .iter()
                    .any(|(k, t)| *k == ExprKind::UnaryOperator && t.as_deref() == Some(full)),
                "{name}: UnaryOperator must be {full:?}: {nodes:#?}"
            );
        }
        assert!(
            nodes
                .iter()
                .any(|(k, t)| *k == ExprKind::CXXOperatorCallExpr && t.as_deref() == Some(full)),
            "{name}: inner CXXOperatorCallExpr must be {full:?}: {nodes:#?}"
        );
    }

    let tmpl = (1..=ast.decls.len())
        .map(|i| kiln_ast::DeclId::new(u32::try_from(i).unwrap()))
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|id| p.interner.as_str(id) == "f_tmpl_lt")
        })
        .expect("f_tmpl_lt");
    let specs = ast.templates.specs_of(tmpl);
    assert_eq!(specs.len(), 2, "expected 2 specializations of f_tmpl_lt");
    for &sp in specs {
        let body = ast.decls.function(sp).and_then(|f| f.body).expect("spec body");
        let nodes: Vec<_> = all_body_exprs(ast, body)
            .into_iter()
            .map(|e| {
                (
                    ast.exprs.get(e).kind(),
                    client
                        .written_range(e)
                        .map(|(f, b, end)| p.sm.text(f)[b as usize..end as usize].to_owned()),
                )
            })
            .collect();
        let op_calls: Vec<_> =
            nodes.iter().filter(|(k, _)| *k == ExprKind::CXXOperatorCallExpr).collect();
        assert_eq!(op_calls.len(), 2, "spec {sp:?}: {nodes:#?}");
        for (_, t) in op_calls {
            assert_eq!(t.as_deref(), Some("a < b"), "spec {sp:?}: {nodes:#?}");
        }
        assert!(
            nodes.iter().filter(|(k, _)| *k == ExprKind::IntegerLiteral).all(|(_, t)| t.is_none()),
            "spec {sp:?}: synthesized 0 must be None: {nodes:#?}"
        );
    }
}

const EXPANSION_SRC: &str = r"
namespace std {
  template <class T> struct tuple_size;
  template <unsigned long I, class T> struct tuple_element;
}
struct TupleLike { int a; double b; };
template <> struct std::tuple_size<TupleLike> { static constexpr unsigned long value = 2; };
template <> struct std::tuple_element<0, TupleLike> { using type = int; };
template <> struct std::tuple_element<1, TupleLike> { using type = double; };
template <unsigned long I> constexpr auto& get(TupleLike& t) {
  if constexpr (I == 0) return t.a; else return t.b;
}

struct Pair { int x; double y; };
struct S { int v; S(int x) : v(x) {} };
struct Range {
  int data[2];
  constexpr const int* begin() const { return data; }
  constexpr const int* end() const { return data + 2; }
};

void non_tmpl_enum() {
  template for (auto e : {1, 2}) { (void)e; }
}
void non_tmpl_enum_braced() {
  template for (S e : {{1}, {2}}) { (void)e; }
}
void non_tmpl_enum_empty() {
  template for (auto e : {}) { (void)e; }
}
void non_tmpl_iter(Range r) {
  template for (auto e : r) { (void)e; }
}
void non_tmpl_iter_arr() {
  constexpr int arr[2] = {10, 20};
  template for (constexpr auto e : arr) { (void)e; }
}
void non_tmpl_destr_lval(Pair p) {
  template for (auto e : p) { (void)e; }
}
void non_tmpl_destr_prval() {
  template for (auto e : Pair{1, 2.0}) { (void)e; }
}
void non_tmpl_destr_tuple(TupleLike t) {
  template for (auto e : t) { (void)e; }
}
void non_tmpl_nested(Range r) {
  template for (auto a : {1, 2}) {
    template for (auto b : r) { (void)a; (void)b; }
  }
}

template <class T>
void tmpl_enum() {
  template for (auto e : {1, 2}) { (void)e; }
}
template <class T>
void tmpl_iter(Range r) {
  template for (auto e : r) { (void)e; }
}
template <class T>
void tmpl_destr(Pair p, TupleLike t) {
  template for (auto e : p) { (void)e; }
  template for (auto e : Pair{3, 4.0}) { (void)e; }
  template for (auto e : t) { (void)e; }
}
void use(Range r, Pair p, TupleLike t) {
  tmpl_enum<int>();
  tmpl_iter<int>(r);
  tmpl_destr<int>(p, t);
}
";

fn check_expansion_body(
    p: &Parsed,
    tree: &WrittenExtents<'_>,
    client: &ExprExtents<'_>,
    name: &str,
    body: kiln_ast::StmtId,
) {
    use kiln_ast::expr::ExprKind;
    let ast = &p.tu.ast;
    let nodes: Vec<_> = all_body_exprs(ast, body)
        .into_iter()
        .map(|e| {
            let txt = client
                .written_range(e)
                .map(|(f, b, end)| p.sm.text(f)[b as usize..end as usize].to_owned());
            assert_eq!(
                tree.get(e).is_some(),
                txt.is_some(),
                "{name}: tree vs client mismatch on {:?}",
                ast.exprs.get(e).kind()
            );
            (ast.exprs.get(e).kind(), txt)
        })
        .collect();
    for (k, t) in &nodes {
        if let Some(txt) = t {
            assert_ne!(txt, ":", "{name}: fake `:` extent on {k:?} in {nodes:#?}");
            assert!(
                !txt.contains(" : "),
                "{name}: extent crosses `:` on {k:?}: {txt:?} in {nodes:#?}"
            );
        }
    }
    match name {
        "non_tmpl_enum" | "tmpl_enum" => {
            assert!(
                nodes
                    .iter()
                    .any(|(k, t)| *k == ExprKind::IntegerLiteral && t.as_deref() == Some("1"))
            );
            assert!(
                nodes
                    .iter()
                    .any(|(k, t)| *k == ExprKind::IntegerLiteral && t.as_deref() == Some("2"))
            );
        }
        "non_tmpl_enum_braced" => {
            assert!(
                nodes
                    .iter()
                    .any(|(k, t)| *k == ExprKind::CXXConstructExpr && t.as_deref() == Some("{1}"))
            );
        }
        "non_tmpl_iter" | "tmpl_iter" => {
            assert!(
                nodes
                    .iter()
                    .filter(|(k, _)| *k == ExprKind::IntegerLiteral)
                    .all(|(_, t)| t.is_none()),
                "{name}: synthesized iterating index literals must be None: {nodes:#?}"
            );
            assert!(
                nodes.iter().any(|(k, t)| *k == ExprKind::DeclRefExpr && t.as_deref() == Some("r"))
            );
        }
        "non_tmpl_destr_prval" => {
            assert!(
                nodes
                    .iter()
                    .filter(|(k, _)| *k == ExprKind::CXXStaticCastExpr)
                    .all(|(_, t)| t.is_none()),
                "{name}: synthesized CXXStaticCastExpr must be None: {nodes:#?}"
            );
            assert!(nodes.iter().any(|(k, t)| *k == ExprKind::CXXFunctionalCastExpr
                && t.as_deref() == Some("Pair{1, 2.0}")));
        }
        "non_tmpl_destr_lval" | "non_tmpl_destr_tuple" => {
            let want = if name == "non_tmpl_destr_lval" { "p" } else { "t" };
            assert!(
                nodes
                    .iter()
                    .any(|(k, t)| *k == ExprKind::DeclRefExpr && t.as_deref() == Some(want))
            );
        }
        _ => {}
    }
}

#[test]
fn expansion_statement_expression_extents() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;

    let p = parse_src_std(EXPANSION_SRC, kiln_lex::Std::Cxx26);
    let ast = &p.tu.ast;
    let tree = WrittenExtents::new(ast);
    let client = ExprExtents::new(ast, &p.sm, &p.interner, LexOptions::new(kiln_lex::Std::Cxx26));

    let dump = client.dump();
    assert!(!dump.contains("\t!\t"), "unmapped line in dump:\n{dump}");
    let written: Vec<(ExprKind, Option<String>)> = written_exprs(ast)
        .into_iter()
        .map(|e| {
            (
                ast.exprs.get(e).kind(),
                client
                    .written_range(e)
                    .map(|(f, b, end)| p.sm.text(f)[b as usize..end as usize].to_owned()),
            )
        })
        .collect();
    let selects: Vec<_> =
        written.iter().filter(|(k, _)| *k == ExprKind::CXXExpansionSelectExpr).collect();
    assert!(
        selects.len() >= 15,
        "expected CXXExpansionSelectExpr from both non-template and template patterns, got {}",
        selects.len()
    );
    assert!(selects.iter().all(|(_, t)| t.is_none()), "CXXExpansionSelectExpr must be None");
    for (k, t) in &written {
        if let Some(txt) = t {
            assert_ne!(txt, ":", "fake `:` extent on {k:?}");
            assert!(!txt.contains(" : "), "extent crosses `:` on {k:?}: {txt:?}");
        }
    }
    let count_written = |k: ExprKind, want: &str| -> usize {
        written.iter().filter(|(ek, t)| *ek == k && t.as_deref() == Some(want)).count()
    };
    assert_eq!(count_written(ExprKind::CStyleCastExpr, "(void)e"), 13);
    assert_eq!(count_written(ExprKind::CStyleCastExpr, "(void)a"), 1);
    assert_eq!(count_written(ExprKind::CStyleCastExpr, "(void)b"), 1);
    assert!(count_written(ExprKind::DeclRefExpr, "r") >= 3);

    for i in 1..=ast.decls.len() {
        let d = kiln_ast::DeclId::new(u32::try_from(i).unwrap());
        if ast.decls.get(d).kind() != DeclKind::Function {
            continue;
        }
        let Some(body) = ast.decls.function(d).and_then(|f| f.body) else { continue };
        let name = ast.decls.get(d).name().as_ident().map_or("", |id| p.interner.as_str(id));
        if name.starts_with("non_tmpl_") || name.starts_with("tmpl_") {
            check_expansion_body(&p, &tree, &client, name, body);
        }
    }
}

#[test]
fn structured_binding_pack_extents_survive_instantiation() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;
    use kiln_ast::stmt::StmtKind;

    let src = r"
struct P { int a, b; };
template<class T> int g(T t) {
    auto [...xs] = t;
    return xs...[0] * 2 + (xs + ...);
}
int h() { return g(P{1, 2}); }
";
    let p = parse_src_std(src, kiln_lex::Std::Cxx26);
    let ast = &p.tu.ast;
    let client = ExprExtents::new(ast, &p.sm, &p.interner, LexOptions::new(kiln_lex::Std::Cxx26));
    let range_text = |e: kiln_ast::ExprId| -> Option<String> {
        client.written_range(e).map(|(f, b, end)| p.sm.text(f)[b as usize..end as usize].to_owned())
    };

    let g_tmpl = (1..=ast.decls.len())
        .map(|i| kiln_ast::DeclId::new(u32::try_from(i).unwrap()))
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                && ast.decls.get(d).name().as_ident().is_some_and(|id| p.interner.as_str(id) == "g")
        })
        .expect("FunctionTemplate g");
    let g_specs = ast.templates.specs_of(g_tmpl);
    assert_eq!(g_specs.len(), 1, "expected exactly one g<P> specialization");
    let g_body = ast.decls.function(g_specs[0]).and_then(|f| f.body).expect("g<P> body");
    let ret = ast
        .lists
        .iter::<kiln_ast::StmtId>(ast.stmts.compound_body(g_body))
        .find(|&s| ast.stmts.get(s).kind() == StmtKind::ReturnStmt)
        .expect("ReturnStmt in g<P>");
    let ret_nodes: Vec<(ExprKind, Option<String>)> = all_body_exprs(ast, ret)
        .into_iter()
        .map(|e| (ast.exprs.get(e).kind(), range_text(e)))
        .collect();
    assert!(
        ret_nodes.iter().all(|(_, t)| t.is_some()),
        "every expression in g<P>'s return must have a written extent, got {ret_nodes:#?}"
    );
    let xs_refs = ret_nodes
        .iter()
        .filter(|(k, t)| {
            *k == ExprKind::DeclRefExpr && t.as_deref().is_some_and(|s| s.starts_with("xs"))
        })
        .count();
    assert_eq!(xs_refs, 3, "expected 3 written `xs` refs in return expr, got {ret_nodes:#?}");
    assert!(
        ret_nodes.iter().any(|(k, t)| {
            *k == ExprKind::BinaryOperator && t.as_deref() == Some("xs...[0] * 2")
        }),
        "expected `xs...[0] * 2` in g<P>, got {ret_nodes:#?}"
    );
    assert!(
        ret_nodes.iter().any(|(k, t)| {
            *k == ExprKind::BinaryOperator && t.as_deref() == Some("xs...[0] * 2 + (xs + ...)")
        }),
        "expected full return expr in g<P>, got {ret_nodes:#?}"
    );
}

#[test]
fn expansion_stmt_non_compound_decl_body_expr_extents() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;
    use kiln_ast::stmt::StmtKind;

    let src = r"
constexpr int arr[] = {1, 2};
void f() { template for (constexpr auto e : arr) static_assert(e > 0); }

struct IR {
    int a[2] = {1, 2};
    constexpr const int *begin() const { return a; }
    constexpr const int *end() const { return a + 2; }
};
void f_iter() { template for (constexpr auto e : IR{}) static_assert(e > 0); }

struct Q { int a, b; };
void k(Q q) { int s = 0; template for (auto e : q) int y = (s += e); }
";
    let p = parse_src_std(src, kiln_lex::Std::Cxx26);
    let ast = &p.tu.ast;
    let client = ExprExtents::new(ast, &p.sm, &p.interner, LexOptions::new(kiln_lex::Std::Cxx26));
    let range_text = |e: kiln_ast::ExprId| -> Option<String> {
        client.written_range(e).map(|(f, b, end)| p.sm.text(f)[b as usize..end as usize].to_owned())
    };

    let mut checked = 0usize;
    for i in 1..=ast.decls.len() {
        let d = kiln_ast::DeclId::new(u32::try_from(i).unwrap());
        if ast.decls.get(d).kind() != DeclKind::Function {
            continue;
        }
        let name = ast.decls.get(d).name().as_ident().map_or("", |id| p.interner.as_str(id));
        let Some(body) = ast.decls.function(d).and_then(|f| f.body) else { continue };
        let (prefix_len, want_kind, want_text) = match name {
            "f" => (1, ExprKind::BinaryOperator, "e > 0"),
            "f_iter" => (2, ExprKind::BinaryOperator, "e > 0"),
            "k" => (1, ExprKind::CompoundAssignOperator, "s += e"),
            _ => continue,
        };
        checked += 1;
        let exp = ast
            .lists
            .iter::<kiln_ast::StmtId>(ast.stmts.compound_body(body))
            .find(|&s| ast.stmts.get(s).kind() == StmtKind::CXXExpansionStmt)
            .expect("CXXExpansionStmt");
        let exps: Vec<_> =
            ast.lists.iter::<kiln_ast::StmtId>(ast.stmts.expansion_data(exp).expansions).collect();
        assert_eq!(exps.len(), 2, "{name}: expected 2 expansions");
        for comp in exps {
            let inner: Vec<_> =
                ast.lists.iter::<kiln_ast::StmtId>(ast.stmts.compound_body(comp)).collect();
            assert_eq!(inner.len(), prefix_len + 1, "{name}: unexpected inner stmt count");
            for &synth in &inner[..prefix_len] {
                for e in all_body_exprs(ast, synth) {
                    assert_eq!(range_text(e), None, "{name}: synthesized init must be None");
                }
            }
            let body_nodes: Vec<_> = all_body_exprs(ast, inner[prefix_len])
                .into_iter()
                .map(|e| (ast.exprs.get(e).kind(), range_text(e)))
                .collect();
            assert!(
                body_nodes.iter().any(|(k, t)| *k == want_kind && t.as_deref() == Some(want_text)),
                "{name}: expected {want_text:?} in body DeclStmt, got {body_nodes:#?}"
            );
        }
    }
    assert_eq!(checked, 3, "expected f, f_iter, and k to be checked");
}

/// WP-5461: lambdas in instantiated bodies. A tooling client's repro
/// (`f`: a lambda written as a call argument whose non-dependent call names
/// the lambda's own parameters) and its variants: a generic lambda, a
/// by-copy and an init-capture, a nested lambda, a lambda in a member
/// function of a class template, one in a discarded `if constexpr` branch
/// (and one in the kept branch), one in a default member initializer of a
/// class template, and lambdas nested in generic lambdas (`p_gg`, `p_ggg`),
/// rebuilt once per enclosing rebuild.
const LAMBDA_BODIES: &str = r"
int g(int, int);
template <class A, class F> int h(A &&a, F fn) { return fn(a[0], a[5]); }

template <class R> int f(R &&r) { return h(r, [](int a, int b) { return g(a, b); }); }

template <class R> int f_generic(R &&r) { return h(r, [](auto a, int b) { return g(a, b); }); }

template <class R> int f_captures(R &&r) {
  int c = r[1];
  return h(r, [c, d = r[2]](int a, int b) { return g(a, b) + g(c, d); });
}

template <class R> int f_nested(R &&r) {
  return h(r, [](int a, int b) { return [a](int x) { return g(a, x); }(b); });
}

template <class T> struct K {
  int m(int (&x)[6]) { return h(x, [](int a, int b) { return g(a, b); }); }
};

template <class R> int f_discarded(R &&r) {
  if constexpr (sizeof(R) == 1) {
    return h(r, [](int a, int b) { return g(a, b); });
  } else {
    return h(r, [](int a, int b) { return g(b, a); });
  }
}

template <class T> struct Dmi {
  int (*p)(int, int) = [](int a, int b) { return g(a, b); };
};

template <class R> int p_gg(R &&r) {
  return h(r, [](auto a, auto b) { return [](auto x, int y) { return g(x, y); }(a, b); });
}

template <class R> int p_ggg(R &&r) {
  return h(r, [](auto a, auto b) {
    return [](auto x, auto y) { return [](auto s, int t) { return g(s, t); }(x, y); }(a, b);
  });
}

int u(int (&x)[6]) {
  Dmi<int> d;
  return f(x) + f_generic(x) + f_captures(x) + f_nested(x) + K<int>().m(x) + f_discarded(x)
         + d.p(1, 2) + p_gg(x) + p_ggg(x);
}
";

fn parse_src_with(src: &str, opts: &ParseOptions) -> Parsed {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "the source has errors: {:?}", sink.take());
    drop(engine);
    Parsed { sm, interner, tu }
}

/// The statements of `body` in pre-order (compound, declaration, expression,
/// `return` and `if` statements; a lambda's body is its own).
fn body_stmts(ast: &kiln_ast::Ast, body: kiln_ast::StmtId) -> Vec<kiln_ast::StmtId> {
    use kiln_ast::stmt::StmtKind;
    let mut out = Vec::new();
    let mut stack = vec![body];
    while let Some(s) = stack.pop() {
        out.push(s);
        match ast.stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                let list: Vec<_> =
                    ast.lists.iter::<kiln_ast::StmtId>(ast.stmts.compound_body(s)).collect();
                stack.extend(list.into_iter().rev());
            }
            StmtKind::IfStmt => {
                let i = *ast.stmts.if_data(s);
                stack.extend(i.els);
                stack.extend(i.then);
                stack.extend(i.init);
            }
            StmtKind::DeclStmt | StmtKind::ExprStmt | StmtKind::ReturnStmt => {}
            other => panic!("unexpected statement kind in a lambda body: {other:?}"),
        }
    }
    out
}

/// The call operator bodies of lambda `l`: its call operator's and, for a
/// generic lambda, each specialization's of its call operator template.
fn call_op_bodies(
    ast: &kiln_ast::Ast,
    l: kiln_ast::ids::LambdaId,
) -> Vec<(kiln_ast::DeclId, kiln_ast::StmtId)> {
    let data = ast.exprs.lambdas.get(l);
    let op = data.call_op.expect("call operator");
    let mut out = vec![(op, data.body.expect("lambda body"))];
    assert_eq!(ast.decls.function(op).and_then(|f| f.body), data.body, "call operator body");
    if let Some(t) = ast.described_template(op) {
        for &s in ast.templates.specs_of(t) {
            out.push((s, ast.decls.function(s).and_then(|f| f.body).expect("specialization body")));
        }
    }
    out
}

/// `(kind, text, shared)` of every expression of an instantiated call
/// operator body (and of the bodies of the lambdas written in it).
type LambdaBodyNodes = Vec<(kiln_ast::expr::ExprKind, Option<String>, bool)>;

/// The lambdas of one parse of [`LAMBDA_BODIES`] (or of
/// [`PACK_LAMBDA_TEMPLATES`]) that share a `[`.
struct LambdaCase {
    /// Their `LambdaId`s, in order: the written one is the first.
    ids: Vec<kiln_ast::ids::LambdaId>,
    /// How many of them the pack-length probe or the length sweep
    /// abandoned: no body, no `LambdaExpr`, an invalid closure.
    abandoned: usize,
    /// The nodes of each instantiated call operator body: per rebuilt
    /// closure, its call operator's, then each specialization's of a
    /// generic lambda's call operator template.
    bodies: Vec<LambdaBodyNodes>,
    /// The length of `kiln_ast::odr_uses::pattern_chain` of each body's
    /// call operator (the same order).
    chains: Vec<usize>,
    /// Per body (the same order), the written pattern nodes it has no
    /// node for, as `kind text` (a statement: `kind`).
    lost: Vec<Vec<String>>,
    /// Per body (the same order), the nodes of the gap WP-5465 closed
    /// ([`known_gap_wp5465`]): each rebuilt node with a gap extent, as
    /// `kind text`, then each pattern node with no node of its extent, as
    /// `lost kind text`.
    gaps: Vec<Vec<String>>,
}

/// What an instantiated lambda body may lose of its pattern `body`, and
/// the extra extents it may have (spec/ast.md §21.2): the expressions of an
/// expansion (a `PackExpansionExpr`'s `...`, and for an empty pack its
/// pattern operand; a fold's operands) and the expressions and statements
/// of an `if` branch (discarded); and
/// the extent of each fold's combinations (§21.2 *Fold expressions*:
/// first operand .. last operand).
type PackRule = (
    kiln_source::fx::FxHashSet<kiln_ast::ExprId>,
    kiln_source::fx::FxHashSet<kiln_ast::StmtId>,
    Vec<(kiln_source::Loc, kiln_source::Loc)>,
);

/// The [`PackRule`] of a pattern lambda's `body`.
fn pack_rule(ast: &kiln_ast::Ast, tree: &WrittenExtents<'_>, body: kiln_ast::StmtId) -> PackRule {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::stmt::StmtKind;
    let mut exprs = kiln_source::fx::FxHashSet::default();
    let mut stmts = kiln_source::fx::FxHashSet::default();
    let mut folds = Vec::new();
    for e in body_exprs(ast, body) {
        let kind = ast.exprs.get(e).kind();
        if matches!(kind, ExprKind::PackExpansionExpr | ExprKind::CXXFoldExpr) {
            exprs.extend(expr_subtree(ast, e));
        }
        if kind == ExprKind::CXXFoldExpr {
            let ext: Vec<_> =
                ast.exprs.children(e, &ast.lists).iter().filter_map(|&c| tree.get(c)).collect();
            if let (Some(b), Some(l)) =
                (ext.iter().map(|x| x.0).min(), ext.iter().map(|x| x.1).max())
            {
                folds.push((b, l));
            }
        }
    }
    for s in body_stmts(ast, body) {
        if ast.stmts.get(s).kind() == StmtKind::IfStmt {
            let i = *ast.stmts.if_data(s);
            for branch in i.then.into_iter().chain(i.els) {
                stmts.extend(body_stmts(ast, branch).into_iter().skip(1));
                exprs.extend(body_exprs(ast, branch));
            }
        }
    }
    (exprs, stmts, folds)
}

/// What [`known_gap_wp5465`] finds for one `int(sizeof...(ts))`: nothing.
/// Before WP-5465 the rebuilt literal and its conversion spanned `sizeof`
/// and no node spanned `sizeof...(ts)`; they now have its extent.
const KNOWN_GAP_WP5465_SIZEOF: &[&str] = &[];

/// What [`known_gap_wp5465`] finds for one `a + ts...[0]` (`ts` a function
/// parameter pack): nothing. Before WP-5465 the element spanned `ts` and cut
/// its parent to `a + ts`; they now have `ts...[0]` and `a + ts...[0]`.
const KNOWN_GAP_WP5465_PACK_INDEX: &[&str] = &[];

/// [`KNOWN_GAP_WP5465_PACK_INDEX`] for a pack index of a non-type template
/// parameter pack, `a + xs...[0]`: nothing. Before WP-5465 the element (the
/// substituted parameter) spanned `xs`.
const KNOWN_GAP_WP5465_NTTP_PACK_INDEX: &[&str] = &[];

/// The extents of the gap WP-5465 closed (spec/ast.md §21.2): before it, an
/// instantiated `sizeof...(pack)` (an `IntegerLiteral`, with its implicit
/// conversion) had the extent of its `sizeof` token only, and an
/// instantiated pack index (`ts...[0]`, the selected element, of a function
/// parameter pack or of a non-type template parameter pack) the extent of
/// the pack's name, as had the end of every parent ending with it
/// (`a + ts...[0]` was `a + ts`). For the pattern nodes `pat_nodes`: those
/// extents, and the pattern nodes they stood for; a rebuilt node with one
/// is listed as a gap, which the callers pin as none.
fn known_gap_wp5465(
    ast: &kiln_ast::Ast,
    tree: &WrittenExtents<'_>,
    pat_nodes: &[kiln_ast::ExprId],
) -> (
    kiln_source::fx::FxHashSet<(kiln_source::Loc, kiln_source::Loc)>,
    kiln_source::fx::FxHashSet<kiln_ast::ExprId>,
) {
    use kiln_ast::expr::ExprKind;
    let mut extents = kiln_source::fx::FxHashSet::default();
    let mut nodes = kiln_source::fx::FxHashSet::default();
    for &e in pat_nodes {
        let Some((first, last)) = tree.get(e) else { continue };
        match ast.exprs.get(e).kind() {
            ExprKind::SizeOfPackExpr => {
                extents.insert((first, first));
                nodes.extend(pat_nodes.iter().filter(|&&x| tree.get(x) == Some((first, last))));
            }
            ExprKind::PackIndexingExpr => {
                let pack = kiln_ast::ExprId::try_new(ast.exprs.get(e).a()).expect("pack");
                let (_, name_last) = tree.get(pack).expect("the pack's extent");
                for &x in pat_nodes {
                    if let Some((b, l)) = tree.get(x)
                        && l == last
                    {
                        extents.insert((b, name_last));
                        nodes.insert(x);
                    }
                }
            }
            _ => {}
        }
    }
    (extents, nodes)
}

/// Checks the lambdas of one parse of [`LAMBDA_BODIES`] (or of
/// [`PACK_LAMBDA_TEMPLATES`]): each instantiated closure's call operator
/// body (every specialization of a generic lambda's too) has, for every
/// expression and statement, the written extent of its pattern node (of an
/// expanded element, its pattern operand's; of a fold's combination, the
/// §21.2 fold extent), and (with `odr_uses`) `pattern_end` of its call
/// operator is the written closure's. A pattern node with no instantiated
/// node is one [`PackRule`] allows, listed in [`LambdaCase::lost`].
/// Returns the lambdas by the line and column of their `[`.
#[allow(clippy::too_many_lines, reason = "one check per clause of the contract")]
fn check_lambda_bodies(
    p: &Parsed,
    odr_uses: bool,
) -> std::collections::BTreeMap<(u32, u32), LambdaCase> {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::ids::LambdaId;
    use kiln_source::fx::{FxHashMap, FxHashSet};

    let ast = &p.tu.ast;
    let std = ParseOptions::default().std;
    let tree = WrittenExtents::new(ast);
    let client = ExprExtents::new(ast, &p.sm, &p.interner, LexOptions::new(std));
    let stmt_client = kiln_parse::StmtExtents::new(ast, &p.sm, &p.interner, LexOptions::new(std));
    let implicit_captures = implicit_capture_inits(ast);
    let text_of = |e: kiln_ast::ExprId| -> Option<String> {
        let (f, b, end) = client.written_range(e)?;
        Some(p.sm.text(f)[b as usize..end as usize].to_owned())
    };
    let mut lambda_exprs: FxHashMap<LambdaId, Vec<kiln_ast::ExprId>> = FxHashMap::default();
    for i in 1..=ast.exprs.len() {
        let e = kiln_ast::ExprId::new(u32::try_from(i).unwrap());
        if ast.exprs.get(e).kind() == ExprKind::LambdaExpr {
            lambda_exprs.entry(ast.exprs.lambda_id(e)).or_default().push(e);
        }
    }
    // A rebuilt lambda-expression keeps its pattern's `[`: the lambdas by
    // introducer, the parsed (pattern) one first.
    let mut by_intro: std::collections::BTreeMap<(u32, u32), Vec<LambdaId>> =
        std::collections::BTreeMap::default();
    for i in 1..=ast.exprs.lambdas.len() {
        let l = LambdaId::new(u32::try_from(i).unwrap());
        let lc = p.sm.line_col(ast.exprs.lambdas.get(l).lbracket).expect("`[` location");
        by_intro.entry((lc.line, lc.col)).or_default().push(l);
    }
    let mut out = std::collections::BTreeMap::new();
    let mut problems = Vec::new();
    for (&(line, col), ls) in &by_intro {
        let label = format!("lambda at {line}:{col}");
        let pat = ls[0];
        let pat_data = ast.exprs.lambdas.get(pat);
        let pat_op = pat_data.call_op.expect("pattern call operator");
        let pat_body = pat_data.body.expect("pattern body");
        let [pat_lambda] = lambda_exprs[&pat][..] else { panic!("{label}: one pattern node") };
        let pat_nodes = body_exprs(ast, pat_body);
        let pat_ids: FxHashSet<_> = pat_nodes.iter().copied().collect();
        let (may_lose, may_lose_stmts, folds) = pack_rule(ast, &tree, pat_body);
        let (gap_extents, gap_nodes) = known_gap_wp5465(ast, &tree, &pat_nodes);
        let mut pat_extents: FxHashSet<_> = pat_nodes.iter().filter_map(|&e| tree.get(e)).collect();
        pat_extents.extend(folds);
        let pat_stmt_list = body_stmts(ast, pat_body);
        let pat_stmt_ids: FxHashSet<_> = pat_stmt_list.iter().copied().collect();
        let pat_stmts: Vec<_> = pat_stmt_list
            .iter()
            .map(|&s| (ast.stmts.get(s).kind(), stmt_client.written_extent(s)))
            .collect();
        let group_ops: Vec<_> = ls
            .iter()
            .filter_map(|&l| ast.exprs.lambdas.get(l).call_op)
            .map(|op| ast.first(op))
            .collect();
        // The written closure's call operator ends every chain: its own is
        // empty.
        let pat_chain = kiln_ast::odr_uses::pattern_chain(ast, ast.first(pat_op));
        assert_eq!(pat_chain, vec![], "{label}: the written call operator's chain");
        let mut bodies = Vec::new();
        let mut chains = Vec::new();
        let mut lost = Vec::new();
        let mut gaps = Vec::new();
        let mut abandoned = 0;
        for &l in &ls[1..] {
            let data = ast.exprs.lambdas.get(l);
            // A closure the pack-length probe or the length sweep for an
            // empty pack started and abandoned: no body, no
            // lambda-expression, an invalid closure.
            if data.body.is_none() {
                abandoned += 1;
                assert!(!lambda_exprs.contains_key(&l), "{label}: an abandoned lambda's node");
                let closure = ast.decls.get(data.closure);
                assert!(closure.has(kiln_ast::decl::DeclFlags::INVALID), "{label}: abandoned");
                continue;
            }
            let op = data.call_op.expect("call operator");
            // The rebuilt lambda-expression has the pattern's written extent.
            let [lambda] = lambda_exprs[&l][..] else { panic!("{label}: one node per lambda") };
            assert_ne!(lambda, pat_lambda, "{label}: a lambda-expression is rebuilt");
            assert_eq!(tree.get(lambda), tree.get(pat_lambda), "{label}: lambda extent");
            assert_eq!(text_of(lambda), text_of(pat_lambda), "{label}: lambda text");
            // From the instantiated closure's call operator to the written
            // closure's: no `instantiated_from` link. With odr-use
            // recording, `pattern_step` goes back one rebuild level and
            // `pattern_end` (the last entry of `pattern_chain`) is the
            // written closure's call operator, however many rebuilds lie
            // between (a lambda in a generic lambda is rebuilt in the
            // rebuilt call operator template, then in its specialization).
            assert_eq!(ast.instantiated_from(op), None, "{label}: call operator link");
            assert_eq!(ast.instantiated_from(data.closure), None, "{label}: closure link");
            for (f, body) in call_op_bodies(ast, l) {
                // The bodies of all the rebuilt closures of this `[`.
                let at = format!("{label} body {}", bodies.len());
                let f1 = ast.first(f);
                let chain = kiln_ast::odr_uses::pattern_chain(ast, f1);
                let end = kiln_ast::odr_uses::pattern_end(ast, f1);
                if odr_uses && end != ast.first(pat_op) {
                    problems.push(format!(
                        "{at}: pattern_end {end:?} is not the written call operator {:?} \
                         (chain {chain:?})",
                        ast.first(pat_op)
                    ));
                }
                // The chain runs through this lambda's rebuilds only: each
                // entry is the call operator of a closure of the same `[`.
                if !chain.iter().all(|c| group_ops.contains(c)) {
                    problems.push(format!(
                        "{at}: chain {chain:?} leaves the call operators {group_ops:?}"
                    ));
                }
                // Without odr-use recording, a chain is a specialization's
                // link to its call operator template only.
                if !odr_uses && chain.len() != usize::from(f != op) {
                    problems.push(format!("{at}: chain {chain:?} without odr-use recording"));
                }
                chains.push(chain.len());
                let mut body_lost = Vec::new();
                let mut body_gaps = Vec::new();
                // Statements: rebuilt, each with its pattern statement's
                // extent, in the pattern's order; a pattern statement with
                // none is one of a discarded branch.
                let stmt_ids = body_stmts(ast, body);
                assert!(stmt_ids.iter().all(|s| !pat_stmt_ids.contains(s)), "{at}: rebuilt");
                let mut skipped = Vec::new();
                let mut next = 0;
                for s in stmt_ids {
                    let got = (ast.stmts.get(s).kind(), stmt_client.written_extent(s));
                    let Some(i) = pat_stmts[next..].iter().position(|x| *x == got) else {
                        problems.push(format!("{at}: statement {got:?} not a pattern's"));
                        continue;
                    };
                    skipped.extend(next..next + i);
                    next += i + 1;
                }
                skipped.extend(next..pat_stmts.len());
                for i in skipped {
                    let kind = pat_stmts[i].0;
                    if !may_lose_stmts.contains(&pat_stmt_list[i]) {
                        problems.push(format!("{at}: pattern statement {kind:?} lost"));
                    }
                    body_lost.push(format!("{kind:?}"));
                }
                // Expressions: shared, or rebuilt with a pattern node's extent.
                let mut nodes = LambdaBodyNodes::new();
                let mut seen_extents = FxHashSet::default();
                for e in body_exprs(ast, body) {
                    let kind = ast.exprs.get(e).kind();
                    let ext = tree.get(e);
                    assert_eq!(ext, client.written_extent(e), "{at} {kind:?}");
                    let shared = pat_ids.contains(&e);
                    nodes.push((kind, text_of(e), shared));
                    match ext {
                        Some(ext) => {
                            seen_extents.insert(ext);
                            if !pat_extents.contains(&ext) && gap_extents.contains(&ext) {
                                body_gaps.push(format!("{kind:?} {}", text_of(e).unwrap()));
                            } else if !pat_extents.contains(&ext) {
                                let lc = p.sm.line_col(ext.0);
                                problems.push(format!(
                                    "{at}: {kind:?} {:?} at {lc:?}: extent not a pattern node's",
                                    text_of(e)
                                ));
                            }
                        }
                        None if !is_legitimately_unwritten(ast, e, &implicit_captures) => {
                            let lc = p.sm.line_col(ast.exprs.get(e).loc());
                            problems.push(format!("{at}: {kind:?} at {lc:?} has no extent"));
                        }
                        None => {}
                    }
                }
                // ... and no written pattern node is lost but one the
                // pack rule allows.
                for &pe in &pat_nodes {
                    if let Some(ext) = tree.get(pe)
                        && !seen_extents.contains(&ext)
                    {
                        let what = format!(
                            "{:?} {}",
                            ast.exprs.get(pe).kind(),
                            text_of(pe).unwrap_or_default()
                        );
                        if may_lose.contains(&pe) {
                            body_lost.push(what);
                        } else if gap_nodes.contains(&pe) {
                            body_gaps.push(format!("lost {what}"));
                        } else {
                            problems.push(format!("{at}: pattern {what} has no instantiated node"));
                        }
                    }
                }
                bodies.push(nodes);
                lost.push(body_lost);
                gaps.push(body_gaps);
            }
        }
        out.insert(
            (line, col),
            LambdaCase { ids: ls.clone(), abandoned, bodies, chains, lost, gaps },
        );
    }
    assert!(problems.is_empty(), "lambda body extent discrepancies:\n{}", problems.join("\n"));
    out
}

/// Whether `bodies` (the instantiated call operator bodies of one lambda)
/// each hold the node `kind` `text`, shared with the pattern when `shared`.
fn assert_lambda_node(
    bodies: &[LambdaBodyNodes],
    which: &str,
    kind: kiln_ast::expr::ExprKind,
    text: &str,
    shared: bool,
) {
    assert!(!bodies.is_empty(), "{which}: no instantiated body");
    for (i, nodes) in bodies.iter().enumerate() {
        let found: Vec<_> =
            nodes.iter().filter(|(k, t, _)| *k == kind && t.as_deref() == Some(text)).collect();
        assert!(!found.is_empty(), "{which} body {i}: missing {kind:?} `{text}` in {nodes:?}");
        assert!(
            found.iter().all(|&&(_, _, s)| s == shared),
            "{which} body {i}: {kind:?} `{text}` shared={:?}, expected {shared}",
            found.iter().map(|(_, _, s)| s).collect::<Vec<_>>()
        );
    }
}

/// Pins the `pattern_chain` length of each instantiated call operator body
/// of [`LAMBDA_BODIES`], by `[`, and how many `LambdaData`s share a `[`.
fn assert_lambda_chains(
    name: &str,
    odr_uses: bool,
    lambdas: &std::collections::BTreeMap<(u32, u32), LambdaCase>,
) {
    // The `pattern_chain` length of each instantiated call operator
    // body, by `[`: with odr-use recording, one per rebuild level (a
    // generic lambda's specialization one more than its template);
    // without it, only a specialization's link to its template.
    let gen_chains = if odr_uses { [1, 2] } else { [0, 1] };
    let one = usize::from(odr_uses);
    let want_chains: &[((u32, u32), Vec<usize>)] = &[
        ((5, 47), vec![one]),
        ((7, 55), gen_chains.to_vec()),
        ((11, 15), vec![one]),
        ((15, 15), vec![one]),
        ((15, 41), vec![one]),
        ((19, 36), vec![one]),
        ((24, 17), vec![]),
        ((26, 17), vec![one]),
        ((31, 24), vec![one]),
        // `p_gg`: the outer generic lambda, then the lambda in it,
        // rebuilt in the rebuilt call operator template (one level),
        // then in its specialization `operator()<int, int>` (two
        // levels; its own specialization three).
        ((35, 15), gen_chains.to_vec()),
        ((35, 43), if odr_uses { vec![1, 2, 3] } else { vec![0, 0, 1] }),
        // `p_ggg`: one level deeper.
        ((39, 15), gen_chains.to_vec()),
        ((40, 12), if odr_uses { vec![1, 2, 3] } else { vec![0, 0, 1] }),
        ((40, 40), if odr_uses { vec![1, 2, 3, 4] } else { vec![0, 0, 0, 1] }),
    ];
    let got: Vec<_> = lambdas.iter().map(|(&k, c)| (k, c.chains.clone())).collect();
    assert_eq!(got, want_chains, "{name}: pattern_chain lengths by `[`");
    // Three `LambdaData`s share the `[` of the lambda in `p_gg`'s
    // generic lambda, four that of the innermost one in `p_ggg`.
    assert_eq!(lambdas[&(35, 43)].ids.len(), 3, "{name}: `p_gg`'s inner lambdas");
    assert_eq!(lambdas[&(40, 40)].ids.len(), 4, "{name}: `p_ggg`'s innermost lambdas");
}

#[test]
#[allow(clippy::too_many_lines, reason = "one block of pins per placement")]
fn instantiated_lambda_bodies_keep_pattern_written_extents() {
    use kiln_ast::expr::ExprKind::{CallExpr, DeclRefExpr, LambdaExpr, UnresolvedLookupExpr};

    let configs = [
        ("default", ParseOptions::default()),
        ("odr-uses", ParseOptions { odr_uses: true, ..ParseOptions::default() }),
        (
            "written-refs",
            ParseOptions { written_refs: true, odr_uses: true, ..ParseOptions::default() },
        ),
    ];
    let mut first_ids = None;
    for (name, opts) in configs {
        let p = parse_src_with(LAMBDA_BODIES, &opts);
        let ast = &p.tu.ast;
        let lambdas = check_lambda_bodies(&p, opts.odr_uses);
        let at = |line: u32, col: u32| -> &[LambdaBodyNodes] {
            let case = &lambdas[&(line, col)];
            assert!(case.ids.len() >= 2, "{name}: the lambda at {line}:{col} is not rebuilt");
            &case.bodies
        };
        assert_lambda_chains(name, opts.odr_uses, &lambdas);
        // The lambdas of a `[` are allocated in the same order whatever
        // the options: the written one (the end of every chain) first.
        // Nothing of a lambda body without packs or branches is lost, and
        // no probe abandons a closure.
        for (k, c) in &lambdas {
            assert!(c.lost.iter().all(Vec::is_empty), "{name}: {k:?} lost {:?}", c.lost);
            assert!(c.gaps.iter().all(Vec::is_empty), "{name}: {k:?} gaps {:?}", c.gaps);
            assert_eq!(c.abandoned, 0, "{name}: {k:?} abandoned");
        }
        let ids: Vec<_> = lambdas.values().map(|c| c.ids.clone()).collect();
        assert_eq!(first_ids.get_or_insert_with(|| ids.clone()), &ids, "{name}: LambdaIds");
        // The repro: in `f<int (&)[6]>`'s closure, `g(a, b)` and its
        // arguments are rebuilt (they name the rebuilt call operator's own
        // parameters), the name `g` is shared; each with the pattern's extent.
        let repro = at(5, 47);
        assert_eq!(repro.len(), 1, "{name}: one closure of `f`");
        assert_lambda_node(repro, name, CallExpr, "g(a, b)", false);
        assert_lambda_node(repro, name, DeclRefExpr, "a", false);
        assert_lambda_node(repro, name, DeclRefExpr, "b", false);
        assert_lambda_node(repro, name, DeclRefExpr, "g", true);
        // A generic lambda: the call operator template of the rebuilt
        // closure (a pattern still: `g` an unresolved name) and its
        // specialization `operator()<int>` are both rebuilt.
        let generic = at(7, 55);
        assert_eq!(generic.len(), 2, "{name}: the rebuilt template and one specialization");
        assert_lambda_node(&generic[..1], name, UnresolvedLookupExpr, "g", false);
        assert_lambda_node(&generic[1..], name, DeclRefExpr, "g", false);
        for nodes in [&generic[..1], &generic[1..]] {
            assert_lambda_node(nodes, name, CallExpr, "g(a, b)", false);
            assert_lambda_node(nodes, name, DeclRefExpr, "a", false);
            assert_lambda_node(nodes, name, DeclRefExpr, "b", false);
        }
        // A by-copy capture and an init-capture: their uses are rebuilt.
        let captures = at(11, 15);
        assert_lambda_node(captures, name, CallExpr, "g(a, b)", false);
        assert_lambda_node(captures, name, CallExpr, "g(c, d)", false);
        assert_lambda_node(captures, name, DeclRefExpr, "c", false);
        assert_lambda_node(captures, name, DeclRefExpr, "d", false);
        // A nested lambda: both closures are rebuilt.
        let outer = at(15, 15);
        assert_eq!(outer.len(), 1, "{name}: one closure of `f_nested`");
        assert_lambda_node(outer, name, LambdaExpr, "[a](int x) { return g(a, x); }", false);
        assert_lambda_node(outer, name, CallExpr, "g(a, x)", false);
        assert_lambda_node(outer, name, DeclRefExpr, "x", false);
        let inner = at(15, 41);
        assert_eq!(inner.len(), 1, "{name}: the inner closure rebuilt once");
        assert_lambda_node(inner, name, CallExpr, "g(a, x)", false);
        assert_lambda_node(inner, name, DeclRefExpr, "a", false);
        // A member function of a class template.
        assert_lambda_node(at(19, 36), name, CallExpr, "g(a, b)", false);
        // A discarded `if constexpr` branch: no closure is rebuilt; the kept
        // branch's is.
        assert_eq!(lambdas[&(24, 17)].ids.len(), 1, "{name}: a discarded lambda is not rebuilt");
        assert_lambda_node(at(26, 17), name, CallExpr, "g(b, a)", false);
        // A default member initializer of a class template.
        assert_lambda_node(at(31, 24), name, CallExpr, "g(a, b)", false);
        assert_lambda_node(at(31, 24), name, DeclRefExpr, "a", false);

        // The rebuilt `a` and `b` of the repro name the parameters of the
        // instantiated closure's call operator.
        let lambdas_on = |line: u32| -> Vec<kiln_ast::ids::LambdaId> {
            (1..=ast.exprs.lambdas.len())
                .map(|i| kiln_ast::ids::LambdaId::new(u32::try_from(i).unwrap()))
                .filter(|&l| {
                    p.sm.line_col(ast.exprs.lambdas.get(l).lbracket).map(|lc| lc.line) == Some(line)
                })
                .collect()
        };
        // The generic lambda's rebuilt template keeps `g` unresolved: a
        // further pattern node of the pattern's written-reference entry.
        if opts.written_refs {
            use kiln_ast::written_refs::PatternNode;
            let ule = |l: kiln_ast::ids::LambdaId| -> kiln_ast::ExprId {
                let body = ast.exprs.lambdas.get(l).body.unwrap();
                body_exprs(ast, body)
                    .into_iter()
                    .find(|&e| ast.exprs.get(e).kind() == UnresolvedLookupExpr)
                    .expect("unresolved `g`")
            };
            let [gp, gi] = lambdas_on(7)[..] else { panic!("{name}: two generic lambdas") };
            let refs = &ast.written_refs;
            let entry = refs.pattern_entry(PatternNode::Expr(ule(gp)));
            assert!(entry.is_some(), "{name}: the pattern `g` has an entry");
            assert_eq!(refs.pattern_entry(PatternNode::Expr(ule(gi))), entry, "{name}: join");
        }
        let [pat, inst] = lambdas_on(5)[..] else { panic!("{name}: two lambdas of `f`") };
        for (l, other) in [(pat, inst), (inst, pat)] {
            let data = ast.exprs.lambdas.get(l);
            let op = data.call_op.unwrap();
            let params: Vec<kiln_ast::DeclId> = ast
                .lists
                .iter::<kiln_ast::DeclId>(ast.decls.function(op).unwrap().params)
                .collect();
            let other_op = ast.exprs.lambdas.get(other).call_op.unwrap();
            let other_params: Vec<kiln_ast::DeclId> = ast
                .lists
                .iter::<kiln_ast::DeclId>(ast.decls.function(other_op).unwrap().params)
                .collect();
            assert_eq!(params.len(), 2);
            assert!(params.iter().all(|x| !other_params.contains(x)), "{name}: own parameters");
            assert!(params.iter().all(|&x| ast.instantiated_from(x).is_none()), "{name}: link");
            let refs: Vec<_> = body_exprs(ast, data.body.unwrap())
                .into_iter()
                .filter(|&e| ast.exprs.get(e).kind() == DeclRefExpr)
                .map(|e| ast.exprs.decl(e))
                .filter(|d| ast.decls.get(*d).kind() == kiln_ast::decl::DeclKind::ParmVar)
                .collect();
            assert_eq!(refs, params, "{name}: `a`, `b` name the call operator's parameters");
        }
    }
}

/// WP-5464: lambdas combined with packs in instantiated bodies. The
/// function templates of [`PACK_LAMBDA_TEMPLATES`], instantiated by one of
/// [`PACK_LAMBDA_USES`] with 0, 1 or 3 pack elements where the shape allows
/// it: a lambda in a fold operand and in a call-argument expansion (`a_*`),
/// the same naming the element through a by-copy capture (`b_*`), a pack
/// expansion in a lambda body with a pack capture, a default capture and an
/// init-capture pack (`c_*`), a fold, `sizeof...` and a pack index in a
/// lambda body (`d_*`), a generic lambda with its own pack, called with 0
/// and 2 arguments, in a function template and in a member function of a
/// class template, and one expanding the enclosing pack and its own (`e_*`),
/// a lambda in an expansion pattern in a generic lambda (`f_*`), one in
/// a discarded `if constexpr` branch in an expansion pattern (`g_disc`),
/// and the capture forms of a lambda in an expansion pattern (`n_*`): an
/// init-capture of the element by value and by reference, a capture of the
/// element by copy and by reference, an init-capture pack, the capture
/// defaults `&` and `=`, a generic lambda without and with an
/// init-capture, and `this` and `*this` in a member function template.
const PACK_LAMBDA_TEMPLATES: &str = r"
int g(int, int);
int g3(...);
int k(...);
template <class F> int h(int t, F fn) { return fn(t, t); }
template <class F> int h1(int t, F fn) { return fn(t); }
template <class... T> int a_fold(T... ts) { return (h(ts, [](int a, int b) { return g(a, b); }) + ...); }
template <class... T> int a_call(T... ts) { return k(h(ts, [](int a, int b) { return g(a, b); })...); }
template <class... T> int b_fold(T... ts) { return (h1(ts, [ts](int a) { return g(a, ts); }) + ...); }
template <class... T> int b_call(T... ts) { return k(h1(ts, [ts](int a) { return g(a, ts); })...); }
template <class... T> int c_copy(T... ts) { return h1(1, [ts...](int a) { return g3(a, ts...); }); }
template <class... T> int c_ref(T... ts) { return h1(1, [&](int a) { return g3(a, ts...); }); }
template <class... T> int c_init(T... ts) { return h1(1, [...xs = ts](int a) { return g3(a, xs...); }); }
template <class... T> int d_fold(T... ts) {
  return h1(1, [&](int a) { return (a + ... + ts) + int(sizeof...(ts)); });
}
template <class... T> int d_index(T... ts) {
  return h1(1, [&](int a) { return a + ts...[0] + (ts + ...); });
}
template <class T> int e_fn(T t) {
  auto l = [](auto... as) { return g3(as...); };
  return l() + l(t, t);
}
template <class T> struct E {
  int m(T t) {
    auto l = [](auto... as) { return g3(as...); };
    return l() + l(t, t);
  }
};
template <class... T> int e_both(T... ts) {
  auto l = [ts...](auto... as) { return g3(ts..., as...); };
  return l() + l(1, 2);
}
template <class... T> int f_outer(T... ts) {
  return h(1, [ts...](auto a, auto b) {
    return k(h(ts, [](int x, int y) { return g(x, y); })...) + g(a, b);
  });
}
template <class... T> int f_own(T... ts) {
  auto l = [](auto... as) { return k(h(as, [](int x, int y) { return g(x, y); })...); };
  return l(ts...);
}
template <class... T> int g_disc(T... ts) {
  return k([](int a) {
    if constexpr (sizeof(T) == 1) {
      return [](int x) { return x; }(a);
    } else {
      return a;
    }
  }(ts)...);
}
template <class... T> int n_init(T... ts) { return k(h1(ts, [x = ts](int a) { return g(a, x); })...); }
template <class... T> int n_rinit(T... ts) { return k(h1(ts, [&x = ts](int a) { return g(a, x); })...); }
template <class... T> int n_copy(T... ts) { return k(h1(ts, [ts](int a) { return g(a, ts); })...); }
template <class... T> int n_ref(T... ts) { return k(h1(ts, [&ts](int a) { return g(a, ts); })...); }
template <class... T> int n_pack(T... ts) { return k(h1(ts, [...xs = ts](int a) { return g3(a, xs...); })...); }
template <class... T> int n_dref(T... ts) { return k(h1(ts, [&](int a) { return g(a, ts); })...); }
template <class... T> int n_dcopy(T... ts) { return k(h1(ts, [=](int a) { return g(a, ts); })...); }
template <class... T> int n_gen(T... ts) { return k(h1(ts, [](auto a) { return g(a, a); })...); }
template <class... T> int n_ginit(T... ts) { return k(h1(ts, [x = ts](auto a) { return g(a, x); })...); }
struct M {
  int v;
  template <class... T> int n_this(T... ts) { return k(h1(ts, [this](int a) { return g(a, v); })...); }
  template <class... T> int n_sthis(T... ts) { return k(h1(ts, [*this](int a) { return g(a, v); })...); }
};
template <class F> int h2(F fn, int t) { return fn(t); }
template <class... T> int p_first_dref(T... ts) { return k(h2([&](int a) { return g(a, ts); }, ts)...); }
template <class... T> int p_mix3(T... ts) { return k(h1(ts, [x = ts, ts](int a) { return g(x, ts); })...); }
";

/// The uses of [`PACK_LAMBDA_TEMPLATES`] with 0, 1 and 3 pack elements
/// (`g_disc`'s elements: 0, one `char`, and `char` between two `int`s).
const PACK_LAMBDA_USES: [(usize, &str); 3] = [
    (
        0,
        "int u() {
  return a_call() + b_call() + c_copy() + c_ref() + c_init() + d_fold() + e_fn(1)
         + E<int>().m(1) + e_both() + f_outer() + f_own() + g_disc() + n_init() + n_rinit()
         + n_copy() + n_ref() + n_pack() + n_dref() + n_dcopy() + n_gen() + n_ginit()
         + M{1}.n_this() + M{1}.n_sthis() + p_first_dref() + p_mix3();
}
",
    ),
    (
        1,
        "int u() {
  return a_fold(1) + a_call(1) + b_fold(1) + b_call(1) + c_copy(1) + c_ref(1) + c_init(1)
         + d_fold(1) + d_index(1) + e_fn(1) + E<int>().m(1) + e_both(1) + f_outer(1) + f_own(1)
         + g_disc('c') + n_init(1) + n_rinit(1) + n_copy(1) + n_ref(1) + n_pack(1) + n_dref(1)
         + n_dcopy(1) + n_gen(1) + n_ginit(1) + M{1}.n_this(1) + M{1}.n_sthis(1)
         + p_first_dref(1) + p_mix3(1);
}
",
    ),
    (
        3,
        "int u() {
  return a_fold(1, 2, 3) + a_call(1, 2, 3) + b_fold(1, 2, 3) + b_call(1, 2, 3)
         + c_copy(1, 2, 3) + c_ref(1, 2, 3) + c_init(1, 2, 3) + d_fold(1, 2, 3)
         + d_index(1, 2, 3) + e_fn(1) + E<int>().m(1) + e_both(1, 2, 3) + f_outer(1, 2, 3)
         + f_own(1, 2, 3) + g_disc(1, 'c', 2) + n_init(1, 2, 3) + n_rinit(1, 2, 3)
         + n_copy(1, 2, 3) + n_ref(1, 2, 3) + n_pack(1, 2, 3) + n_dref(1, 2, 3)
         + n_dcopy(1, 2, 3) + n_gen(1, 2, 3) + n_ginit(1, 2, 3) + M{1}.n_this(1, 2, 3)
         + M{1}.n_sthis(1, 2, 3) + p_first_dref(1, 2, 3) + p_mix3(1, 2, 3);
}
",
    ),
];

/// Of the lambdas of one `[`: how many `LambdaData`s, how many of them
/// abandoned, and each instantiated body's `pattern_chain` length.
type LambdaCounts = (usize, usize, Vec<usize>);

/// How many nodes `kind` `text` each body of `bodies` holds.
fn lambda_node_counts(
    bodies: &[LambdaBodyNodes],
    kind: kiln_ast::expr::ExprKind,
    text: &str,
) -> Vec<usize> {
    bodies
        .iter()
        .map(|b| b.iter().filter(|(k, t, _)| *k == kind && t.as_deref() == Some(text)).count())
        .collect()
}

/// WP-5464: spec/ast.md §21.2 *Lambdas* with packs. Every expression and
/// statement of every instantiated closure's call operator body in
/// [`PACK_LAMBDA_TEMPLATES`] has its pattern node's written extent (an
/// expanded element its pattern operand's, a fold's combination the fold
/// rule's), `pattern_end` of every rebuilt call operator is the written
/// one, and a lambda in an expansion pattern is rebuilt once per element.
#[test]
#[allow(clippy::too_many_lines, reason = "one block of pins per shape")]
fn instantiated_pack_lambda_bodies_keep_pattern_written_extents() {
    use kiln_ast::expr::ExprKind::{CallExpr, DeclRefExpr};

    let configs = [
        ("default", ParseOptions::default()),
        ("odr-uses", ParseOptions { odr_uses: true, ..ParseOptions::default() }),
        (
            "written-refs",
            ParseOptions { written_refs: true, odr_uses: true, ..ParseOptions::default() },
        ),
    ];
    for (name, opts) in configs {
        for (n, uses) in PACK_LAMBDA_USES {
            let name = format!("{name} n={n}");
            let p = parse_src_with(&format!("{PACK_LAMBDA_TEMPLATES}{uses}"), &opts);
            let lambdas = check_lambda_bodies(&p, opts.odr_uses);
            let case = |line: u32, col: u32| &lambdas[&(line, col)];
            // `[` -> (`LambdaData`s sharing it, abandoned ones, the
            // `pattern_chain` length of each instantiated call operator
            // body with odr-use recording; without it, the checker holds a
            // chain to a specialization's link to its template). The
            // abandoned counts, and so the `LambdaData` counts, are
            // observed values, not promised (spec/ast.md §21.2: how many
            // abandoned `LambdaData`s a `[` gets is unspecified); a change
            // that moves them updates these pins.
            let rebuilt = |k: usize| (1 + k, 0, vec![1; k]);
            let once = |chains: Vec<usize>| (2, 0, chains);
            let probes = if n == 0 { 2 } else { 1 };
            // A lambda in an expansion pattern: one closure per element,
            // plus, observed and not promised, one the length sweep
            // abandons for an empty pack.
            let swept = |chains: Vec<usize>| {
                let abandoned = usize::from(n == 0);
                (1 + n + abandoned, abandoned, chains)
            };
            let want: Vec<((u32, u32), LambdaCounts)> = vec![
                // a: one rebuilt closure per element, each with the written
                // `[` (`a_fold` is used with 1 and 3 elements only).
                ((7, 59), rebuilt(n)),
                ((8, 60), rebuilt(n)),
                // b: the same, capturing the element by copy.
                ((9, 60), rebuilt(n)),
                ((10, 61), rebuilt(n)),
                // c: one closure; its body's expansion is expanded.
                ((11, 58), once(vec![1])),
                ((12, 57), once(vec![1])),
                ((13, 58), once(vec![1])),
                // d: a fold and `sizeof...`; a pack index and a unary fold
                // (`d_index` is used with 1 and 3 elements only).
                ((15, 16), once(vec![1])),
                ((18, 16), rebuilt(n.min(1))),
                // e: the rebuilt call operator template and its
                // specializations for 0 and 2 arguments.
                ((21, 12), once(vec![1, 2, 2])),
                ((26, 14), once(vec![1, 2, 2])),
                ((31, 12), once(vec![1, 2, 2])),
                // f: the generic lambda's template and its specialization;
                // the lambda in the expansion pattern in it, expanding the
                // enclosing pack: rebuilt once per element in the template,
                // then again in the specialization (chain 2).
                ((35, 15), once(vec![1, 2])),
                ((36, 20), (1 + 2 * n, 0, [vec![1; n], vec![2; n]].concat())),
                // ... expanding the generic lambda's own pack: rebuilt once
                // in the template (still a pattern), then once per element.
                ((40, 12), once(vec![1, 2])),
                ((40, 44), (2 + n, 0, [vec![1], vec![2; n]].concat())),
                // g: one closure per element; observed, not promised: the
                // pack-length probe abandons one more (two for an empty
                // pack: the probe and the length sweep).
                ((44, 12), (1 + probes + n, probes, vec![1; n])),
                // ... the lambda in the discarded branch: only for the
                // `char` element.
                ((46, 14), rebuilt(usize::from(n != 0))),
                // n: one closure per element whatever the capture.
                // Observed, not promised: for an empty pack, the length
                // sweep abandons one closure of the lambdas here that
                // take the element by an init-capture (`[x = ts]`,
                // `[&x = ts]`, a generic lambda's) or by a capture default
                // (`[&]`, `[=]`), and none of those with `[ts]`, `[&ts]`,
                // `[...xs = ts]`, no capture, `[this]` or `[*this]`.
                ((52, 61), swept(vec![1; n])),
                ((53, 62), swept(vec![1; n])),
                ((54, 61), rebuilt(n)),
                ((55, 60), rebuilt(n)),
                ((56, 61), rebuilt(n)),
                ((57, 61), swept(vec![1; n])),
                ((58, 62), swept(vec![1; n])),
                ((59, 60), (1 + n, 0, [1, 2].repeat(n))),
                ((60, 62), swept([1, 2].repeat(n))),
                ((63, 63), rebuilt(n)),
                ((64, 64), rebuilt(n)),
                // p: one closure per element. Observed, not promised: the
                // lambda before the element (`h2([&]..., ts)`) is reached
                // before any pack, so the probe abandons one (two for an
                // empty pack); an init-capture next to a by-copy capture
                // of the element (`[x = ts, ts]`) leaves none.
                ((67, 63), (1 + probes + n, probes, vec![1; n])),
                ((68, 61), rebuilt(n)),
            ];
            assert_eq!(lambdas.len(), want.len(), "{name}: the `[`s");
            let got: Vec<_> = lambdas
                .iter()
                .zip(&want)
                .map(|((&k, c), w)| {
                    let chains = if opts.odr_uses { c.chains.clone() } else { w.1.2.clone() };
                    (k, (c.ids.len(), c.abandoned, chains))
                })
                .collect();
            assert_eq!(got, want, "{name}: LambdaDatas, abandoned, chains by `[`");

            // `d_fold`'s `sizeof...(ts)` and `d_index`'s `ts...[0]` have
            // their pattern's extents (no gap since WP-5465), as every
            // other node of a lambda body.
            for (&k, c) in &lambdas {
                let pin = match k {
                    (15, 16) => KNOWN_GAP_WP5465_SIZEOF,
                    (18, 16) => KNOWN_GAP_WP5465_PACK_INDEX,
                    _ => &[],
                };
                assert!(c.gaps.iter().all(|g| *g == pin), "{name}: {k:?}: gaps {:?}", c.gaps);
            }
            // a: `g(a, b)` rebuilt, `g` shared, in every element's closure.
            for at in [(7, 59), (8, 60)] {
                let bodies = &case(at.0, at.1).bodies;
                if bodies.is_empty() {
                    continue;
                }
                assert_lambda_node(bodies, &name, CallExpr, "g(a, b)", false);
                assert_lambda_node(bodies, &name, DeclRefExpr, "g", true);
            }
            // b: each closure's capture initializer and its use name the
            // element, each with its written extent `ts`.
            for at in [(9, 60), (10, 61)] {
                let bodies = &case(at.0, at.1).bodies;
                if bodies.is_empty() {
                    continue;
                }
                assert_lambda_node(bodies, &name, CallExpr, "g(a, ts)", false);
                assert_eq!(
                    lambda_node_counts(bodies, DeclRefExpr, "ts"),
                    vec![1; bodies.len()],
                    "{name}: {at:?}: the use of the captured element: {bodies:?}"
                );
            }
            // c: the body's `ts...` (`xs...`) becomes one `ts` (`xs`) per
            // element, each with the written extent `ts` (`xs`).
            let c = |at: (u32, u32), text: &str| {
                lambda_node_counts(&case(at.0, at.1).bodies, DeclRefExpr, text)
            };
            assert_eq!(c((11, 58), "ts"), vec![n], "{name}: `[ts...]`");
            assert_eq!(c((12, 57), "ts"), vec![n], "{name}: `[&]`");
            assert_eq!(c((13, 58), "xs"), vec![n], "{name}: `[...xs = ts]`");
            for at in [(11, 58), (12, 57), (13, 58)] {
                let lost: &[&str] = if n == 0 {
                    &["PackExpansionExpr", "DeclRefExpr"]
                } else {
                    &["PackExpansionExpr"]
                };
                let kinds: Vec<_> = case(at.0, at.1).lost[0]
                    .iter()
                    .map(|s| s.split(' ').next().unwrap_or_default())
                    .collect();
                assert_eq!(kinds, lost, "{name}: {at:?}: lost");
            }
            // n: an init-capture pack in an expansion pattern captures every
            // element in each element's closure.
            assert_eq!(c((56, 61), "xs"), vec![n; n], "{name}: `[...xs = ts]` per element");
            // e: the specialization for 0 arguments has no `as`, the one
            // for 2 has two; `e_both`'s has the enclosing pack's too.
            assert_eq!(c((21, 12), "as"), vec![1, 0, 2], "{name}: `e_fn`");
            assert_eq!(c((26, 14), "as"), vec![1, 0, 2], "{name}: `E<int>::m`");
            assert_eq!(c((31, 12), "as"), vec![1, 0, 2], "{name}: `e_both`'s own pack");
            assert_eq!(c((31, 12), "ts"), vec![n; 3], "{name}: `e_both`'s enclosing pack");
            // f: `g(x, y)` in every rebuild.
            if n != 0 {
                assert_lambda_node(&case(36, 20).bodies, &name, CallExpr, "g(x, y)", false);
            }
            assert_lambda_node(&case(40, 44).bodies, &name, CallExpr, "g(x, y)", false);
            // g: an `int` element's closure loses the discarded branch's
            // `return` (with the lambda in it), the `char` one the other.
            let g_lost: Vec<_> = case(44, 12).lost.iter().map(|l| l[..2].to_vec()).collect();
            let then_lost =
                vec!["ReturnStmt".to_owned(), "CallExpr [](int x) { return x; }(a)".to_owned()];
            let else_lost = vec!["ReturnStmt".to_owned(), "ImplicitCastExpr a".to_owned()];
            let want_g = match n {
                0 => vec![],
                1 => vec![else_lost],
                _ => vec![then_lost.clone(), else_lost, then_lost],
            };
            assert_eq!(g_lost, want_g, "{name}: `g_disc`'s discarded branches");
        }
    }
}

/// Without a lambda: the specializations of function templates with
/// `sizeof...` of a function parameter pack and of a type pack, and with a
/// pack index of a function parameter pack and of a non-type template
/// parameter pack, have none of the [`known_gap_wp5465`] extents and lose
/// no pattern node (WP-5465 closed the gap).
#[test]
fn known_gap_wp5465_sizeof_pack_and_pack_index_extents() {
    use kiln_ast::decl::DeclKind;

    let p = parse_src(
        "template <class... T> int f(T... ts) { return int(sizeof...(ts)) + int(sizeof...(T)); }
template <class... T> int p(int a, T... ts) { return a + ts...[0]; }
template <int... xs> int q(int a) { return a + xs...[0]; }
int u() { return f(1, 2) + p(1, 2, 3) + q<4, 5>(1); }
",
    );
    let ast = &p.tu.ast;
    let tree = WrittenExtents::new(ast);
    let client =
        ExprExtents::new(ast, &p.sm, &p.interner, LexOptions::new(ParseOptions::default().std));
    let text_of = |e: kiln_ast::ExprId| -> String {
        client
            .written_range(e)
            .map(|(f, b, end)| p.sm.text(f)[b as usize..end as usize].to_owned())
            .unwrap_or_default()
    };
    let body = |f: kiln_ast::DeclId| ast.decls.function(f).and_then(|f| f.body).expect("body");
    let mut got = Vec::new();
    for t in (1..=ast.decls.len())
        .map(|i| kiln_ast::DeclId::new(u32::try_from(i).unwrap()))
        .filter(|&d| ast.decls.get(d).kind() == DeclKind::FunctionTemplate)
    {
        let pat = ast.template_info(t).and_then(|i| i.pattern).expect("pattern");
        let [spec] = ast.templates.specs_of(t)[..] else { panic!("one specialization") };
        let pat_nodes = body_exprs(ast, body(pat));
        let mut pat_extents: Vec<_> = pat_nodes.iter().filter_map(|&e| tree.get(e)).collect();
        // A pack index's pack (not among its children): the value of a
        // non-type pack's element is at the parameter's name (`xs`).
        pat_extents.extend(
            pat_nodes
                .iter()
                .filter(|&&e| ast.exprs.get(e).kind() == kiln_ast::expr::ExprKind::PackIndexingExpr)
                .filter_map(|&e| kiln_ast::ExprId::try_new(ast.exprs.get(e).a()))
                .filter_map(|x| tree.get(x)),
        );
        let (gap_extents, gap_nodes) = known_gap_wp5465(ast, &tree, &pat_nodes);
        let mut gaps = Vec::new();
        let mut seen = Vec::new();
        for e in body_exprs(ast, body(spec)) {
            let Some(ext) = tree.get(e) else { continue };
            seen.push(ext);
            let what = format!("{:?} {}", ast.exprs.get(e).kind(), text_of(e));
            if !pat_extents.contains(&ext) {
                assert!(gap_extents.contains(&ext), "{what}: neither a pattern nor a gap extent");
                gaps.push(what);
            }
        }
        for &e in &pat_nodes {
            if tree.get(e).is_some_and(|x| !seen.contains(&x)) {
                assert!(gap_nodes.contains(&e), "{}: lost", text_of(e));
                gaps.push(format!("lost {:?} {}", ast.exprs.get(e).kind(), text_of(e)));
            }
        }
        got.push(gaps);
    }
    // `f`: two `sizeof...`, of `ts` and of `T` (compared sorted).
    let mut f_want: Vec<String> = KNOWN_GAP_WP5465_SIZEOF
        .iter()
        .flat_map(|s| [(*s).to_owned(), s.replace("(ts)", "(T)")])
        .collect();
    f_want.sort();
    got[0].sort();
    let pin = |p: &[&str]| p.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let want = [f_want, pin(KNOWN_GAP_WP5465_PACK_INDEX), pin(KNOWN_GAP_WP5465_NTTP_PACK_INDEX)];
    assert_eq!(got, want, "WP-5465: `f`, `p`, `q`");
}

/// WP-5461: spec/ast.md §21.2 *Rebuilt nodes*. A rebuilt call keeps the
/// pattern call's written extent, but its `loc()` is its callee's first
/// token, while the parsed call's `loc()` is the `(`.
#[test]
fn a_rebuilt_call_keeps_the_written_extent_not_the_loc() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;

    let p = parse_src(
        "int g(int, int);\ntemplate <class T> int f(T a, T b) { return g(a, b); }\n\
         int u() { return f(1, 2); }\n",
    );
    let ast = &p.tu.ast;
    let tree = WrittenExtents::new(ast);
    let tmpl = (1..=ast.decls.len())
        .map(|i| kiln_ast::DeclId::new(u32::try_from(i).unwrap()))
        .find(|&d| ast.decls.get(d).kind() == DeclKind::FunctionTemplate)
        .expect("`f`");
    let pat = ast.template_info(tmpl).and_then(|i| i.pattern).expect("pattern");
    let [spec] = ast.templates.specs_of(tmpl)[..] else { panic!("one specialization") };
    let call_of = |f: kiln_ast::DeclId| -> kiln_ast::ExprId {
        let body = ast.decls.function(f).and_then(|f| f.body).expect("body");
        let calls: Vec<_> = body_exprs(ast, body)
            .into_iter()
            .filter(|&e| ast.exprs.get(e).kind() == ExprKind::CallExpr)
            .collect();
        let [c] = calls[..] else { panic!("one call: {calls:?}") };
        c
    };
    let lc = |l| {
        let x = p.sm.line_col(l).expect("location");
        (x.line, x.col)
    };
    let (parsed, rebuilt) = (call_of(pat), call_of(spec));
    assert_ne!(parsed, rebuilt, "`g(a, b)` names the specialization's parameters: rebuilt");
    assert_eq!(lc(ast.exprs.get(parsed).loc()), (2, 46), "the parsed call's loc: its `(`");
    assert_eq!(lc(ast.exprs.get(rebuilt).loc()), (2, 45), "the rebuilt call's loc: `g`");
    for e in [parsed, rebuilt] {
        let (first, last) = tree.get(e).expect("written extent");
        assert_eq!((lc(first), lc(last)), ((2, 45), (2, 51)), "the written extent `g(a, b)`");
    }
}

/// WP-5465: `sizeof...` and pack indexes in instantiated code, one shape
/// per template: `sizeof...` of a function parameter pack, a type pack, a
/// non-type pack, a captured pack and an init-capture pack (`s_fp` ..
/// `s_init`); in a member function, a default member initializer and a
/// default argument of a class template (`SC`), in a generic lambda's
/// specialization (`s_gl`), in a requires-clause and an `if constexpr`
/// condition (`s_rq`), in a variable template's and an alias template's
/// initializer (`s_vt`, `s_al`), in an expansion pattern (`s_ex`) and in a
/// member template of a class template, substituted in two steps (`SQ`).
/// A pack index of a function parameter pack, index 0 and last (`p_fp`), of
/// a pack captured by copy and by reference (`p_cap`), of an init-capture
/// pack (`p_init`), of a structured binding pack (`p_sb`), of a non-type
/// pack (`p_nt`), with a dependent index (`p_di`), two uses of one element
/// (`p_two`), as an lvalue (`p_lv`), as a call argument (`p_arg`), as a
/// fold's operand (`p_fold`), in an expansion pattern (`p_ex`) and in a
/// member template substituted in two steps (`PQ`: its pack index is over a
/// `DeclRefExpr` at every stage). A pack index kept by an outer substitution
/// (its index depends on a generic lambda's parameter), over a function
/// parameter pack (`k_fp`) and over a non-type pack (`k_nt`).
const PACK_SIZE_INDEX: &str = r"
int g(int);
int k(...);
struct P { int a, b, c; };
template <class... T> int s_fp(T... ts) { return 11 + sizeof...(ts); }
template <class... T> int s_ty() { return 12 + sizeof...(T); }
template <int... N> int s_nt() { return 13 + sizeof...(N); }
template <class... T> int s_cap(T... ts) { return [ts...] { return 14 + sizeof...(ts); }(); }
template <class... T> int s_init(T... ts) { return [... xs = ts] { return 15 + sizeof...(xs); }(); }
template <class... T> struct SC {
  int d = 16 + sizeof...(T);
  int m() { return 17 + sizeof...(T); }
  static int da(int a = 18 + sizeof...(T)) { return a; }
};
template <class... T> int s_gl() {
  auto l = [](auto... as) { return 19 + sizeof...(as) + sizeof...(T); };
  return l(1, 2);
}
template <class... T> requires (20 + sizeof...(T) > 0) int s_rq() {
  if constexpr (21 + sizeof...(T) > 22) { return 1; } else { return 2; }
}
template <class... T> constexpr int s_vt = 23 + sizeof...(T);
template <class... T> using s_al = int[24 + sizeof...(T)];
template <class... T> int s_ex(T... ts) { return k((25 + sizeof...(ts) + ts)...); }
template <class... T> struct SQ {
  template <class... U> static int m(U...) { return 26 + sizeof...(T) + sizeof...(U); }
};
template <class... T> int p_fp(T... ts) { return (31 + ts...[0]) * (32 + ts...[sizeof...(T) - 1]); }
template <class... T> int p_cap(T... ts) {
  return [ts...](int a) { return a + 33 * ts...[0]; }(1) + [&](int a) { return a + 34 * ts...[1]; }(1);
}
template <class... T> int p_init(T... ts) { return [... xs = ts](int a) { return a + 35 * xs...[0]; }(1); }
template <class T> int p_sb(T t) {
  auto [... xs] = t;
  return 36 + xs...[2];
}
template <int... N> int p_nt(int a) { return a + 37 * N...[0]; }
template <int I, class... T> int p_di(T... ts) { return 38 + ts...[I]; }
template <class... T> int p_two(T... ts) { return ts...[0] + ts...[0]; }
template <class... T> void p_lv(T... ts) { ts...[0] = 39; }
template <class... T> int p_arg(T... ts) { return g(ts...[1]); }
template <class... T> int p_fold(T... ts) { return (ts + ... + ts...[0]); }
template <class... T> int p_ex(T... ts) { return k((40 + ts...[0] + ts)...); }
template <class... T> struct PQ {
  template <int I> static int m(T... ts) { return 41 + ts...[I]; }
};
template <int V> struct IC { static constexpr int value = V; };
template <class... T> int k_fp(T... ts) {
  return [&](auto I) { return 42 + ts...[decltype(I)::value]; }(IC<1>{});
}
template <int... N> int k_nt() { return [](auto I) { return 43 + N...[decltype(I)::value]; }(IC<0>{}); }
int u() {
  SC<int, int> sc;
  s_al<int> arr;
  p_lv(1);
  return s_fp(1, 2) + s_ty<int>() + s_nt<1, 2, 3>() + s_cap(1, 2) + s_init(1) + sc.d + sc.m()
         + SC<int>::da() + s_gl<int>() + s_rq<int>() + s_vt<int, long> + int(sizeof(arr))
         + s_ex(1, 2) + SQ<int, int>::m(1) + p_fp(1, 2, 3) + p_cap(1, 2) + p_init(1)
         + p_sb(P{1, 2, 3}) + p_nt<4, 5>(1) + p_di<1>(1, 2) + p_two(1) + p_arg(1, 2)
         + p_fold(1, 2) + p_ex(1, 2) + PQ<int, int>::m<1>(1, 2) + k_fp(1, 2) + k_nt<4, 5>();
}
";

/// One parse of [`PACK_SIZE_INDEX`]: the substituted nodes (a pack
/// index's selected element, a `sizeof...`'s literal) and every expression
/// above one, as `(id, kind, text)`; every other expression; the
/// statements as `(kind, text)`.
struct PackSizeIndexNodes {
    made: Vec<(kiln_ast::ExprId, String, Option<String>)>,
    others: Vec<(kiln_ast::ExprId, String, Option<String>)>,
    stmts: Vec<(String, Option<String>)>,
    /// Each pack index an outer substitution kept (its index still
    /// dependent): its pack's kind, its text, and its parents' texts.
    kept: Vec<(String, Option<String>, Vec<Option<String>>)>,
}

/// Parses [`PACK_SIZE_INDEX`] with `opts` and checks spec/ast.md §21.2 for
/// the substituted nodes, through `WrittenExtents::get` and
/// `ExprExtents::written_extent` alike (which agree on every node): the
/// element a pack index selected has its pack index's extent, the literal a
/// `sizeof...` became has its `SizeOfPackExpr`'s; every expression above
/// one has an extent, and it is the extent of an expression above none (a
/// pattern node's; a fold's combination: the fold's first operand .. last
/// operand); and no node of a body still holding a `sizeof...` or a pack
/// index (a pattern) is a substituted one (none is shared).
#[allow(clippy::too_many_lines, reason = "one check per clause of the rule")]
fn check_pack_size_index(name: &str, opts: &ParseOptions) -> PackSizeIndexNodes {
    use kiln_ast::expr::ExprKind;
    use kiln_source::fx::{FxHashMap, FxHashSet};
    let p = parse_src_with(PACK_SIZE_INDEX, opts);
    let ast = &p.tu.ast;
    let tree = WrittenExtents::new(ast);
    let client = ExprExtents::new(ast, &p.sm, &p.interner, LexOptions::new(opts.std));
    let stmt_client =
        kiln_parse::StmtExtents::new(ast, &p.sm, &p.interner, LexOptions::new(opts.std));
    let text = |e: kiln_ast::ExprId| -> Option<String> {
        let (f, b, end) = client.written_range(e)?;
        Some(p.sm.text(f)[b as usize..end as usize].to_owned())
    };
    let all: Vec<_> =
        (1..=ast.exprs.len()).map(|i| kiln_ast::ExprId::new(u32::try_from(i).unwrap())).collect();
    let written: FxHashSet<_> = written_exprs(ast).into_iter().collect();
    let mut problems = Vec::new();
    let mut parents: FxHashMap<kiln_ast::ExprId, Vec<kiln_ast::ExprId>> = FxHashMap::default();
    let mut kids = Vec::new();
    for &e in &all {
        if client.written_extent(e) != tree.get(e) {
            problems.push(format!(
                "{:?} {:?}: the two views differ",
                ast.exprs.get(e).kind(),
                text(e)
            ));
        }
        kids.clear();
        ast.exprs.children_into(e, &ast.lists, &mut kids);
        for &c in &kids {
            parents.entry(c).or_default().push(e);
        }
    }
    // The substituted nodes, and every expression above one.
    let keys: Vec<_> = all
        .iter()
        .copied()
        .filter(|&e| {
            ast.templates.pack_index_origin.contains(e)
                || (ast.exprs.get(e).kind() == ExprKind::IntegerLiteral
                    && ast.templates.size_of_pack_origin.contains(e))
        })
        .collect();
    let mut made: FxHashSet<_> = FxHashSet::default();
    let mut stack = keys.clone();
    while let Some(e) = stack.pop() {
        if made.insert(e) {
            stack.extend(parents.get(&e).into_iter().flatten().copied());
        }
    }
    // The extents of the expressions above none, and of each fold's
    // combinations.
    let mut allowed = FxHashSet::default();
    for &e in all.iter().filter(|e| !made.contains(e)) {
        allowed.extend(tree.get(e));
        if ast.exprs.get(e).kind() == ExprKind::CXXFoldExpr {
            let ext: Vec<_> =
                ast.exprs.children(e, &ast.lists).iter().filter_map(|&c| tree.get(c)).collect();
            if let (Some(b), Some(l)) =
                (ext.iter().map(|x| x.0).min(), ext.iter().map(|x| x.1).max())
            {
                allowed.insert((b, l));
            }
        }
    }
    for &e in &made {
        let n = ast.exprs.get(e);
        match tree.get(e) {
            Some(x) if !allowed.contains(&x) => {
                problems.push(format!("{:?} {:?}: not a pattern node's extent", n.kind(), text(e)));
            }
            // A default argument or member initializer at its use: nothing
            // written there.
            None if !matches!(
                n.kind(),
                ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr
            ) =>
            {
                problems.push(format!("{:?} at {:?}: no extent", n.kind(), p.sm.line_col(n.loc())));
            }
            _ => {}
        }
    }
    for &e in &keys {
        let ext = tree.get(e);
        if let Some(&o) = ast.templates.pack_index_origin.get(e) {
            // The element: its pack index's extent.
            if ext.is_none() || ext != tree.get(o) {
                problems.push(format!("element {:?}: its pack index is {:?}", text(e), text(o)));
            }
        } else {
            // The literal: its `SizeOfPackExpr`'s (each at its `sizeof`).
            let at = ast.exprs.get(e).loc();
            let pattern: Vec<_> = all
                .iter()
                .filter(|&&w| {
                    let n = ast.exprs.get(w);
                    n.kind() == ExprKind::SizeOfPackExpr && n.loc() == at
                })
                .map(|&w| tree.get(w))
                .collect();
            if ext.is_none() || pattern.is_empty() || pattern.iter().any(|&x| x != ext) {
                problems.push(format!("literal {:?}: its `sizeof...` is {pattern:?}", text(e)));
            }
        }
    }
    // Not shared: a body holding a written `sizeof...` or pack index (a
    // pattern, not one an instantiation made) holds no substituted node.
    for i in 1..=ast.decls.len() {
        let d = kiln_ast::DeclId::new(u32::try_from(i).unwrap());
        let Some(body) = ast.decls.function(d).and_then(|f| f.body) else { continue };
        let mut nodes = body_exprs(ast, body);
        // A pack index's pack is not among its children.
        let packs: Vec<_> = nodes
            .iter()
            .filter(|&&e| ast.exprs.get(e).kind() == ExprKind::PackIndexingExpr)
            .filter_map(|&e| kiln_ast::ExprId::try_new(ast.exprs.get(e).a()))
            .collect();
        nodes.extend(packs);
        let pattern = nodes.iter().any(|&e| {
            matches!(ast.exprs.get(e).kind(), ExprKind::SizeOfPackExpr | ExprKind::PackIndexingExpr)
                && written.contains(&e)
        });
        for &e in nodes.iter().filter(|_| pattern) {
            if keys.contains(&e) {
                problems.push(format!(
                    "{:?} {:?} of a pattern is substituted",
                    ast.exprs.get(e).kind(),
                    text(e)
                ));
            }
        }
    }
    let row = |e: kiln_ast::ExprId| (e, format!("{:?}", ast.exprs.get(e).kind()), text(e));
    // A kept pack index: over a `FunctionParmPackExpr` or a
    // `SubstNonTypeTemplateParmPackExpr` (spec/ast.md §21.2).
    let kept = all
        .iter()
        .filter(|&&e| ast.exprs.get(e).kind() == ExprKind::PackIndexingExpr)
        .filter_map(|&e| {
            let pack = ast.exprs.get(kiln_ast::ExprId::try_new(ast.exprs.get(e).a())?).kind();
            matches!(
                pack,
                ExprKind::FunctionParmPackExpr | ExprKind::SubstNonTypeTemplateParmPackExpr
            )
            .then(|| {
                let ps = parents.get(&e).into_iter().flatten().map(|&x| text(x)).collect();
                (format!("{pack:?}"), text(e), ps)
            })
        })
        .collect();
    let mut out = PackSizeIndexNodes {
        made: made.iter().map(|&e| row(e)).collect(),
        others: all.iter().filter(|e| !made.contains(e)).map(|&e| row(e)).collect(),
        stmts: Vec::new(),
        kept,
    };
    for i in 1..=ast.stmts.len() {
        let s = kiln_ast::StmtId::new(u32::try_from(i).unwrap());
        let t = stmt_client
            .written_range(s)
            .map(|(f, b, end)| p.sm.text(f)[b as usize..end as usize].to_owned());
        out.stmts.push((format!("{:?}", ast.stmts.get(s).kind()), t));
    }
    assert!(problems.is_empty(), "{name}:\n{}", problems.join("\n"));
    out
}

/// WP-5465: spec/ast.md §21.2 *Rebuilt nodes* for a substituted
/// `sizeof...` (an `IntegerLiteral`) and pack index (the selected element),
/// in every shape of [`PACK_SIZE_INDEX`] and in the default, odr-use and
/// written-reference configurations: the node has its pattern node's
/// written extent (`sizeof...(ts)`, `ts...[0]`), and so has every parent
/// (conversions, operators, calls, statements); two uses of one element are
/// two nodes, each with its own extent; the pattern's own nodes keep theirs.
#[test]
#[allow(clippy::too_many_lines, reason = "one block of pins per shape")]
fn instantiated_sizeof_and_pack_index_keep_pattern_written_extents() {
    let std = kiln_lex::Std::Cxx26;
    let configs = [
        ("default", ParseOptions { std, ..ParseOptions::default() }),
        ("odr-uses", ParseOptions { std, odr_uses: true, ..ParseOptions::default() }),
        (
            "written-refs",
            ParseOptions { std, written_refs: true, odr_uses: true, ..ParseOptions::default() },
        ),
    ];
    for (name, opts) in configs {
        let n = check_pack_size_index(name, &opts);
        let made = |kind: &str, t: &str| {
            n.made.iter().filter(|(_, k, x)| k == kind && x.as_deref() == Some(t)).count()
        };
        let has = |kind: &str, t: &str| {
            assert!(
                made(kind, t) > 0,
                "{name}: no instantiated {kind} `{t}`: {:?}",
                n.made.iter().filter(|(_, k, _)| k == kind).map(|(_, _, x)| x).collect::<Vec<_>>()
            );
        };
        // `sizeof...`: the literal and every parent, per shape.
        for (pack, c) in [
            ("ts", 11),
            ("T", 12),
            ("N", 13),
            ("ts", 14),
            ("xs", 15),
            ("T", 16),
            ("T", 17),
            ("T", 18),
            ("T", 23),
            ("T", 24),
        ] {
            let lit = format!("sizeof...({pack})");
            has("IntegerLiteral", &lit);
            has("BinaryOperator", &format!("{c} + {lit}"));
        }
        // ... with an implicit conversion of the sum to `int` (a lambda's
        // returns the `size_t` sum).
        for t in [
            "11 + sizeof...(ts)",
            "12 + sizeof...(T)",
            "13 + sizeof...(N)",
            "16 + sizeof...(T)",
            "17 + sizeof...(T)",
            "18 + sizeof...(T)",
            "23 + sizeof...(T)",
        ] {
            has("ImplicitCastExpr", t);
        }
        // ... in a generic lambda's specialization, a requires-clause and an
        // `if constexpr` condition, an expansion pattern (once per element)
        // and a member template substituted in two steps.
        has("BinaryOperator", "19 + sizeof...(as)");
        has("BinaryOperator", "19 + sizeof...(as) + sizeof...(T)");
        has("IntegerLiteral", "sizeof...(as)");
        has("BinaryOperator", "21 + sizeof...(T) > 22");
        has("BinaryOperator", "20 + sizeof...(T) > 0");
        // (One per element, and one more the pack-length probe may build.)
        assert!(made("BinaryOperator", "25 + sizeof...(ts)") >= 2, "{name}: `s_ex`");
        assert!(made("BinaryOperator", "25 + sizeof...(ts) + ts") >= 2, "{name}: `s_ex`");
        has("BinaryOperator", "26 + sizeof...(T) + sizeof...(U)");
        has("IntegerLiteral", "sizeof...(U)");
        // Pack index: the element and every parent, per shape.
        for (t, parent) in [
            ("ts...[0]", "31 + ts...[0]"),
            ("ts...[sizeof...(T) - 1]", "32 + ts...[sizeof...(T) - 1]"),
            ("ts...[0]", "33 * ts...[0]"),
            ("ts...[1]", "34 * ts...[1]"),
            ("xs...[0]", "35 * xs...[0]"),
            ("xs...[2]", "36 + xs...[2]"),
            ("N...[0]", "37 * N...[0]"),
            ("ts...[I]", "38 + ts...[I]"),
            ("ts...[0]", "ts...[0] + ts...[0]"),
            ("ts...[0]", "ts...[0] = 39"),
            ("ts...[1]", "g(ts...[1])"),
            ("ts...[I]", "41 + ts...[I]"),
        ] {
            assert!(
                n.made.iter().any(|(_, _, x)| x.as_deref() == Some(t)),
                "{name}: no instantiated `{t}`"
            );
            let kinds = ["BinaryOperator", "CallExpr"];
            assert!(
                kinds.iter().any(|k| made(k, parent) > 0),
                "{name}: no instantiated `{parent}`"
            );
        }
        has("BinaryOperator", "(31 + ts...[0]) * (32 + ts...[sizeof...(T) - 1])");
        has("BinaryOperator", "a + 33 * ts...[0]");
        has("BinaryOperator", "a + 34 * ts...[1]");
        has("BinaryOperator", "a + 35 * xs...[0]");
        has("BinaryOperator", "a + 37 * N...[0]");
        // ... as a fold's operand (the fold's combination: the fold rule),
        // and in an expansion pattern, once per element.
        has("BinaryOperator", "ts + ... + ts...[0]");
        assert!(made("BinaryOperator", "40 + ts...[0]") >= 2, "{name}: `p_ex`");
        assert!(made("BinaryOperator", "40 + ts...[0] + ts") >= 2, "{name}: `p_ex`");
        // ... and every statement around them.
        for t in [
            "return 11 + sizeof...(ts);",
            "return (31 + ts...[0]) * (32 + ts...[sizeof...(T) - 1]);",
            "return a + 33 * ts...[0];",
            "return 36 + xs...[2];",
            "return a + 37 * N...[0];",
            "return 38 + ts...[I];",
            "return ts...[0] + ts...[0];",
            "ts...[0] = 39;",
            "return 41 + ts...[I];",
        ] {
            let count = n.stmts.iter().filter(|(_, x)| x.as_deref() == Some(t)).count();
            assert!(count >= 2, "{name}: `{t}`: the pattern's and the instantiated");
        }
        // A kept pack index (`k_fp`, `k_nt`): in the rebuilt call operator
        // template of the generic lambda, over a `FunctionParmPackExpr` /
        // `SubstNonTypeTemplateParmPackExpr`, it begins at its own location,
        // the pack's name, and so does its parent; in the specialization (`I`
        // known), the element and its parent have the same extents; and the
        // `return` of the pattern, the template and the specialization.
        for (pack, t, parent) in [
            ("FunctionParmPackExpr", "ts...[decltype(I)::value]", "42 + ts...[decltype(I)::value]"),
            (
                "SubstNonTypeTemplateParmPackExpr",
                "N...[decltype(I)::value]",
                "43 + N...[decltype(I)::value]",
            ),
        ] {
            let kept: Vec<_> = n.kept.iter().filter(|k| k.0 == pack).collect();
            assert!(!kept.is_empty(), "{name}: no pack index kept over a {pack}");
            for k in &kept {
                assert_eq!(k.1.as_deref(), Some(t), "{name}: the kept pack index over a {pack}");
                assert_eq!(k.2, vec![Some(parent.to_owned())], "{name}: its parent");
            }
            assert!(made("BinaryOperator", parent) > 0, "{name}: no specialization's `{parent}`");
            assert!(
                n.made.iter().any(|(_, k, x)| k != "PackIndexingExpr" && x.as_deref() == Some(t)),
                "{name}: no specialization's element `{t}`"
            );
            let ret = format!("return {parent};");
            let count = n.stmts.iter().filter(|(_, x)| x.as_deref() == Some(ret.as_str())).count();
            assert!(
                count >= 3,
                "{name}: `{ret}`: the pattern's, the template's, the specialization's"
            );
        }
        assert!(
            n.kept.iter().all(|k| k.1.as_deref().is_some_and(|t| t.contains("decltype(I)::value"))),
            "{name}: only `k_fp` and `k_nt` keep a pack index: {:?}",
            n.kept
        );
        // Two uses of one element: two nodes, each with its own extent (the
        // first and the second `ts...[0]` of `p_two`).
        let p = parse_src_with(PACK_SIZE_INDEX, &opts);
        let ast = &p.tu.ast;
        let tree = WrittenExtents::new(ast);
        let two_line = PACK_SIZE_INDEX.lines().position(|l| l.contains("p_two(T")).unwrap() + 1;
        let lc = |l| {
            let x = p.sm.line_col(l).expect("location");
            (x.line, x.col)
        };
        let mut elems: Vec<_> = ast
            .templates
            .pack_index_origin
            .iter()
            .filter(|&(e, _)| lc(ast.exprs.get(e).loc()).0 as usize == two_line)
            .map(|(e, _)| {
                let (b, l) = tree.get(e).expect("an extent");
                (lc(b), lc(l), e)
            })
            .collect();
        elems.sort_unstable();
        let at: Vec<_> = elems.iter().map(|&(b, l, _)| (b, l)).collect();
        let line = u32::try_from(two_line).unwrap();
        assert_eq!(at, [((line, 51), (line, 58)), ((line, 62), (line, 69))], "{name}: `p_two`");
        assert_ne!(elems[0].2, elems[1].2, "{name}: two element nodes");
        // The pattern's own nodes keep their extents: a pack index, its
        // pack's name, a `sizeof...`.
        let others = |kind: &str, t: &str| {
            n.others.iter().filter(|(_, k, x)| k == kind && x.as_deref() == Some(t)).count()
        };
        assert!(others("PackIndexingExpr", "ts...[0]") >= 6, "{name}: patterns `ts...[0]`");
        assert!(others("SizeOfPackExpr", "sizeof...(ts)") >= 3, "{name}: patterns");
        for (_, k, x) in &n.others {
            let x = x.as_deref().unwrap_or_default();
            let ok = match k.as_str() {
                "PackIndexingExpr" => x.contains("...[") && x.ends_with(']'),
                "SizeOfPackExpr" => x.starts_with("sizeof...(") && x.ends_with(')'),
                "DeclRefExpr" => !x.contains("..."),
                _ => true,
            };
            assert!(ok, "{name}: {k} `{x}`");
        }
    }
}

/// Statements with braced elements that the tree of a template pattern keeps
/// under the no-op cast of `AstBuilder::braced_element` (WP-6441).
const KEPT_BRACES: &str = r"
struct C { int v; C(int); C(const C &); ~C(); };
struct O { O &operator=(const C &); int operator[](const C &) const; };
int rd(const C &); int value(C); extern C g;
void plain(C lv, O o, int i) {
  rd({lv}); rd({C(1)}); rd({g}); value({C(i)}); o = {lv}; o[{lv}]; const C &r = {g}; const int &s = {{i}}; int k{{{i}}};
}
template <class T> void pattern(C lv, O o, int i) {
  rd({lv}); rd({C(1)}); rd({g}); value({C(i)}); o = {lv}; o[{lv}]; const C &r = {g}; const int &s = {{i}}; int k{{{i}}};
}
template <class T> void nested(C lv) { auto l = [](auto x) { C y(T(1)); return rd({y}); }; l(1); }
template void pattern<int>(C, O, int);
template void nested<int>(C);
";

/// WP-6441, spec/ast.md §21.2: the cast that keeps the braces is in a
/// template's pattern, not outside templates, and in an instantiation only in
/// a subtree shared with the pattern. The written walk leaves it out, so a
/// template's rows are those of the same code outside one, and each cast runs
/// from its `{` to its `}`, also when an instantiation rebuilt an inner
/// pattern (the generic lambda).
#[test]
fn kept_braces_are_not_a_written_expression() {
    let p = parse_src(KEPT_BRACES);
    let ast = &p.tu.ast;
    let opts = kiln_ast::dump::DumpOptions { all_files: true, ..Default::default() };
    kiln_ast::dump::for_each_written_expr(ast, &opts, |e, _| {
        assert!(!ast.exprs.is_braced_element(e), "the callback saw kept braces");
    });
    let line_of = |l| p.sm.line_col(l).expect("location").line as usize;
    let text = |l: kiln_source::Loc| {
        let x = p.sm.line_col(l).expect("location");
        KEPT_BRACES.lines().nth(x.line as usize - 1).unwrap().as_bytes()[x.col as usize - 1]
    };
    let rows = |line: usize| {
        let x =
            ExprExtents::new(ast, &p.sm, &p.interner, LexOptions::new(ParseOptions::default().std));
        let mut v = Vec::new();
        for e in written_exprs(ast) {
            assert!(!ast.exprs.is_braced_element(e), "the kept braces are a written expression");
            if line_of(ast.begin_loc(e)) != line {
                continue;
            }
            let of = |(f, b, end): (_, u32, u32)| p.sm.text(f)[b as usize..end as usize].to_owned();
            let own = kiln_lex::token_range(
                &p.sm,
                &p.interner,
                ast.begin_loc(e),
                ast.end_loc(e),
                LexOptions::new(ParseOptions::default().std),
            );
            let kind = format!("{:?}", ast.exprs.get(e).kind());
            v.push((kind, x.written_range(e).map(of), own.map(of)));
        }
        v
    };
    assert!(rows(6).len() > 40);
    assert_eq!(rows(6), rows(9), "the template's rows are those of the plain function");

    let kept = |name: &str, spec: bool| {
        let mut out = Vec::new();
        for d in ast.decls.ids() {
            let named = ast.decls.get(d).name().as_ident() == p.interner.get(name);
            let Some(body) = ast.decls.function(d).and_then(|f| f.body).filter(|_| named) else {
                continue;
            };
            if ast.spec_info(d).is_some() == spec {
                out.extend(
                    body_exprs(ast, body).into_iter().filter(|&e| ast.exprs.is_braced_element(e)),
                );
            }
        }
        for &e in &out {
            let end = ast.exprs.end_loc(e).expect("the closing brace");
            assert_eq!((text(ast.exprs.get(e).loc()), text(end)), (b'{', b'}'), "{name}");
        }
        out.len()
    };
    assert_eq!(kept("plain", false), 0, "outside a template");
    assert_eq!(kept("pattern", false), 9, "the pattern");
    assert_eq!(kept("pattern", true), 2, "the arguments `C(1)` and `g` are shared");
    assert_eq!(kept("nested", false), 1, "the generic lambda");
    assert_eq!(kept("nested", true), 1, "the rebuilt pattern of the generic lambda");
}

/// A refused braced argument in a template pattern is an error expression as
/// outside a template, not a kept element (WP-6441).
#[test]
fn refused_braced_argument_keeps_no_braces() {
    let p = parse_with_errors(
        r"
struct C { C(int); }; int rd(const C &); struct K { K(C); };
struct Ab { virtual void f() = 0; };
int ab(const Ab &);
template <class T> void f(int *p) { rd({p}); K k({p}); ab({}); }
",
        3,
    );
    let ex = &p.tu.ast.exprs;
    let kept = (1..=ex.len() as u32).map(kiln_ast::ExprId::new);
    assert_eq!(kept.filter(|&e| ex.is_braced_element(e)).count(), 0);
}

/// Only a single class element bound to a reference member can turn
/// aggregate initialization into a copy if the inner braces are lost
/// ([dcl.init.list]/3.2, WP-6441). Check which pattern nodes keep them.
#[test]
fn aggregate_member_braces_in_the_pattern() {
    let p = parse_src(
        r"
struct C { C(); C(const C &); };
struct R { const C &r; };
struct Two { const C &r; int n; };
struct Scalar { const int &r; };
struct Value { C c; };
template<class T> void pattern(C c, int i) {
  R yes = {{c}};
  Two multiple = {{c}, 1};
  Scalar scalar = {{i}};
  Value value = {{C()}};
}
",
    );
    let ex = &p.tu.ast.exprs;
    let kept: Vec<_> = (1..=ex.len() as u32)
        .map(kiln_ast::ExprId::new)
        .filter(|&e| ex.is_braced_element(e))
        .map(|e| p.sm.line_col(ex.get(e).loc()).unwrap().line)
        .collect();
    assert_eq!(kept, [8]);
}
