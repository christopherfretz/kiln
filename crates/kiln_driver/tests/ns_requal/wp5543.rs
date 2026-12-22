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

const REAL_OVERLOAD_SET: &str = r#"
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
"#;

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

fn parse_cpp17<T: Send>(
    src: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>, &RequalSession<'_, '_>) -> T + Send,
) -> T {
    let full = format!("namespace wp5543_dummy {{}}\n{src}");
    let scratch = Scratch::new();
    let path = scratch.write("probe.cpp", &full);
    let args = [
        "-std=c++17".to_owned(),
        "-fsyntax-only".to_owned(),
        TARGET.to_owned(),
        "-fclang-compat=19".to_owned(),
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
    assert_eq!(report.errors, 0, "{:?}\n{full}", report.first_error);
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

#[test]
fn typed_test_expect_eq_reduction_decays_all_instantiations() {
    parse_cpp17(CLIENT_REDUCTION, |fe, session| {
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
                "literal {text:?}"
            );
        }
    });
}

#[test]
fn real_three_overload_set_plain_fn_template_and_typed_test() {
    parse_cpp17(REAL_OVERLOAD_SET, |fe, session| {
        let lits = stringized_lits(fe.ast);
        assert_eq!(lits.len(), 12, "6 EXPECT_EQ sites * 2 stringized args");
        for (lit, text) in lits {
            let h = stringized_literal_holders(session, lit);
            assert!(h.exact, "literal {text:?} should be exact");
            assert!(!h.holders.is_empty(), "literal {text:?} should have holders");
            let mut saw_concrete_decays = false;
            for hh in &h.holders {
                if is_pattern_fn(fe.ast, hh.holder) {
                    assert!(
                        matches!(hh.kind, StringizedKind::Deferred | StringizedKind::Decays),
                        "pattern holder for {text:?}: {:?}",
                        hh.kind
                    );
                } else {
                    assert_eq!(
                        hh.kind,
                        StringizedKind::Decays,
                        "concrete holder for {text:?} should decay"
                    );
                    saw_concrete_decays = true;
                }
            }
            assert!(saw_concrete_decays, "expected at least one concrete Decays holder for {text:?}");
            // Non-template plain function calls also decay through `stringized_literal_kind`.
            if h.holders.len() == 1 {
                let loc = fe.ast.string_token_locs(lit).next().unwrap();
                assert_eq!(stringized_literal_kind(session, loc), StringizedKind::Decays);
            }
        }
    });
}
