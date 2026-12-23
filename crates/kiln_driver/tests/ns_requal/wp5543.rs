//! WP-5543: qualified calls to static member functions (and static member
//! function templates) whose overloads in class `C` all take `const char*`
//! at the literal's position prove runtime pointer decay.

use kiln_ast::decl::{DeclKind, TemplLinkKind};
use kiln_ast::dump::AstNames;
use kiln_ast::expr::ExprKind;
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_driver::front_end::{FrontEnd, run_front_end};
use kiln_driver::{
    HoldersInexactReason, StringizedHolders, StringizedKind, stringized_literal_holders,
    stringized_literal_kind,
};

use super::{RequalSession, Scratch, ns, options};

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

const CLIENT_REDUCTION: &str = r#"
namespace llvm {struct StringRef { StringRef(const char*); };}
namespace std {struct string { string(const char*); };}
struct Result { operator bool() const; };
struct EqHelper { template<typename A,typename B> static Result Compare(const char*,const char*,const A&, const B&); };
template<int HE, typename S> int hashWithBuilder(S);
#define EXPECT_EQ(a,b) if (const Result ar = EqHelper::Compare(#a,#b,a,b)) {} else {}
template<int HE> struct Test {void TestBody(){ EXPECT_EQ(hashWithBuilder<HE>(std::string("123")), hashWithBuilder<HE>(llvm::StringRef("123"))); }};
void run() {Test<0>().TestBody(); Test<1>().TestBody(); Test<2>().TestBody(); Test<3>().TestBody(); Test<4>().TestBody(); Test<5>().TestBody();}
"#;

const REAL_OVERLOAD_SET: &str = r"
namespace std {
template<bool B, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<class T> struct is_integral { static constexpr bool value = false; };
template<> struct is_integral<int> { static constexpr bool value = true; };
template<> struct is_integral<long long> { static constexpr bool value = true; };
template<class T> struct is_pointer { static constexpr bool value = false; };
template<class T> struct is_pointer<T*> { static constexpr bool value = true; };
using nullptr_t = decltype(nullptr);
}
using BiggestInt = long long;
struct AssertionResult { operator bool() const; };
class EqHelper { public:
  template <typename T1, typename T2, typename std::enable_if<!std::is_integral<T1>::value || !std::is_pointer<T2>::value>::type* = nullptr>
  static AssertionResult Compare(const char* lhs_expression, const char* rhs_expression, const T1& lhs, const T2& rhs);
  static AssertionResult Compare(const char* lhs_expression, const char* rhs_expression, BiggestInt lhs, BiggestInt rhs);
  template <typename T>
  static AssertionResult Compare(const char* lhs_expression, const char* rhs_expression, std::nullptr_t, T* rhs);
};
struct Box {};
#define EXPECT_EQ(a,b) if (const AssertionResult gtest_ar = EqHelper::Compare(#a,#b,a,b)) {} else {}
void plain_three(int* p, Box b) {
  EXPECT_EQ(1LL, 2LL);
  EXPECT_EQ(nullptr, p);
  EXPECT_EQ(b, b);
}
template<class T> void fn_template_three(T lhs, T rhs) {
  EXPECT_EQ(lhs, rhs);
}
template<class T> struct TypedTest {
  void TestBody(T lhs, T rhs, int* p) {
    EXPECT_EQ(lhs, rhs);
    EXPECT_EQ(nullptr, p);
  }
};
void run_all(int* p, Box b) {
  plain_three(p, b);
  fn_template_three<BiggestInt>(1LL, 2LL);
  fn_template_three<Box>(b, b);
  TypedTest<BiggestInt>().TestBody(1LL, 2LL, p);
  TypedTest<Box>().TestBody(b, b, p);
}
";

#[derive(Debug, PartialEq, Eq)]
struct HoldersSnap {
    holders: Vec<(String, StringizedKind)>,
    exact: bool,
    inexact_reason: Option<HoldersInexactReason>,
    verdict: StringizedKind,
}

fn is_pattern_fn(ast: &Ast, d: DeclId) -> bool {
    if ast.decls.function(d).is_some_and(|f| {
        matches!(
            f.templ.get(),
            Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
        )
    }) {
        return true;
    }
    let mut ctx = ast.decls.get(d).ctx();
    while let Some(c) = ctx {
        if ast.decls.get(c).kind() == DeclKind::ClassTemplatePartialSpecialization
            || ast.decls.record(c).is_some_and(|r| {
                matches!(
                    r.templ.get(),
                    Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
                )
            })
        {
            return true;
        }
        ctx = ast.decls.get(c).ctx();
    }
    false
}

fn holders_snap(ast: &Ast, r: &StringizedHolders) -> HoldersSnap {
    let names = AstNames::new(ast);
    let holders = r
        .holders
        .iter()
        .map(|h| {
            let suffix = if is_pattern_fn(ast, h.holder) { " [pattern]" } else { "" };
            (format!("{}{suffix}", names.decl_key(h.holder)), h.kind)
        })
        .collect();
    HoldersSnap { holders, exact: r.exact, inexact_reason: r.inexact_reason, verdict: r.verdict }
}

fn parse_std<T: Send>(
    std_flag: &str,
    compat: u8,
    src: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>, &RequalSession<'_, '_>) -> T + Send,
) -> T {
    let full = format!("namespace wp5543_dummy {{}}\n{src}");
    let scratch = Scratch::new();
    let path = scratch.write("probe.cpp", &full);
    let args = [
        format!("-std={std_flag}"),
        "-fsyntax-only".to_owned(),
        TARGET.to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let report = run_front_end("kiln++", &args, options(), |fe| {
        let opening = ns(fe.ast, &["wp5543_dummy"]);
        let session = RequalSession::with_retained_openings(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[opening],
            fe.ast.symbols().intern("acme"),
            &[],
        )
        .unwrap();
        check(fe, &session)
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{std_flag} compat {compat}: {:?}\n{full}", report.first_error);
    report.value.expect("no translation unit")
}

fn stringized_lits(ast: &Ast) -> Vec<(ExprId, String)> {
    let mut out = Vec::new();
    for idx in 1..=ast.exprs.len() {
        let e = ExprId::new(idx as u32);
        if ast.exprs.get(e).kind() == ExprKind::StringLiteral {
            let is_macro = ast.string_token_locs(e).any(|l| !l.is_file());
            if is_macro {
                let s = String::from_utf8_lossy(ast.strings.bytes(ast.exprs.string_lit(e)))
                    .into_owned();
                out.push((e, s));
            }
        }
    }
    out
}

fn assert_single_macro_lit_verdict(std_flag: &str, src: &str, needle: &str, want: StringizedKind) {
    for compat in [19u8, 22u8] {
        parse_std(std_flag, compat, src, |fe, session| {
            let lits = stringized_lits(fe.ast);
            let (lit, _) = lits
                .into_iter()
                .find(|(_, s)| s == needle)
                .unwrap_or_else(|| panic!("literal {needle:?} not found in:\n{src}"));
            let h = stringized_literal_holders(session, lit);
            assert!(h.exact, "expected exact holders for {needle:?} (compat {compat}): {h:?}");
            assert_eq!(
                h.verdict, want,
                "wrong verdict for {needle:?} (compat {compat}): {h:?}\n{src}"
            );
            if h.holders.len() == 1 && !is_pattern_fn(fe.ast, h.holders[0].holder) {
                let loc = fe.ast.string_token_locs(lit).next().unwrap();
                assert_eq!(
                    stringized_literal_kind(session, loc),
                    want,
                    "location query mismatch for {needle:?} (compat {compat})"
                );
            }
        });
    }
}

#[test]
fn typed_test_expect_eq_reduction_decays_all_instantiations() {
    for compat in [19u8, 22u8] {
        parse_std("c++17", compat, CLIENT_REDUCTION, |fe, session| {
            let lits = stringized_lits(fe.ast);
            let expect_lits: Vec<_> =
                lits.into_iter().filter(|(_, s)| s.starts_with("hashWithBuilder")).collect();
            assert_eq!(expect_lits.len(), 2, "expected both #a and #b stringized literals");
            for (lit, text) in expect_lits {
                let got = holders_snap(fe.ast, &stringized_literal_holders(session, lit));
                assert_eq!(
                    got,
                    HoldersSnap {
                        holders: vec![
                            ("Test::TestBody() [pattern]".to_owned(), StringizedKind::Deferred),
                            ("Test<0>::TestBody()".to_owned(), StringizedKind::Decays),
                            ("Test<1>::TestBody()".to_owned(), StringizedKind::Decays),
                            ("Test<2>::TestBody()".to_owned(), StringizedKind::Decays),
                            ("Test<3>::TestBody()".to_owned(), StringizedKind::Decays),
                            ("Test<4>::TestBody()".to_owned(), StringizedKind::Decays),
                            ("Test<5>::TestBody()".to_owned(), StringizedKind::Decays),
                        ],
                        exact: true,
                        inexact_reason: None,
                        verdict: StringizedKind::Deferred,
                    },
                    "compat {compat} literal {text:?}"
                );
            }
        });
    }
}

#[test]
fn real_three_overload_set_plain_fn_template_and_typed_test() {
    for compat in [19u8, 22u8] {
        parse_std("c++17", compat, REAL_OVERLOAD_SET, |fe, session| {
            let lits = stringized_lits(fe.ast);
            assert_eq!(lits.len(), 12, "6 EXPECT_EQ sites * 2 stringized args");
            for (lit, text) in lits {
                let h = stringized_literal_holders(session, lit);
                assert!(h.exact, "compat {compat} literal {text:?} should be exact");
                assert!(
                    !h.holders.is_empty(),
                    "compat {compat} literal {text:?} should have holders"
                );
                let mut saw_concrete_decays = false;
                for hh in &h.holders {
                    if is_pattern_fn(fe.ast, hh.holder) {
                        assert!(
                            matches!(hh.kind, StringizedKind::Deferred | StringizedKind::Decays),
                            "compat {compat} pattern holder for {text:?}: {:?}",
                            hh.kind
                        );
                    } else {
                        assert_eq!(
                            hh.kind,
                            StringizedKind::Decays,
                            "compat {compat} concrete holder for {text:?} should decay"
                        );
                        saw_concrete_decays = true;
                    }
                }
                assert!(
                    saw_concrete_decays,
                    "expected at least one concrete Decays holder for {text:?}"
                );
                if h.holders.len() == 1 {
                    let loc = fe.ast.string_token_locs(lit).next().unwrap();
                    assert_eq!(stringized_literal_kind(session, loc), StringizedKind::Decays);
                }
            }
        });
    }
}

#[test]
fn positives_alias_qualifier_inline_ns_nonstatic_uniform_and_visibility() {
    // Typedef alias for `C`, inline namespace enclosing `C`, a non-static sibling
    // overload that also takes exact `const char*` at `i`, and a sole declaration
    // carrying `visibility("default")` all qualify.
    let src = r#"
inline namespace inl {
struct H {
  __attribute__((visibility("default")))
  static int check(const char* s, int v);
  template<class T>
  static int check(const char* s, const T& v);
  int check(const char* s, double v);
};
}
using HAlias = H;
#define CALL(e) HAlias::check(#e, 1)
#define CALL_T(e) inl::H::check(#e, "ok")
int run() {
  int a = CALL(pos_non_tmpl);
  int b = CALL_T(pos_tmpl);
  return a + b;
}
"#;
    assert_single_macro_lit_verdict("c++20", src, "pos_non_tmpl", StringizedKind::Decays);
    assert_single_macro_lit_verdict("c++20", src, "pos_tmpl", StringizedKind::Decays);
}

#[allow(clippy::too_many_lines)]
#[test]
fn refusals_non_uniform_overload_parameter_types() {
    // 1. Sibling overload with `const T&` at position i.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(const char*, int);
  template<class T> static int check(const T&, double);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_const_t); }
",
        "ref_const_t",
        StringizedKind::Unknown,
    );

    // 2. Sibling overload with `T` at position i.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(const char*, int);
  template<class T> static int check(T, double);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_val_t); }
",
        "ref_val_t",
        StringizedKind::Unknown,
    );

    // 3a. Sibling overload with `const char (&)[N]` at position i (not selected -> Unknown).
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(const char*, int);
  template<unsigned long N> static int check(const char (&)[N], double);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_arr_sibling); }
",
        "ref_arr_sibling",
        StringizedKind::Unknown,
    );

    // 3b. Selected overload with `const char (&)[N]` at position i -> LengthObserved.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  template<unsigned long N> static int check(const char (&)[N], int);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_arr_selected); }
",
        "ref_arr_selected",
        StringizedKind::LengthObserved,
    );

    // 4. Overload taking a class / string_view-like type at position i.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct SV { SV(const char*); };
struct H {
  static int check(const char*, int);
  static int check(SV, double);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_sv); }
",
        "ref_sv",
        StringizedKind::Unknown,
    );

    // 5. Top-level `const char* const` at position i: our reading of "exact
    //    `const char*`" requires empty top-level qualifiers on the pointer
    //    parameter, so `const char* const` refuses as Unknown.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  template<class T> static int check(const char* const, T);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_const_ptr); }
",
        "ref_const_ptr",
        StringizedKind::Unknown,
    );

    // 6. Sibling overload taking `char*` at position i.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(const char*, int);
  static int check(char*, double);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_mut_char_ptr); }
",
        "ref_mut_char_ptr",
        StringizedKind::Unknown,
    );

    // 7. `const void*` at position i (unlike D1 free calls, static member rule
    //    requires exact `const char*`).
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(const void*, int);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_const_void_ptr); }
",
        "ref_const_void_ptr",
        StringizedKind::Unknown,
    );

    // 8. Array parameter `const char s[10]` adjusted to `const char*` (non-null
    //    `original_ty`) refuses as not exact `const char*`.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(const char s[10], int);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_adj_array_param); }
",
        "ref_adj_array_param",
        StringizedKind::Unknown,
    );

    // 9a. Out-of-line template redeclaration changing the parameter spelling to
    //     `const char* const` refuses because every template redeclaration is checked.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  template<class T> static int check(const char*, T);
};
template<class T> int H::check(const char* const, T) { return 0; }
#define M(x) H::check(#x, 1)
int run() { return M(ref_redecl_const_ptr); }
",
        "ref_redecl_const_ptr",
        StringizedKind::Unknown,
    );

    // 9b. Out-of-line non-template redeclaration changing the parameter spelling
    //     to `const char* const` refuses because every method redeclaration is checked.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(const char*, int);
};
int H::check(const char* const, int) { return 0; }
#define M(x) H::check(#x, 1)
int run() { return M(ref_nontmpl_redecl_const_ptr); }
",
        "ref_nontmpl_redecl_const_ptr",
        StringizedKind::Unknown,
    );

    // 10. Non-static sibling overload with a non-`const char*` parameter at i.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(const char*, int);
  int check(int, int);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_nonstatic_bad_param); }
",
        "ref_nonstatic_bad_param",
        StringizedKind::Unknown,
    );

    // 11. Variadic static member where literal lands in `...`.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(int, ...);
};
#define M(x) H::check(1, #x)
int run() { return M(ref_variadic); }
",
        "ref_variadic",
        StringizedKind::Unknown,
    );
}

#[allow(clippy::too_many_lines)]
#[test]
fn refusals_packs_explicit_targs_class_templates_using_and_call_shapes() {
    // 1. Parameter pack before i (even when parameter i itself is `const char*`).
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(int, const char*);
  template<class... Ts> static int check(Ts..., const char*);
};
#define M(x) H::check(1, #x)
int run() { return M(ref_pack_before_i); }
",
        "ref_pack_before_i",
        StringizedKind::Unknown,
    );

    // 2. Parameter pack at i.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(int, const char*);
  template<class... Ts> static int check(int, Ts...);
};
#define M(x) H::check(1, #x)
int run() { return M(ref_pack_at_i); }
",
        "ref_pack_at_i",
        StringizedKind::Unknown,
    );

    // 3. Explicit template arguments at call site.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  template<class T> static int check(const char*, T);
};
#define M(x) H::check<int>(#x, 1)
int run() { return M(ref_explicit_targs); }
",
        "ref_explicit_targs",
        StringizedKind::Unknown,
    );

    // 4. `C` is a class template.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
template<class U> struct H {
  template<class T> static int check(const char*, T);
};
#define M(x) H<int>::check(#x, 1)
int run() { return M(ref_class_template); }
",
        "ref_class_template",
        StringizedKind::Unknown,
    );

    // 5. `C` is a local class.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
#define M(x) H::check(#x, 1)
int run() {
  struct H { static int check(const char*, int) { return 0; } };
  return M(ref_local_class);
}
",
        "ref_local_class",
        StringizedKind::Unknown,
    );

    // 6. Using-declaration of a base's overload in `C` (both selecting the
    //    base's overload and selecting `C`'s own overload).
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct Base {
  static int check(const char*, double);
};
struct Der : Base {
  using Base::check;
  template<class T> static int check(const char*, T);
};
#define M_OWN(x) Der::check(#x, 1)
#define M_BASE(x) Der::check(#x, 1.0)
int run() { return M_OWN(ref_using_own) + M_BASE(ref_using_base); }
",
        "ref_using_own",
        StringizedKind::Unknown,
    );
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct Base {
  static int check(const char*, double);
};
struct Der : Base {
  using Base::check;
  template<class T> static int check(const char*, T);
};
#define M_OWN(x) Der::check(#x, 1)
#define M_BASE(x) Der::check(#x, 1.0)
int run() { return M_OWN(ref_using_own) + M_BASE(ref_using_base); }
",
        "ref_using_base",
        StringizedKind::Unknown,
    );

    // 7. Derived qualifier `Sub::check(...)` reaching inherited `Base::check`
    //    without declaring `check` in `Sub` (qualifier class != owning class).
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct Base {
  static int check(const char*, int);
};
struct Sub : Base {};
#define M(x) Sub::check(#x, 1)
int run() { return M(ref_derived_qual); }
",
        "ref_derived_qual",
        StringizedKind::Unknown,
    );

    // 8. Unqualified call from a member of `C`.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
#define M(x) check(#x, 1)
struct H {
  template<class T> static int check(const char*, T);
  int run() { return M(ref_unqual_in_c); }
};
",
        "ref_unqual_in_c",
        StringizedKind::Unknown,
    );

    // 9. Unqualified call from a member of a class derived from `C`.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
#define M(x) check(#x, 1)
struct Base {
  template<class T> static int check(const char*, T);
};
struct Der : Base {
  int run() { return M(ref_unqual_in_der); }
};
",
        "ref_unqual_in_der",
        StringizedKind::Unknown,
    );

    // 10. Non-static member template called on an object.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  template<class T> int check(const char*, T);
};
#define M(x) h.check(#x, 1)
int run(H h) { return M(ref_nonstatic_obj); }
",
        "ref_nonstatic_obj",
        StringizedKind::Unknown,
    );

    // 11. Callee through a function pointer.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  template<class T> static int check(const char*, T);
};
#define M(x) fp(#x, 1)
int run() {
  int (*fp)(const char*, int) = &H::check<int>;
  return M(ref_fn_ptr);
}
",
        "ref_fn_ptr",
        StringizedKind::Unknown,
    );

    // 12. Explicit object parameter (C++23 deducing this) on a sibling overload
    //     whose own parameter at index i is `const char*`.
    assert_single_macro_lit_verdict(
        "c++23",
        r"
struct H {
  static int check(int, const char*);
  int check(this H&, const char*);
};
#define M(x) H::check(1, #x)
int run() { return M(ref_explicit_obj); }
",
        "ref_explicit_obj",
        StringizedKind::Unknown,
    );

    // 13. Non-function member (tag) of the same name in `C`.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  struct check {};
  static int check(const char*, int);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_tag_member); }
",
        "ref_tag_member",
        StringizedKind::Unknown,
    );

    // 14. Namespace-scope function template (out of scope).
    assert_single_macro_lit_verdict(
        "c++20",
        r"
namespace ns_helper {
  template<class T> int check(const char*, T);
}
#define M(x) ns_helper::check(#x, 1)
int run() { return M(ref_ns_fn_tmpl); }
",
        "ref_ns_fn_tmpl",
        StringizedKind::Unknown,
    );

    // 15. Parenthesized callee `(H::check)(...)`.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(const char*, int);
};
#define M(x) (H::check)(#x, 1)
int run() { return M(ref_paren_callee); }
",
        "ref_paren_callee",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusals_constexpr_consteval_and_attributes() {
    // 1. `constexpr` static member function template.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  template<class T> static constexpr int check(const char*, T) { return 0; }
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_constexpr_tmpl); }
",
        "ref_constexpr_tmpl",
        StringizedKind::Unknown,
    );

    // 2. `consteval` static member function template.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  template<class T> static consteval int check(const char*, T) { return 0; }
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_consteval_tmpl); }
",
        "ref_consteval_tmpl",
        StringizedKind::Unknown,
    );

    // 3. Explicit specialization marked `constexpr` while primary pattern is not.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  template<class T> static int check(const char*, T) { return 0; }
};
template<> constexpr int H::check<int>(const char*, int) { return 0; }
#define M(x) H::check(#x, 1)
int run() { return M(ref_explicit_spec_constexpr); }
",
        "ref_explicit_spec_constexpr",
        StringizedKind::Unknown,
    );

    // 4. Disallowed attribute on the pattern.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  template<class T>
  __attribute__((noinline))
  static int check(const char*, T);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_attr_pattern); }
",
        "ref_attr_pattern",
        StringizedKind::Unknown,
    );

    // 5. `format` attribute on a static member (never allowed at a fixed
    //    `const char*` position).
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  __attribute__((format(printf, 1, 2)))
  static int check(const char*, ...);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_attr_format); }
",
        "ref_attr_format",
        StringizedKind::Unknown,
    );

    // 6. Parameter attribute on the pattern (`HAS_ATTRS` on the `ParmVar`).
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  template<class T>
  static int check(const char* p __attribute__((unused)), T);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_param_attr); }
",
        "ref_param_attr",
        StringizedKind::Unknown,
    );

    // 7. Attribute on a redeclaration chain (even `visibility` refuses when
    //    `!single`).
    assert_single_macro_lit_verdict(
        "c++20",
        r#"
struct H {
  template<class T>
  __attribute__((visibility("default")))
  static int check(const char*, T);
};
template<class T> int H::check(const char*, T) { return 0; }
#define M(x) H::check(#x, 1)
int run() { return M(ref_attr_redecl); }
"#,
        "ref_attr_redecl",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_enable_if_non_template_sibling() {
    assert_single_macro_lit_verdict(
        "c++20",
        r#"
struct Short {};
struct Long {};
struct H {
  static Short check(const char* s, int v);
  static Long check(const char* s, long v)
      __attribute__((enable_if(__builtin_strlen(s) > 5, "long")));
};
#define M(x) H::check(#x, 1L)
void run() { M(abc); }
"#,
        "abc",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_enable_if_template_sibling() {
    assert_single_macro_lit_verdict(
        "c++20",
        r#"
struct Short {};
struct Long {};
struct H {
  template<class T> static Short check(const char*, const T&);
  template<class T> static Long check(const char* s, T*)
      __attribute__((enable_if(__builtin_strlen(s) > 5, "long")));
};
#define M(x) H::check(#x, (int*)0)
void run() { M(abc); }
"#,
        "abc",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_enable_if_non_static_sibling() {
    assert_single_macro_lit_verdict(
        "c++20",
        r#"
struct Short {};
struct Long {};
struct H {
  static Short check(const char* s, int v);
  Long check(const char* s, long v)
      __attribute__((enable_if(__builtin_strlen(s) > 5, "long")));
};
#define M(x) H::check(#x, 1)
void run() { M(abc); }
"#,
        "abc",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_enable_if_deleted_sibling() {
    assert_single_macro_lit_verdict(
        "c++20",
        r#"
struct Short {};
struct Long {};
struct H {
  static Short check(const char* s, int v);
  static Long check(const char* s, long v)
      __attribute__((enable_if(__builtin_strlen(s) > 5, "long"))) = delete;
};
#define M(x) H::check(#x, 1L)
void run() { M(abc); }
"#,
        "abc",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_enable_if_ambiguity_pair() {
    assert_single_macro_lit_verdict(
        "c++20",
        r#"
struct H {
  static int check(const char*, int, long);
  static int check(const char* s, long, int)
      __attribute__((enable_if(__builtin_strlen(s) > 5, "long")));
};
#define M(x) H::check(#x, 1, 1)
int run() { return M(abc); }
"#,
        "abc",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_enable_if_eq_helper_shape() {
    let src = r#"
struct Eq {
  template<class A, class B>
  static int Compare(const char*, const char*, const A&, const B&) { return 1; }
  static int Compare(const char* a, const char*, long long, long long)
      __attribute__((enable_if(__builtin_strlen(a) > 5, "long"))) { return 2; }
};
#define EQ(a, b) Eq::Compare(#a, #b, a, b)
template<class T>
struct Test {
  int TestBody() {
    T abc = 1;
    T x = 1;
    return EQ(abc, x);
  }
};
int run() { return Test<long long>().TestBody(); }
"#;
    for compat in [19u8, 22u8] {
        parse_std("c++20", compat, src, |fe, session| {
            let (lit, _) =
                stringized_lits(fe.ast).into_iter().find(|(_, s)| s == "abc").expect("literal abc");
            let report = stringized_literal_holders(session, lit);
            assert!(report.exact, "compat {compat}: {report:?}");
            assert_eq!(report.verdict, StringizedKind::Unknown, "compat {compat}: {report:?}");
            let inst_holders: Vec<_> =
                report.holders.iter().filter(|h| !is_pattern_fn(fe.ast, h.holder)).collect();
            assert_eq!(inst_holders.len(), 1, "compat {compat}: {report:?}");
            assert_eq!(
                inst_holders[0].kind,
                StringizedKind::Unknown,
                "compat {compat}: {report:?}"
            );
        });
    }
}

#[test]
fn refusal_enable_if_content_condition() {
    assert_single_macro_lit_verdict(
        "c++20",
        r#"
struct Short {};
struct Long {};
struct H {
  static Short check(const char* s, int v);
  static Long check(const char* s, long v)
      __attribute__((enable_if(s[0] == 'a', "starts-a")));
};
#define M(x) H::check(#x, 1L)
void run() { M(xbc); }
"#,
        "xbc",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_selected_explicit_specialization() {
    // 1. `diagnose_if` on a redeclaration after the specialization's definition.
    assert_single_macro_lit_verdict(
        "c++20",
        r#"
struct L { template<class T> static int check(const char* s, T); };
template<> int L::check<int>(const char* s, int) { return 0; }
template<> int L::check<int>(const char* s, int)
    __attribute__((diagnose_if(__builtin_strlen(s) > 5, "too long", "error")));
#define M(x) L::check(#x, 1)
void run() { M(abc); }
"#,
        "abc",
        StringizedKind::Unknown,
    );

    // 2. Harmless unknown attribute on explicit specialization.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct L { template<class T> static int check(const char*, T); };
template<> [[foo::bar]] int L::check<int>(const char*, int);
#define M(x) L::check(#x, 1)
int run() { return M(exp_unknown_attr); }
",
        "exp_unknown_attr",
        StringizedKind::Unknown,
    );

    // 3. Harmless unknown parameter attribute on explicit specialization.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct L { template<class T> static int check(const char*, T); };
template<> int L::check<short>([[foo::bar]] const char*, short);
#define M(x) L::check(#x, (short)1)
int run() { return M(exp_param_unknown_attr); }
",
        "exp_param_unknown_attr",
        StringizedKind::Unknown,
    );

    // 4. `noinline` redeclared after explicit specialization's definition.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct F { template<class T> static int check(const char*, T); };
template<> int F::check<int>(const char*, int) { return 0; }
template<> __attribute__((noinline)) int F::check<int>(const char*, int);
#define M(x) F::check(#x, 1)
int run() { return M(exp_noinline_after_def); }
",
        "exp_noinline_after_def",
        StringizedKind::Unknown,
    );

    // 5. Plain explicit specialization with no attributes still refuses.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct P { template<class T> static int check(const char*, T); };
template<> int P::check<int>(const char*, int) { return 0; }
#define M(x) P::check(#x, 1)
int run() { return M(exp_plain); }
",
        "exp_plain",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_any_explicit_specialization() {
    // Any explicit specialization of a member template of the name in `C`
    // refuses the whole name (selected or not, attributes or not).
    // 1. Non-selected template call and non-template sibling call.
    assert_single_macro_lit_verdict(
        "c++20",
        r#"
struct S {
  template<class T> static int check(const char* s, T) { return 1; }
  static int check(const char* s, int) { return 2; }
};
template<> int S::check<int>(const char* s, int) { return 3; }
template<> int S::check<int>(const char* s, int)
    __attribute__((diagnose_if(__builtin_strlen(s) > 5, "too long", "error")));
#define M(x) S::check(#x, 1.0)
int run() { return M(non_sel_tmpl); }
"#,
        "non_sel_tmpl",
        StringizedKind::Unknown,
    );

    assert_single_macro_lit_verdict(
        "c++20",
        r#"
struct S {
  template<class T> static int check(const char* s, T) { return 1; }
  static int check(const char* s, int) { return 2; }
};
template<> int S::check<int>(const char* s, int) { return 3; }
template<> int S::check<int>(const char* s, int)
    __attribute__((diagnose_if(__builtin_strlen(s) > 5, "too long", "error")));
#define M(x) S::check(#x, 1)
int run() { return M(non_sel_nontmpl); }
"#,
        "non_sel_nontmpl",
        StringizedKind::Unknown,
    );

    // 2. Explicit specialization carrying `enable_if` (both short and long literals Unknown).
    let enable_if_src = r#"
struct Short {};
struct Long {};
struct S {
  template<class T> static Long check(const char*, T);
  static Short check(const char*, long);
};
template<> Long S::check<int>(const char* s, int)
    __attribute__((enable_if(__builtin_strlen(s) > 5, "")));
#define M(x) S::check(#x, 1)
void run() { M(abc); M(abcdefgh); }
"#;
    for compat in [19u8, 22u8] {
        parse_std("c++20", compat, enable_if_src, |fe, session| {
            let lits = stringized_lits(fe.ast);
            assert_eq!(lits.len(), 2, "compat {compat}");
            for (lit, text) in lits {
                let report = stringized_literal_holders(session, lit);
                assert!(report.exact, "compat {compat} {text}: {report:?}");
                assert_eq!(
                    report.verdict,
                    StringizedKind::Unknown,
                    "compat {compat} {text}: {report:?}"
                );
            }
        });
    }

    // 3. Deleted, default-argument, and differing-return-type non-selected explicit specs.
    for (label, src, lit_text) in [
        (
            "deleted_spec",
            r"
struct S { template<class T> static int check(const char*, T); };
template<> int S::check<int>(const char*, int) = delete;
#define M(x) S::check(#x, 1.0)
int run() { return M(spec_del); }
",
            "spec_del",
        ),
        (
            "default_arg_spec",
            r"
struct S { template<class T> static int check(const char*, T, int = 0); };
template<> int S::check<int>(const char*, int, int);
#define M(x) S::check(#x, 1.0)
int run() { return M(spec_def); }
",
            "spec_def",
        ),
        (
            "return_type_spec",
            r"
struct S { template<class T> static T check(const char*, T); };
template<> int S::check<int>(const char*, int) { return 0; }
#define M(x) S::check(#x, 1.0)
double run() { return M(spec_ret); }
",
            "spec_ret",
        ),
    ] {
        assert_single_macro_lit_verdict("c++20", src, lit_text, StringizedKind::Unknown);
        let _ = label;
    }
}

#[test]
fn refusal_friend_declaration_of_same_name() {
    // Non-template namespace-scope friend alone (no friend template) must refuse.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(const char*, int);
  friend char check(const char*, int);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_friend_nontmpl_only); }
",
        "ref_friend_nontmpl_only",
        StringizedKind::Unknown,
    );

    // Friend template declaring a namespace-scope template of the same name refuses.
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H {
  static int check(const char*, int);
  template<unsigned long N> friend char check(const char (&)[N], int);
};
#define M(x) H::check(#x, 1)
int run() { return M(ref_friend_tmpl_only); }
",
        "ref_friend_tmpl_only",
        StringizedKind::Unknown,
    );
}

#[test]
fn accept_non_candidate_friend_declarations() {
    // Friend declarations naming another class's member, a namespace-scope
    // template specialization, another class's member template, or `H`'s own
    // member do not add a member to `H` and keep `Decays`.
    for (src, lit_text) in [
        (
            r"
struct O { static int check(const char*, int); };
struct H { static int check(const char*, int); friend int O::check(const char*, int); };
#define M(x) H::check(#x, 1)
void run() { M(fr_other_cls); }
",
            "fr_other_cls",
        ),
        (
            r"
template<class T> int check(const char*, T);
struct H { static int check(const char*, int); friend int ::check<int>(const char*, int); };
#define M(x) H::check(#x, 1)
void run() { M(fr_ns_spec); }
",
            "fr_ns_spec",
        ),
        (
            r"
struct O { template<class T> static int check(const char*, T); };
struct H { static int check(const char*, int); template<class T> friend int O::check(const char*, T); };
#define M(x) H::check(#x, 1)
void run() { M(fr_other_tmpl); }
",
            "fr_other_tmpl",
        ),
    ] {
        assert_single_macro_lit_verdict("c++20", src, lit_text, StringizedKind::Decays);
    }

    // WP-5580: a friend declaration naming `H::check` inside `H` itself now
    // refuses `H::check` (whole-name friend refusal is form-independent).
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct H { static int check(const char*, int); friend int H::check(const char*, int); };
#define M(x) H::check(#x, 1)
void run() { M(fr_self); }
",
        "fr_self",
        StringizedKind::Unknown,
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn refusal_befriended_member_template_specialization() {
    // Every friend declaration naming a member of a class refuses that name in
    // the class unconditionally (WP-5580) — with or without attributes.
    for src in [
        // 1. Explicit template-id `S::check<int>` with `diagnose_if`.
        r#"
struct S { template<class T> static int check(const char* s, T); };
struct X {
  friend int S::check<int>(const char* s, int)
      __attribute__((diagnose_if(__builtin_strlen(s) > 5, "too long", "error")));
};
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        // 2. Deduced spelling `S::check(const char*, int)` with `diagnose_if`.
        r#"
struct S { template<class T> static int check(const char* s, T); };
struct X {
  friend int S::check(const char* s, int)
      __attribute__((diagnose_if(__builtin_strlen(s) > 5, "too long", "error")));
};
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        // 3. Empty template-id `S::check<>` with `diagnose_if`.
        r#"
struct S { template<class T> static int check(const char* s, T); };
struct X {
  friend int S::check<>(const char* s, int)
      __attribute__((diagnose_if(__builtin_strlen(s) > 5, "too long", "error")));
};
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        // 4. Friend after the specialization was already implicitly instantiated.
        r#"
struct S { template<class T> static int check(const char* s, T) { return 0; } };
#define M(x) S::check(#x, 1)
void run() { M(abc); }
struct X {
  friend int S::check<int>(const char* s, int)
      __attribute__((diagnose_if(__builtin_strlen(s) > 5, "too long", "error")));
};
"#,
        // 5. Friend after an explicit instantiation of the specialization.
        r#"
struct S { template<class T> static int check(const char* s, T) { return 0; } };
template int S::check<int>(const char*, int);
struct X {
  friend int S::check<int>(const char* s, int)
      __attribute__((diagnose_if(__builtin_strlen(s) > 5, "too long", "error")));
};
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        // 6. Content condition `s[0] == 'x'`.
        r#"
struct S { template<class T> static int check(const char* s, T); };
struct X {
  friend int S::check<int>(const char* s, int)
      __attribute__((diagnose_if(s[0] == 'x', "bad", "error")));
};
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        // 7. Friend inside a class template instantiated for `int`.
        r#"
struct S { template<class T> static int check(const char* s, T); };
template<class U> struct X {
  friend int S::check<U>(const char* s, U)
      __attribute__((diagnose_if(__builtin_strlen(s) > 5, "too long", "error")));
};
X<int> xi;
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        // 8. Unconditional rule: friend naming the specialization with NO attributes.
        r"
struct S { template<class T> static int check(const char* s, T); };
struct X { friend int S::check<int>(const char* s, int); };
#define M(x) S::check(#x, 1)
void run() { M(abc); }
",
        // 9. Non-template static member befriended with `diagnose_if`.
        r#"
struct H { static int check(const char* s, int); };
struct X {
  friend int H::check(const char* s, int)
      __attribute__((diagnose_if(__builtin_strlen(s) > 5, "too long", "error")));
};
#define M(x) H::check(#x, 1)
void run() { M(abc); }
"#,
    ] {
        assert_single_macro_lit_verdict("c++20", src, "abc", StringizedKind::Unknown);
    }

    // 10. Package `EXPECT_EQ` / `Test<T>` shape: holders `[Deferred, Unknown]`.
    let pkg_src = r#"
struct R { operator bool() const; };
struct EqHelper {
  template<class A, class B>
  static R Compare(const char*, const char*, const A&, const B&);
};
struct X {
  friend R EqHelper::Compare<int, int>(const char* a, const char*, const int&, const int&)
      __attribute__((diagnose_if(__builtin_strlen(a) > 5, "too long", "error")));
};
#define EXPECT_EQ(a, b) if (const R ar = EqHelper::Compare(#a, #b, a, b)) {} else {}
template<class T> struct Test {
  void TestBody(T abc, T x) { EXPECT_EQ(abc, x); }
};
void run() { Test<int>().TestBody(1, 2); }
"#;
    for compat in [19u8, 22u8] {
        parse_std("c++17", compat, pkg_src, |fe, session| {
            let (lit, _) =
                stringized_lits(fe.ast).into_iter().find(|(_, s)| s == "abc").expect("literal abc");
            let report = stringized_literal_holders(session, lit);
            assert!(report.exact, "compat {compat}: {report:?}");
            assert_eq!(report.verdict, StringizedKind::Unknown, "compat {compat}: {report:?}");
            let inst_holders: Vec<_> =
                report.holders.iter().filter(|h| !is_pattern_fn(fe.ast, h.holder)).collect();
            assert_eq!(inst_holders.len(), 1, "compat {compat}: {report:?}");
            assert_eq!(
                inst_holders[0].kind,
                StringizedKind::Unknown,
                "compat {compat}: {report:?}"
            );
        });
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn refusal_befriended_spec_survives_pch_and_module_image() {
    use std::sync::Arc;

    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_driver::{Io, SharedWriter};
    use kiln_lex::Std;
    use kiln_parse::{ConstexprLimits, ParseOptions};
    use kiln_pp::{PpOptions, Preprocessor};
    use kiln_sema::target::Target;
    use kiln_source::SourceManager;
    use kiln_source::symbol::Interner;

    let hdr = r"
struct S { template<class T> static int check(const char* s, T) { return 0; } };
struct X { friend int S::check<int>(const char* s, int); };
";
    let pch_consumer = r"
namespace wp5543_dummy {}
#define M(x) S::check(#x, 1)
int run() { return M(abc); }
";
    let mod_src = r"
export module wp5543_friend_mod;
export struct S { template<class T> static int check(const char* s, T) { return 0; } };
export struct X { friend int S::check<int>(const char* s, int); };
";
    let mod_consumer = r"
import wp5543_friend_mod;
namespace wp5543_dummy {}
#define M(x) S::check(#x, 1)
int run() { return M(abc); }
";
    for compat in [19u8, 22u8] {
        // 1. PCH snapshot write + restore
        let scratch = Scratch::new();
        let hdr_path = scratch.write("wp5543_fr.h", hdr);
        let pch_path = scratch.0.join("wp5543_fr.pch");
        let main_path = scratch.write("use_pch.cpp", pch_consumer);
        let build_args = vec![
            "-std=c++20".to_owned(),
            TARGET.to_owned(),
            format!("-fclang-compat={compat}"),
            "-fkiln-written-refs".to_owned(),
            "-fkiln-decl-extents".to_owned(),
            "-fkiln-pp-record".to_owned(),
            "-fkiln-pch-snapshot".to_owned(),
            "-x".to_owned(),
            "c++-header".to_owned(),
            hdr_path.to_str().unwrap().to_owned(),
            "-o".to_owned(),
            pch_path.to_str().unwrap().to_owned(),
        ];
        let code = kiln_driver::run(
            &build_args,
            Io {
                stdout: Box::new(std::io::sink()),
                stderr: SharedWriter::new(std::io::sink()),
                stdin: Box::new(std::io::empty()),
            },
        );
        assert_eq!(code, 0, "compat {compat}: PCH build failed");

        let pch_bytes = std::fs::read(&pch_path).unwrap();
        let lay = kiln_driver::pch_fuzz::layout(&pch_bytes).expect("pch layout");
        let section = &pch_bytes[lay.snapshot().expect("snapshot section")];
        let roots_start =
            kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
        let mut reader = kiln_snap::Reader::new(&section[roots_start..]);
        let sm: SourceManager = reader.get().expect("SourceManager");
        let interner: Arc<Interner> = reader.get().expect("Interner");
        let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        engine.snap_restore(&mut reader).expect("DiagEngine");
        let mut pp_opts = PpOptions::new(Std::Cxx20);
        pp_opts.pp_record = true;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
        pp.snap_restore(&mut reader).expect("Preprocessor");
        let mut popts = ParseOptions {
            std: Std::Cxx20,
            written_refs: true,
            decl_extents: true,
            ..ParseOptions::default()
        };
        popts.clang_compat = u32::from(compat);
        let target = Target::from_triple("x86_64-unknown-linux-gnu").expect("x86_64 target");
        let mut sema = kiln_parse::new_sema(
            Arc::clone(&interner),
            &engine,
            target.clone(),
            &popts,
            ConstexprLimits::default(),
        );
        sema.snap_restore(&mut reader).expect("Sema");
        sema.ast.written_refs.begin_ns_layout();
        let main_id =
            sm.add_virtual(&main_path.to_string_lossy(), pch_consumer.to_owned()).expect("main");
        pp.enter_next_main_file(main_id).expect("enter main file");
        pp.record_directive_sites();
        let (tu, pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
        assert_eq!(engine.error_count(), 0, "pch compat {compat}: unexpected errors");
        let opening = ns(&tu.ast, &["wp5543_dummy"]);
        let session = RequalSession::with_retained_openings(
            &tu.ast,
            &sm,
            pp.record().expect("pp record"),
            &[opening],
            tu.ast.symbols().intern("acme"),
            &[],
        )
        .expect("pch session");
        let (lit, _) =
            stringized_lits(&tu.ast).into_iter().find(|(_, s)| s == "abc").expect("literal abc");
        let h = stringized_literal_holders(&session, lit);
        assert!(h.exact, "pch compat {compat}: {h:?}");
        assert_eq!(h.verdict, StringizedKind::Unknown, "pch compat {compat}: {h:?}");

        // 2. C++20 module image precompile + import
        let cppm = scratch.write("wp5543_friend_mod.cppm", mod_src);
        let pcm = scratch.0.join("wp5543_friend_mod.pcm");
        let use_mod = scratch.write("use_mod.cpp", mod_consumer);
        let mod_build_args = vec![
            "-std=c++20".to_owned(),
            TARGET.to_owned(),
            format!("-fclang-compat={compat}"),
            "-fkiln-bmi-image".to_owned(),
            "--precompile".to_owned(),
            "-x".to_owned(),
            "c++-module".to_owned(),
            cppm.to_str().unwrap().to_owned(),
            "-o".to_owned(),
            pcm.to_str().unwrap().to_owned(),
        ];
        let code = kiln_driver::run(
            &mod_build_args,
            Io {
                stdout: Box::new(std::io::sink()),
                stderr: SharedWriter::new(std::io::sink()),
                stdin: Box::new(std::io::empty()),
            },
        );
        assert_eq!(code, 0, "compat {compat}: PCM build failed");

        let use_mod_args = [
            "-std=c++20".to_owned(),
            TARGET.to_owned(),
            format!("-fclang-compat={compat}"),
            "-fkiln-bmi-image".to_owned(),
            format!("-fmodule-file=wp5543_friend_mod={}", pcm.display()),
            "-fkiln-pp-record".to_owned(),
            "-fsyntax-only".to_owned(),
            use_mod.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &use_mod_args, options(), |fe| {
            let opening = ns(fe.ast, &["wp5543_dummy"]);
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().expect("pp record"),
                &[opening],
                fe.ast.symbols().intern("acme"),
                &[],
            )
            .expect("session");
            let (lit, _) =
                stringized_lits(fe.ast).into_iter().find(|(_, s)| s == "abc").expect("literal abc");
            let h = stringized_literal_holders(&session, lit);
            assert!(h.exact, "bmi compat {compat}: {h:?}");
            assert_eq!(h.verdict, StringizedKind::Unknown, "bmi compat {compat}: {h:?}");
        })
        .expect("bmi front end");
        assert_eq!(
            report.errors, 0,
            "bmi compat {compat}: unexpected errors: {:?}",
            report.first_error
        );
    }
}

#[test]
fn refusal_parameter_attributes_all_routes() {
    // Parameter attributes not counted by `other_attr_serial` must still refuse
    // via `p.has(DeclFlags::HAS_ATTRS)`:
    for src in [
        // Route 1a: C++11 visibility on literal parameter.
        r#"
struct H { static int check([[gnu::visibility("default")]] const char* p, int); };
#define M(x) H::check(#x, 1)
void run() { M(abc); }
"#,
        // Route 1b: GNU visibility on the non-literal parameter.
        r#"
struct H { static int check(const char* p, __attribute__((visibility("default"))) int); };
#define M(x) H::check(#x, 1)
void run() { M(abc); }
"#,
        // Route 1c: visibility on a member template pattern parameter.
        r#"
struct H { template<class T> static int check([[gnu::visibility("default")]] const char* p, T); };
#define M(x) H::check(#x, 1)
void run() { M(abc); }
"#,
        // Route 2a: format attribute on a parameter.
        r"
struct H { static int check(const char* p __attribute__((format(printf, 1, 2))), ...); };
#define M(x) H::check(#x, 1)
void run() { M(abc); }
",
        // Route 2b: format attribute on a sibling overload's parameter.
        r"
struct H {
  static int check(const char*, int);
  static int check(const char* p __attribute__((format(printf, 1, 2))), double, ...);
};
#define M(x) H::check(#x, 1)
void run() { M(abc); }
",
        // Route 3a: `#pragma clang attribute push` (`annotate`) on non-template parameter.
        r#"
#pragma clang attribute push(__attribute__((annotate("x"))), apply_to=variable(is_parameter))
struct H { static int check(const char* s, int); };
#pragma clang attribute pop
#define M(x) H::check(#x, 1)
void run() { M(abc); }
"#,
        // Route 3b: `#pragma clang attribute push` (`annotate`) on member template parameter.
        r#"
#pragma clang attribute push(__attribute__((annotate("x"))), apply_to=variable(is_parameter))
struct H { template<class T> static int check(const char* s, T); };
#pragma clang attribute pop
#define M(x) H::check(#x, 1)
void run() { M(abc); }
"#,
        // Route 3c: `#pragma clang attribute push` (`noescape`) on parameter.
        r"
#pragma clang attribute push(__attribute__((noescape)), apply_to=variable(is_parameter))
struct H { static int check(const char* s, int); };
#pragma clang attribute pop
#define M(x) H::check(#x, 1)
void run() { M(abc); }
",
    ] {
        assert_single_macro_lit_verdict("c++20", src, "abc", StringizedKind::Unknown);
    }
}

#[test]
fn refusal_static_operator_call_cxx23() {
    assert_single_macro_lit_verdict(
        "c++23",
        r"
struct K {
  static int operator()(const char*, int);
};
#define M(x) K::operator()(#x, 1)
int run() { return M(ref_static_op_call); }
",
        "ref_static_op_call",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_dropped_written_attr() {
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct G {
  [[foo::bar]] static int check(const char*, int);
};
#define M(x) G::check(#x, 1)
int run() { return M(ref_dropped_attr); }
",
        "ref_dropped_attr",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_redecl_empty_written_attr() {
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct P {
  static int check(const char*, int);
};
[[]] int P::check(const char*, int) { return 0; }
#define M(x) P::check(#x, 1)
int run() { return M(ref_redecl_empty_attr); }
",
        "ref_redecl_empty_attr",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_param_has_attrs_non_explicit_spec() {
    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct L {
  static int check([[maybe_unused]] const char*, int);
};
#define M(x) L::check(#x, 1)
int run() { return M(ref_param_maybe_unused); }
",
        "ref_param_maybe_unused",
        StringizedKind::Unknown,
    );

    assert_single_macro_lit_verdict(
        "c++20",
        r"
struct LT {
  template<class T> static int check([[maybe_unused]] const char*, T);
};
#define M(x) LT::check(#x, 1)
int run() { return M(ref_tmpl_param_maybe_unused); }
",
        "ref_tmpl_param_maybe_unused",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_explicit_inst_visibility_chain() {
    assert_single_macro_lit_verdict(
        "c++20",
        r#"
struct ET {
  template<class T> static int check(const char*, T) { return 0; }
};
extern template int ET::check<int>(const char*, int);
template __attribute__((visibility("hidden"))) int ET::check<int>(const char*, int);
#define M(x) ET::check(#x, 1)
int run() { return M(ref_explicit_inst_vis); }
"#,
        "ref_explicit_inst_vis",
        StringizedKind::Unknown,
    );
}

#[test]
fn refusal_out_of_line_redecl_visibility_after_call() {
    assert_single_macro_lit_verdict(
        "c++20",
        r#"
struct G {
  static int check(const char*, int);
};
#define M(x) G::check(#x, 1)
int run() { return M(ref_out_of_line_redecl_vis); }
__attribute__((visibility("default"))) int G::check(const char*, int) { return 0; }
"#,
        "ref_out_of_line_redecl_vis",
        StringizedKind::Unknown,
    );
}
