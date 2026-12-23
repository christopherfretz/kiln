//! Per-rule tests for template parsing (`spec/sema-templates.md` §2): the
//! template-parameter kind decision (§2.1) and the `<` rule (§2.2).

mod common;

use common::{opts19, parse, parse_with};
use kiln_parse::ParseOptions;

/// §2.1: each rule of the kind decision, one parameter per rule, in a list
/// whose defaulted parameters come last so no ordering rule fires.
#[test]
fn param_kind_decision() {
    let p = parse(
        "template <class T> concept C = true;\n\
         struct S { using type = int; };\n\
         struct Q;\n\
         template <typename T, class... Ts, typename S::type N, struct Q *q, C U,\n\
                   C auto V, auto W, template <class> class TT, typename = void>\n\
         void k();\n",
    );
    p.assert_clean();
    // Rule 1: `typename`/`class` followed by an identifier, `...`, `=`, `,`
    // or `>` introduces a type parameter.
    p.assert_dump("TemplateTypeParmDecl typename depth 0 index 0 T");
    p.assert_dump("TemplateTypeParmDecl class depth 0 index 1 ... Ts");
    p.assert_dump("TemplateTypeParmDecl typename depth 0 index 8\n");
    // Rule 2: `typename` followed by a nested-name-specifier starts a
    // non-type parameter whose type is a dependent-or-not typename type.
    p.assert_dump("NonTypeTemplateParmDecl 'typename S::type':'int' depth 0 index 2 N");
    // Rule 3: an elaborated `struct Q` is a non-type parameter.
    p.assert_dump("NonTypeTemplateParmDecl 'struct Q *' depth 0 index 3 q");
    // Rule 4: a concept name not followed by `auto` is a constrained type
    // parameter; followed by `auto`, a placeholder non-type parameter,
    // `referenced` by its immediately-declared constraint `C<decltype(V)>`
    // as in clang.
    p.assert_dump("TemplateTypeParmDecl class depth 0 index 4 U");
    p.assert_dump("NonTypeTemplateParmDecl referenced 'C auto' depth 0 index 5 V");
    // Rule 5: anything else is a non-type parameter (here `auto`), and
    // `template <...> class` a template template parameter.
    p.assert_dump("NonTypeTemplateParmDecl 'auto' depth 0 index 6 W");
    p.assert_dump("TemplateTemplateParmDecl depth 0 index 7 TT");
    p.assert_dump("TemplateTypeParmDecl class depth 1 index 0");
}

/// §2.1 (ordering): a pack that is not last and a missing default are
/// diagnosed on a class template but not on a function template.
#[test]
fn param_order_rules() {
    let p = parse("template <class... Ts, class U> struct A;\n");
    p.assert_diag("1:20 error: template parameter pack must be the last template parameter");
    let p = parse("template <class T = int, class U> struct B;\n");
    p.assert_diag("1:32 error: template parameter missing a default argument");
    p.assert_diag("1:21 note: previous default template argument defined here");
    parse("template <class T = int, class U> void f(U);\n").assert_clean();
    parse("template <class... Ts, class U> void g(U, Ts...);\n").assert_clean();
}

/// §2.2: with no template name on the left, `<` is less-than; `x < y > (0)`
/// is two comparisons.
#[test]
fn less_than_without_template_name() {
    let p = parse("int x = 1, y = 2;\nbool b = x < y > (0);\n");
    p.assert_dump(
        "BinaryOperator 'bool' '>'\n    |-ImplicitCastExpr 'int' <IntegralCast>\n    | `-BinaryOperator 'bool' '<'",
    );
    assert!(!p.dump.contains("TemplateArgument"), "{}", p.dump);
}

/// §2.2: a dependent member or qualified name without `template` is not a
/// template name, so `<` after it is less-than.
#[test]
fn less_than_after_dependent_name() {
    let p = parse("template <class T> void m(T t) { (void)(t.h < 1); (void)(T::n < 2); }\n");
    p.assert_clean();
    p.assert_dump("BinaryOperator '<dependent type>' '<'");
    p.assert_dump("CXXDependentScopeMemberExpr '<dependent type>' lvalue .h");
    p.assert_dump("DependentScopeDeclRefExpr '<dependent type>' lvalue");
}

/// §2.2: after a function template name `<` opens a template-argument list,
/// and `>` inside a parenthesized argument does not close it.
#[test]
fn template_args_after_function_template_name() {
    let p = parse(
        "template <class T> int f(T);\n\
         template <int N> int g();\n\
         template <class T, int M> int u(T t) { return f<T>(t) + g<(M > 2)>(); }\n",
    );
    p.assert_clean();
    p.assert_dump("UnresolvedLookupExpr '<dependent type>' lvalue (ADL) = 'f'");
    p.assert_dump("TemplateArgument type 'T'");
    p.assert_dump("TemplateArgument expr");
}

/// §2.2: `>>` closes two nested template-argument lists.
#[test]
fn double_angle_closes_two_lists() {
    let p = parse("template <class T> struct A {};\ntemplate <class T> void h(A<A<T>>);\n");
    p.assert_clean();
    p.assert_dump("ParmVarDecl 'A<A<T>>'");
}

/// §2.2: a dependent member followed by an unambiguous template-argument
/// list needs `template`; with it, the list parses.
#[test]
fn missing_template_keyword() {
    let p = parse("template <class T> void m(T t) { t.g<int>(); }\n");
    p.assert_diag("error: use 'template' keyword to treat 'g' as a dependent template name");
    let p = parse("template <class T> void m(T t) { t.g<1>(); }\n");
    p.assert_diag("error: missing 'template' keyword prior to dependent template name 'g'");
    let p = parse("template <class T> void m(T t) { t.template g<int>(); }\n");
    p.assert_clean();
    p.assert_dump("CXXDependentScopeMemberExpr '<dependent type>' lvalue .g");
}

/// [temp.names]/4, spec/parse.md §2.5: a template-id nested 2,000 deep
/// parses (each nested `<` resolved through the scan memo, linear in the
/// depth), and an expression `<` after a variable still is an operator
/// once the memo holds results for other indices.
#[test]
fn nested_template_ids_scan_memo() {
    let depth = 2000;
    let src = format!(
        "template <class T> struct W;\nusing D = {}char{};\nint a = 1, b = 2;\nbool c = a < b > 0;\n",
        "W<".repeat(depth),
        ">".repeat(depth)
    );
    // Each nesting level is a few parser frames: run with the stack the
    // driver gives the front end, not the test harness's 2 MiB.
    let p = std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || parse(&src))
        .expect("spawn")
        .join()
        .expect("parse thread");
    p.assert_clean();
    p.assert_dump("TypeAliasDecl D 'W<W<W<");
    p.assert_dump("BinaryOperator 'bool' '>'");
}

/// [temp.explicit]/4, [temp.names]/3 (WP-2547): an unqualified `v<...>` in
/// an explicit instantiation outside the namespace of the class template
/// `a::v` is not a template-name there; the suggested `a::v` is
/// instantiated (with the namespace error) and nothing named `b::v` is
/// declared: the only class `v` is the pattern, and the four specializations
/// are of `a::v`.
#[test]
fn explicit_instantiation_typo_declares_nothing() {
    let p = parse(
        "namespace a { template <class T> struct v {}; }\n\
         namespace b {\n\
         struct M {};\n\
         struct N {};\n\
         template struct v<M>;\n\
         extern template struct v<N>;\n\
         template class v<int>;\n\
         template union v<long>;\n\
         b::v *y;\n\
         }\n",
    );
    for line in [5, 6, 7, 8] {
        p.assert_diag(&format!("{line}:"));
    }
    p.assert_diag("no template named 'v'; did you mean 'a::v'?");
    p.assert_diag("explicit instantiation of 'a::v' must occur in namespace 'a'");
    p.assert_diag("9:4 error: no type named 'v' in namespace 'b'");
    let is_v = |l: &&str| l.split_whitespace().any(|w| w == "v");
    let records: Vec<&str> =
        p.dump.lines().filter(|l| l.contains("-CXXRecordDecl ")).filter(is_v).collect();
    assert_eq!(records.len(), 1, "one class `v` (the pattern):\n{}", p.dump);
    let specs =
        p.dump.lines().filter(|l| l.contains("-ClassTemplateSpecializationDecl ")).filter(is_v);
    assert_eq!(specs.count(), 4, "{}", p.dump);
    assert!(!p.diags.iter().any(|d| d.contains("ambiguous")), "{}", p.diags.join("\n"));
}

/// [temp.constr.order]: deduction guides whose constraints hold an atomic
/// constraint the enclosing argument makes invalid, through `M<Z>::G` and
/// through the alias template `M<Z>::A` (`spec/sema-templates.md` §6.6). The
/// same concept over the same argument is one atom and orders them; two
/// failing atoms are never equal. Here and not in the conformance corpus: two
/// constrained guides of one alias template share a written-reference key
/// header (WP-5740), which stops the corpus's keys sweep.
#[test]
fn guide_order_with_unsatisfied_atoms() {
    let src = r"
struct Y { static constexpr bool v = true, w = true; };
struct Z { static constexpr bool v = false, w = true; };
template <class X> concept Has = X::v;
template <class X> concept No = X::nope;
template <class X> concept Size = sizeof(X) == 4;
template <class X> concept C1 = X::w;
template <class X> concept C2 = C1<X> && X::v;

#define GUIDES(Name, First, Second) \
  template <class O> struct Name { \
    template <class T> struct G { \
      int r; \
      template <class Q> requires First constexpr G(T, Q) : r(1) {} \
      template <class Q> requires Second constexpr G(T, Q) : r(2) {} \
    }; \
    template <class T> using A = G<T>; \
  }; \
  template <class T> \
  constexpr auto g##Name(int) -> decltype(typename Name<Z>::G(T{}, 1), 1) { \
    return typename Name<Z>::G(T{}, 1).r; \
  } \
  template <class T> constexpr int g##Name(long) { return 0; } \
  template <class T> \
  constexpr auto a##Name(int) -> decltype(typename Name<Z>::A(T{}, 1), 1) { \
    return typename Name<Z>::A(T{}, 1).r; \
  } \
  template <class T> constexpr int a##Name(long) { return 0; }

// One atom: the second is more constrained.
GUIDES(Shared, (Has<typename O::x> || C1<T>), (Has<typename O::x> || C2<T>))
static_assert(gShared<Y>(0) == 2);
GUIDES(Kept, (No<O> || C1<T>), (No<O> || C2<T>))
static_assert(gKept<Y>(0) == 2 && aKept<Y>(0) == 2);

// Two expressions, two concepts or two arguments are two atoms: ambiguous,
// the fallback.
GUIDES(Plain, (O::a || C1<T>), (O::b || C2<T>))
static_assert(gPlain<Y>(0) == 0 && aPlain<Y>(0) == 0);
static_assert(gPlain<Z>(0) == 1 && aPlain<Z>(0) == 1);
GUIDES(Mapping, (Size<typename O::x> || C1<T>), (Size<typename O::y> || C2<T>))
static_assert(gMapping<Y>(0) == 0 && aMapping<Y>(0) == 0);
static_assert(gMapping<Z>(0) == 1 && aMapping<Z>(0) == 1);
GUIDES(Rest, (O::a || C1<T>), (O::b || C1<T>))
static_assert(gRest<Y>(0) == 0 && aRest<Y>(0) == 0);

// A failing atom in the more constrained one only.
GUIDES(Extra, (C1<T>), (C1<T> && (Size<typename O::x> || C2<T>)))
static_assert(gExtra<Y>(0) == 2 && aExtra<Y>(0) == 2);
static_assert(gExtra<Z>(0) == 1 && aExtra<Z>(0) == 1);
";
    parse_with(src, &opts19()).assert_clean();
    parse_with(src, &ParseOptions { clang_compat: 22, ..opts19() }).assert_clean();
}

/// [temp.constr.atomic]/2: `Has<typename O::x>` in both clauses is one atomic
/// constraint, not satisfied for `Z`, so the second constructor is the more
/// constrained one, and `M<Z>::A` below should be accepted. Through an alias
/// template each guide gets a `false` of its own for the atom, so the two are
/// ambiguous, as with clang 19 and 22. This pins a rejection kiln should not
/// give; WP-5702 corrects it.
#[test]
fn alias_guides_do_not_share_an_unsatisfied_atom() {
    let src = r"
struct Y { static constexpr bool v = true, w = true; };
struct Z { static constexpr bool v = false; };
template <class X> concept Has = X::v;
template <class X> concept C1 = X::v;
template <class X> concept C2 = C1<X> && X::w;
template <class O> struct M {
  template <class T> struct G {
    constexpr G(T, int) requires(Has<typename O::x> || C1<T>) {}
    constexpr G(T, int) requires(Has<typename O::x> || C2<T>) {}
  };
  template <class T> using A = G<T>;
};
constexpr M<Z>::A a{Y{}, 1};
";
    for p in [
        parse_with(src, &opts19()),
        parse_with(src, &ParseOptions { clang_compat: 22, ..opts19() }),
    ] {
        p.assert_diag("error: ambiguous deduction for template arguments of 'M<Z>::A'");
        assert_eq!(p.problems().len(), 1, "{:?}", p.problems());
    }
}
