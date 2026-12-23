//! WP-5580: session-wide `Friend` index for stringized-literal decay proofs.
//! Any function-targeting friend declaration naming a member of class `C`
//! refuses that whole name in `C` (and a dependent/unresolvable class qualifier
//! refuses the name in every class), across static member calls, constructors,
//! `operator()`, and `operator<<` friends not under top-level `::std` in a
//! system header for stream inserters.

use std::path::Path;
use std::sync::Arc;

use kiln_ast::expr::ExprKind;
use kiln_ast::{Ast, ExprId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::front_end::{FrontEnd, run_front_end};
use kiln_driver::{
    Io, SharedWriter, StringizedKind, stringized_literal_holders, stringized_literal_kind,
};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::target::Target;
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

use super::{RequalSession, Scratch, ns, options};

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

const DIAG_LEN: &str =
    r#"__attribute__((diagnose_if(__builtin_strlen(s) > 5, "too long", "error")))"#;
const DIAG_CH: &str = r#"__attribute__((diagnose_if(s[0] == 'a', "starts with a", "error")))"#;
const EN_LEN: &str = r#"__attribute__((enable_if(__builtin_strlen(s) > 5, "")))"#;
const EN_CH: &str = r#"__attribute__((enable_if(s[0] == 'a', "")))"#;

fn parse_with_args<T: Send>(
    compat: u8,
    pin_target: bool,
    extra_args: &[&str],
    allow_errors: bool,
    src: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>, &RequalSession<'_, '_>) -> T + Send,
) -> T {
    let full = format!("namespace wp5580_dummy {{}}\n{src}");
    let scratch = Scratch::new();
    let path = scratch.write("wp5580.cpp", &full);
    let mut args = vec![
        "-std=c++20".to_owned(),
        format!("-fclang-compat={compat}"),
        "-fsyntax-only".to_owned(),
    ];
    if pin_target {
        args.push(TARGET.to_owned());
    }
    for &a in extra_args {
        args.push(a.to_owned());
    }
    args.push(path.to_str().unwrap().to_owned());
    let report = run_front_end("kiln++", &args, options(), |fe| {
        let opening = ns(fe.ast, &["wp5580_dummy"]);
        let session = RequalSession::with_retained_openings(
            fe.ast,
            fe.sm,
            fe.pp.record().expect("pp record"),
            &[opening],
            fe.ast.symbols().intern("acme"),
            &[],
        )
        .unwrap();
        check(fe, &session)
    })
    .unwrap();
    if !allow_errors {
        assert_eq!(report.errors, 0, "compat {compat}: {:?}\n{src}", report.first_error);
    }
    report.value.expect("no translation unit")
}

fn find_literal_exact(ast: &Ast, expected: &str) -> ExprId {
    let mut found = Vec::new();
    for idx in 1..=ast.exprs.len() {
        let e = ExprId::new(u32::try_from(idx).unwrap());
        if ast.exprs.get(e).kind() == ExprKind::StringLiteral
            && ast.strings.bytes(ast.exprs.string_lit(e)) == expected.as_bytes()
        {
            found.push(e);
        }
    }
    assert_eq!(found.len(), 1, "expected 1 literal {expected:?}, found {}", found.len());
    found[0]
}

fn assert_verdict_both_compats(label: &str, src: &str, lit_text: &str, want: StringizedKind) {
    assert_verdict_with_args(label, true, &[], false, src, lit_text, want);
}

fn assert_verdict_with_args(
    label: &str,
    pin_target: bool,
    extra_args: &[&str],
    allow_errors: bool,
    src: &str,
    lit_text: &str,
    want: StringizedKind,
) {
    for compat in [19u8, 22u8] {
        parse_with_args(compat, pin_target, extra_args, allow_errors, src, |fe, session| {
            let lit = find_literal_exact(fe.ast, lit_text);
            let at = fe.ast.exprs.get(lit).loc();
            let k = stringized_literal_kind(session, at);
            let h = stringized_literal_holders(session, lit);
            assert_eq!(k, want, "{label} compat {compat} kind mismatch\n{src}");
            assert_eq!(h.verdict, want, "{label} compat {compat} holders verdict mismatch\n{src}");
            if want == StringizedKind::Decays {
                assert!(h.exact, "{label} compat {compat} expected exact=true\n{src}");
            }
        });
    }
}

fn libcxx_available() -> bool {
    Path::new("/usr/include/c++/v1/type_traits").is_file()
        || Path::new("/usr/lib/llvm-19/include/c++/v1/type_traits").is_file()
        || Path::new("/usr/lib/llvm-22/include/c++/v1/type_traits").is_file()
}

/// Template-id friends in uninstantiated templates, partial specializations,
/// nested/member/local classes, generic lambdas, qualifiers, and orderings.
#[test]
#[allow(clippy::too_many_lines)]
fn uninstantiated_and_scoped_template_id_friends_refuse() {
    let cases: Vec<(&str, String, &str)> = vec![
        (
            "uninst_class_template_strlen",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> struct X {{ friend int S::check<int>(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "uninst_class_template_s0",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> struct X {{ friend int S::check<int>(const char* s, int) {DIAG_CH}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(bbc); }}
"
            ),
            "bbc",
        ),
        (
            "uninst_empty_template_id",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> struct X {{ friend int S::check<>(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "pointer_only_to_template_spec",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> struct X {{ friend int S::check<int>(const char* s, int) {DIAG_LEN}; }};
X<char>* p = nullptr;
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "friend_after_call",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
template<class U> struct X {{ friend int S::check<int>(const char* s, int) {DIAG_LEN}; }};
"
            ),
            "abc",
        ),
        (
            "partial_specialization",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> struct X;
template<class U> struct X<U*> {{ friend int S::check<int>(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "member_class_template",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
struct Outer {{
  template<class U> struct Inner {{ friend int S::check<int>(const char* s, int) {DIAG_LEN}; }};
}};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "class_nested_in_template",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> struct X {{
  struct Nested {{ friend int S::check<int>(const char* s, int) {DIAG_LEN}; }};
}};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "local_class_in_uninst_fn_template",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> void holder_fn() {{
  struct Local {{ friend int S::check<int>(const char* s, int) {DIAG_LEN}; }};
}}
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "local_class_in_generic_lambda",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
void holder_lam() {{
  auto lam = [](auto) {{
    struct Local {{ friend int S::check<int>(const char* s, int) {DIAG_LEN}; }};
  }};
  (void)lam;
}}
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "local_class_in_plain_function",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
void holder_plain() {{
  struct Local {{ friend int S::check<int>(const char* s, int) {DIAG_LEN}; }};
}}
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "alias_qualifier",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
using SA = S;
template<class U> struct X {{ friend int SA::check<int>(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "decltype_qualifier",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
S s_val;
template<class U> struct X {{ friend int decltype(s_val)::check<int>(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "namespace_alias_qualifier",
            format!(
                r"
namespace ns {{ struct S {{ template<class T> static int check(const char* s, T); }}; }}
namespace na = ns;
template<class U> struct X {{ friend int na::S::check<int>(const char* s, int) {DIAG_LEN}; }};
#define M(x) ns::S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "by_address_template_id",
            format!(
                r"
void fn();
struct S {{ template<class T, void(*F)() = &fn> static int check(const char* s, T); }};
template<class U> struct X {{ friend int S::check<int, &fn>(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "friend_written_in_S_itself_template_id",
            format!(
                r"
struct S {{
  template<class T> static int check(const char* s, T);
  friend int S::check<int>(const char* s, int) {DIAG_LEN};
}};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "friend_written_in_S_itself_nontemplate",
            r"
struct H {
  static int check(const char*, int);
  friend int H::check(const char*, int);
};
#define M(x) H::check(#x, 1)
void run() { M(abc); }
"
            .to_owned(),
            "abc",
        ),
    ];

    for (label, src, lit) in &cases {
        assert_verdict_both_compats(label, src, lit, StringizedKind::Unknown);
    }
}

/// Deduced-spelling friend declarations in the same scopes and qualifiers.
#[test]
#[allow(clippy::too_many_lines)]
fn deduced_spelling_friends_in_all_scopes_refuse() {
    let cases: Vec<(&str, String)> = vec![
        (
            "deduced_uninst_class_template",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> struct X {{ friend int S::check(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "deduced_partial_spec",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> struct X;
template<class U> struct X<U*> {{ friend int S::check(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "deduced_member_class_template",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
struct Outer {{
  template<class U> struct Inner {{ friend int S::check(const char* s, int) {DIAG_LEN}; }};
}};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "deduced_nested_in_template",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> struct X {{
  struct Nested {{ friend int S::check(const char* s, int) {DIAG_LEN}; }};
}};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "deduced_local_fn_template",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> void holder_fn() {{
  struct Local {{ friend int S::check(const char* s, int) {DIAG_LEN}; }};
}}
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "deduced_local_generic_lambda",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
void holder_lam() {{
  auto lam = [](auto) {{
    struct Local {{ friend int S::check(const char* s, int) {DIAG_LEN}; }};
  }};
  (void)lam;
}}
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "deduced_local_plain_fn",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
void holder_plain() {{
  struct Local {{ friend int S::check(const char* s, int) {DIAG_LEN}; }};
}}
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "deduced_alias_qualifier",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
using SA = S;
template<class U> struct X {{ friend int SA::check(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "deduced_decltype_qualifier",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
S s_val;
template<class U> struct X {{ friend int decltype(s_val)::check(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "deduced_namespace_alias_qualifier",
            format!(
                r"
namespace ns {{ struct S {{ template<class T> static int check(const char* s, T); }}; }}
namespace na = ns;
template<class U> struct X {{ friend int na::S::check(const char* s, int) {DIAG_LEN}; }};
#define M(x) ns::S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "deduced_written_in_S_itself",
            format!(
                r"
struct S {{
  template<class T> static int check(const char* s, T);
  friend int S::check(const char* s, int) {DIAG_LEN};
}};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "deduced_friend_after_call",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
template<class U> struct X {{ friend int S::check(const char* s, int) {DIAG_LEN}; }};
"
            ),
        ),
    ];

    for (label, src) in &cases {
        assert_verdict_both_compats(label, src, "abc", StringizedKind::Unknown);
    }
}

/// Non-selected befriended specialization carrying `enable_if` (instantiated
/// and uninstantiated, strlen and s[0], `T*`/`T`, after call, `long long`
/// sibling, non-template befriending class).
#[test]
#[allow(clippy::too_many_lines)]
fn non_selected_befriended_sibling_with_enable_if_refuses() {
    let cases: Vec<(&str, String, &str)> = vec![
        (
            "enable_if_strlen_instantiated",
            format!(
                r"
struct S {{
  template<class T> static char check(const char*, T);
  static int check(const char*, long);
}};
template<class U> struct X {{ friend char S::check(const char* s, U) {EN_LEN}; }};
X<int> xi;
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "enable_if_strlen_uninstantiated",
            format!(
                r"
struct S {{
  template<class T> static char check(const char*, T);
  static int check(const char*, long);
}};
template<class U> struct X {{ friend char S::check(const char* s, U) {EN_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "enable_if_s0_instantiated",
            format!(
                r"
struct S {{
  template<class T> static char check(const char*, T);
  static int check(const char*, long);
}};
template<class U> struct X {{ friend char S::check(const char* s, U) {EN_CH}; }};
X<int> xi;
#define M(x) S::check(#x, 1)
void run() {{ M(bbc); }}
"
            ),
            "bbc",
        ),
        (
            "enable_if_tptr_t_templates",
            format!(
                r"
struct S {{
  template<class T> static char check(const char*, T*);
  template<class T> static int check(const char*, T);
}};
template<class U> struct X {{ friend char S::check(const char* s, U*) {EN_LEN}; }};
X<int> xi;
#define M(x) S::check(#x, (int*)0)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "enable_if_friend_after_call",
            format!(
                r"
struct S {{
  template<class T> static char check(const char*, T);
  static int check(const char*, long);
}};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
template<class U> struct X {{ friend char S::check(const char* s, U) {EN_LEN}; }};
X<int> xi;
"
            ),
            "abc",
        ),
        (
            "enable_if_long_long_sibling",
            format!(
                r"
struct S {{
  template<class T> static char check(const char*, T);
  static int check(const char*, long long);
}};
template<class U> struct X {{ friend char S::check(const char* s, U) {EN_LEN}; }};
X<int> xi;
#define M(x) S::check(#x, 1LL)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
        (
            "enable_if_nontemplate_befriending_class",
            format!(
                r"
struct S {{
  template<class T> static char check(const char*, T);
  static int check(const char*, long);
}};
struct X {{ friend char S::check(const char* s, int) {EN_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
            "abc",
        ),
    ];

    for (label, src, lit) in &cases {
        assert_verdict_both_compats(label, src, lit, StringizedKind::Unknown);
    }
}

/// Dependent class qualifier (`U::check`) makes the name open and refuses in
/// every class, whether `X<S>` is instantiated or never instantiated.
#[test]
fn dependent_class_friend_refuses_every_class() {
    let cases = [
        (
            "dep_class_instantiated",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> struct X {{ friend int U::check(const char* s, int) {DIAG_LEN}; }};
X<S> xs;
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "dep_class_uninstantiated",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T); }};
template<class U> struct X {{ friend int U::check(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "dep_class_constructor_uninstantiated",
            format!(
                r"
template<class T> struct Z {{ Z(const char* s, int); }};
struct S {{ S(const char* s, int); }};
template<class U> struct X {{ friend Z<U>::Z(const char* s, int) {DIAG_LEN}; }};
#define M(x) S(#x, 1)
void run() {{ (void)M(abc); }}
"
            ),
        ),
    ];
    for (label, src) in &cases {
        assert_verdict_both_compats(label, src, "abc", StringizedKind::Unknown);
    }
}

/// `operator()` friends (template-id, deduced, non-template, inherited base,
/// and with a non-template sibling).
#[test]
fn call_op_friend_refuses_class_and_derived() {
    let cases = [
        (
            "call_op_template_id_uninst",
            format!(
                r"
struct F {{ template<class T> int operator()(const char* s, T) const; }};
template<class U> struct X {{ friend int F::operator()<int>(const char* s, int) const {DIAG_LEN}; }};
#define M(x) F{{}}(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "call_op_deduced_uninst",
            format!(
                r"
struct F {{ template<class T> int operator()(const char* s, T) const; }};
template<class U> struct X {{ friend int F::operator()(const char* s, int) const {DIAG_LEN}; }};
#define M(x) F{{}}(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "call_op_with_nontemplate_sibling",
            format!(
                r"
struct F {{
  template<class T> char operator()(const char*, T) const;
  int operator()(const char*, long) const;
}};
template<class U> struct X {{ friend char F::operator()(const char* s, U) const {EN_LEN}; }};
X<int> xi;
#define M(x) F{{}}(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "call_op_nontemplate_sole_and_inherited",
            format!(
                r"
struct Base {{ int operator()(const char* s, int) const; }};
struct Derived : Base {{}};
template<class U> struct X {{ friend int Base::operator()(const char* s, int) const {DIAG_LEN}; }};
#define M(x) Derived{{}}(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
    ];
    for (label, src) in &cases {
        assert_verdict_both_compats(label, src, "abc", StringizedKind::Unknown);
    }
}

/// Constructor friends (non-template concrete & uninstantiated, and constructor
/// template friend).
#[test]
fn constructor_and_ctor_template_friends_refuse() {
    let cases = [
        (
            "nontemplate_ctor_friend_concrete",
            format!(
                r"
struct S {{ S(const char* s, int); }};
struct X {{ friend S::S(const char* s, int) {DIAG_LEN}; }};
#define M(x) S(#x, 1)
void run() {{ (void)M(abc); }}
"
            ),
        ),
        (
            "nontemplate_ctor_friend_uninst",
            format!(
                r"
struct S {{ S(const char* s, int); }};
template<class U> struct X {{ friend S::S(const char* s, int) {DIAG_LEN}; }};
#define M(x) S(#x, 1)
void run() {{ (void)M(abc); }}
"
            ),
        ),
        (
            "ctor_template_friend_deduced",
            format!(
                r"
struct S {{ template<class T> S(const char* s, T); }};
template<class U> struct X {{ friend S::S(const char* s, int) {DIAG_LEN}; }};
#define M(x) S(#x, 1)
void run() {{ (void)M(abc); }}
"
            ),
        ),
    ];
    for (label, src) in &cases {
        assert_verdict_both_compats(label, src, "abc", StringizedKind::Unknown);
    }
}

/// Stream inserter specialization friend refuses with libstdc++ and libc++,
/// instantiated and uninstantiated; plain `os << #x` stays `Decays`.
#[test]
fn stream_inserter_friend_refuses_libstdcxx_and_libcxx() {
    let control = r"
#include <ostream>
#define M(x) (os << #x)
void run(std::ostream& os) { M(abc); }
";
    let inst = format!(
        r"
#include <ostream>
template<class U> struct X {{
  friend std::ostream& std::operator<< <std::char_traits<char>>(std::ostream&, const char* s) {DIAG_LEN};
}};
X<int> xi;
#define M(x) (os << #x)
void run(std::ostream& os) {{ M(abc); }}
"
    );
    let uninst = format!(
        r"
#include <ostream>
template<class U> struct X {{
  friend std::ostream& std::operator<< <std::char_traits<char>>(std::ostream&, const char* s) {DIAG_LEN};
}};
#define M(x) (os << #x)
void run(std::ostream& os) {{ M(abc); }}
"
    );

    assert_verdict_with_args(
        "stream_libstdcxx_control",
        false,
        &[],
        false,
        control,
        "abc",
        StringizedKind::Decays,
    );
    assert_verdict_with_args(
        "stream_libstdcxx_inst",
        false,
        &[],
        false,
        &inst,
        "abc",
        StringizedKind::Unknown,
    );
    assert_verdict_with_args(
        "stream_libstdcxx_uninst",
        false,
        &[],
        false,
        &uninst,
        "abc",
        StringizedKind::Unknown,
    );

    if libcxx_available() {
        let flags = ["-stdlib=libc++"];
        assert_verdict_with_args(
            "stream_libcxx_control",
            false,
            &flags,
            false,
            control,
            "abc",
            StringizedKind::Decays,
        );
        assert_verdict_with_args(
            "stream_libcxx_inst",
            false,
            &flags,
            false,
            &inst,
            "abc",
            StringizedKind::Unknown,
        );
        assert_verdict_with_args(
            "stream_libcxx_uninst",
            false,
            &flags,
            false,
            &uninst,
            "abc",
            StringizedKind::Unknown,
        );
    }
}

/// Call forms that no decay consumer can answer `Decays` for, plus block-scope
/// redeclaration and namespace-scope template friend.
#[test]
fn non_decays_call_forms_and_block_scope_redecl_remain_unknown() {
    let cases = [
        (
            "non_static_member_call",
            r"
struct S { int check(const char*, int); };
#define M(x) s.check(#x, 1)
void run(S& s) { M(abc); }
"
            .to_owned(),
        ),
        (
            "operator_assign",
            r"
struct S { S& operator=(const char*); };
#define M(x) (s = #x)
void run(S& s) { M(abc); }
"
            .to_owned(),
        ),
        (
            "operator_subscript",
            r"
struct S { int operator[](const char*); };
#define M(x) s[#x]
void run(S& s) { (void)M(abc); }
"
            .to_owned(),
        ),
        (
            "conversion_function_surrogate",
            r"
using Fn = int(*)(const char*);
struct S { operator Fn() const; };
#define M(x) S{}(#x)
void run() { (void)M(abc); }
"
            .to_owned(),
        ),
        (
            "namespace_scope_fn_template_concrete_friend",
            format!(
                r"
template<class T> int check(const char* s, T);
struct X {{ friend int check<int>(const char* s, int) {DIAG_LEN}; }};
#define M(x) check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "namespace_scope_fn_template_uninst_friend",
            format!(
                r"
template<class T> int check(const char* s, T);
template<class U> struct X {{ friend int check<int>(const char* s, int) {DIAG_LEN}; }};
#define M(x) check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "block_scope_redeclaration_with_attribute",
            format!(
                r"
void g(const char* s);
#define M(x) g(#x)
void run() {{
  void g(const char* s) {DIAG_LEN};
  M(abc);
}}
"
            ),
        ),
        (
            "local_class_requalification_call",
            r"
void run() {
  struct Outer {
    static int check(const char*, int);
    struct Inner { friend int check(const char*, int); };
  };
  #define M(x) Outer::check(#x, 1)
  M(abc);
}
"
            .to_owned(),
        ),
    ];
    for (label, src) in &cases {
        assert_verdict_both_compats(label, src, "abc", StringizedKind::Unknown);
    }
}

/// Friend function template declared inside `H` itself (pattern is a namespace
/// `Function`, not `CXXMethod`): kills dropping `kind() == CXXMethod` in
/// `static_member_call`.
#[test]
fn friend_function_template_declared_in_class_refuses() {
    let src = r"
struct H {
  static int check(const char*, int);
  template<class T> friend char check(const char*, T);
};
#define M(x) H::check(#x, 1)
void run() { M(abc); }
";
    assert_verdict_both_compats("friend_fn_tmpl_in_H", src, "abc", StringizedKind::Unknown);
}

/// Controls that must remain `Decays`: no friend of `S::check`, friends of
/// other classes or other names, namespace-scope template friends, unqualified
/// dependent hidden friends in class templates, and explicit instantiations.
#[test]
fn unrelated_friends_and_explicit_instantiations_keep_decays() {
    let cases = [
        (
            "three_static_overloads_no_friend",
            r"
struct S {
  static int check(const char*, int);
  static int check(const char*, double);
  template<class T> static int check(const char*, T*);
};
#define M(x) S::check(#x, 1)
void run() { M(abc); }
",
        ),
        (
            "friend_naming_other_class_check",
            r"
struct O { static int check(const char*, int); };
struct S { static int check(const char*, int); };
struct X { friend int O::check(const char*, int); };
#define M(x) S::check(#x, 1)
void run() { M(abc); }
",
        ),
        (
            "friend_member_template_of_other_class",
            r"
struct O { template<class T> static int check(const char*, T); };
struct S { static int check(const char*, int); };
struct X { template<class T> friend int O::check(const char*, T); };
#define M(x) S::check(#x, 1)
void run() { M(abc); }
",
        ),
        (
            "friend_global_ns_template_spec",
            r"
template<class T> int check(const char*, T);
struct S { static int check(const char*, int); };
struct X { friend int ::check<int>(const char*, int); };
#define M(x) S::check(#x, 1)
void run() { M(abc); }
",
        ),
        (
            "friend_unqualified_dependent_ns_template_spec_found_resolves_ns",
            r"
template<class T> int check(const char*, T);
struct S { static int check(const char*, int); };
template<class U> struct X { friend int check<U>(const char*, U); };
#define M(x) S::check(#x, 1)
void run() { M(abc); }
",
        ),
        (
            "friend_naming_S_other_member",
            r"
struct S {
  template<class T> static int check(const char*, T);
  template<class T> static int other(const char*, T);
};
struct X { friend int S::other<int>(const char*, int); };
#define M(x) S::check(#x, 1)
void run() { M(abc); }
",
        ),
        (
            "unqualified_dependent_hidden_friend_in_class_template",
            r"
struct S { static int check(const char*, int); };
template<class T> struct Box { friend int check(Box<T>, const char*); };
#define M(x) S::check(#x, 1)
void run() { M(abc); }
",
        ),
        (
            "explicit_instantiation_of_member_template",
            r"
struct S {
  template<class T> static int check(const char*, T) { return 0; }
};
template int S::check<int>(const char*, int);
#define M(x) S::check(#x, 1)
void run() { M(abc); }
",
        ),
        (
            "extern_explicit_instantiation_of_member_template",
            r"
struct S {
  template<class T> static int check(const char*, T);
};
extern template int S::check<int>(const char*, int);
#define M(x) S::check(#x, 1)
void run() { M(abc); }
",
        ),
    ];
    for (label, src) in &cases {
        assert_verdict_both_compats(label, src, "abc", StringizedKind::Decays);
    }
}

/// PCH snapshot and C++20 module interface restore both refuse uninstantiated
/// template-id friends and non-selected `enable_if` friends, while keeping an
/// unrelated class `Decays`.
#[test]
#[allow(clippy::too_many_lines)]
fn pch_and_module_interface_friends_refuse() {
    let body = format!(
        r"
struct S1 {{ template<class T> static int check(const char* s, T); }};
template<class U> struct X1 {{ friend int S1::check<int>(const char* s, int) {DIAG_LEN}; }};

struct S2 {{
  template<class T> static char check(const char*, T);
  static int check(const char*, long);
}};
template<class U> struct X2 {{ friend char S2::check(const char* s, U) {EN_LEN}; }};
X2<int> x2i;

struct S3 {{ template<class T> static int check(const char* s, T); }};
"
    );
    let consumer = r"
namespace wp5580_dummy {}
#define M1(x) S1::check(#x, 1)
#define M2(x) S2::check(#x, 1)
#define M3(x) S3::check(#x, 1)
void run() {
  M1(lit_s1);
  M2(lit_s2);
  M3(lit_s3);
}
";
    let mod_src = format!("export module wp5580_mod;\nexport {{\n{body}\n}}\n");
    let mod_consumer = format!("import wp5580_mod;\n{consumer}");

    let check_unit = |ast: &Ast, sm: &SourceManager, pp_rec: &kiln_pp::PpRecord, tag: &str| {
        let opening = ns(ast, &["wp5580_dummy"]);
        let session = RequalSession::with_retained_openings(
            ast,
            sm,
            pp_rec,
            &[opening],
            ast.symbols().intern("acme"),
            &[],
        )
        .unwrap();
        for (lit_name, want) in [
            ("lit_s1", StringizedKind::Unknown),
            ("lit_s2", StringizedKind::Unknown),
            ("lit_s3", StringizedKind::Decays),
        ] {
            let lit = find_literal_exact(ast, lit_name);
            let at = ast.exprs.get(lit).loc();
            assert_eq!(stringized_literal_kind(&session, at), want, "{tag} {lit_name} kind");
            let h = stringized_literal_holders(&session, lit);
            assert_eq!(h.verdict, want, "{tag} {lit_name} holders");
        }
    };

    for compat in [19u8, 22u8] {
        // 1. PCH snapshot restore
        {
            let scratch = Scratch::new();
            let hdr_path = scratch.write("wp5580.h", &body);
            let pch_path = scratch.0.join("wp5580.pch");
            let main_path = scratch.write("use.cpp", consumer);
            let pch_args = vec![
                "-std=c++20".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                "-fkiln-written-refs".to_owned(),
                "-fkiln-decl-extents".to_owned(),
                "-fkiln-pch-snapshot".to_owned(),
                "-x".to_owned(),
                "c++-header".to_owned(),
                hdr_path.to_str().unwrap().to_owned(),
                "-o".to_owned(),
                pch_path.to_str().unwrap().to_owned(),
            ];
            let code = kiln_driver::run(
                &pch_args,
                Io {
                    stdout: Box::new(std::io::sink()),
                    stderr: SharedWriter::new(std::io::sink()),
                    stdin: Box::new(std::io::empty()),
                },
            );
            assert_eq!(code, 0, "compat {compat} PCH build failed");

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
            let main_id = sm
                .add_virtual(&main_path.to_string_lossy(), consumer.to_owned())
                .expect("main file");
            pp.enter_next_main_file(main_id).expect("enter main file");
            pp.record_directive_sites();
            let (tu, pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
            assert_eq!(engine.error_count(), 0, "compat {compat}: PCH consumer errors");
            check_unit(
                &tu.ast,
                &sm,
                pp.record().expect("pp record"),
                &format!("pch compat {compat}"),
            );
        }

        // 2. C++20 module interface restore
        {
            let scratch = Scratch::new();
            let cppm = scratch.write("wp5580_mod.cppm", &mod_src);
            let pcm = scratch.0.join("wp5580_mod.pcm");
            let use_cpp = scratch.write("use_mod.cpp", &mod_consumer);
            let build_args = vec![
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
                &build_args,
                Io {
                    stdout: Box::new(std::io::sink()),
                    stderr: SharedWriter::new(std::io::sink()),
                    stdin: Box::new(std::io::empty()),
                },
            );
            assert_eq!(code, 0, "compat {compat} PCM build failed");

            let mod_flag = format!("-fmodule-file=wp5580_mod={}", pcm.display());
            let use_args = [
                "-std=c++20".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                "-fkiln-bmi-image".to_owned(),
                mod_flag,
                "-fsyntax-only".to_owned(),
                use_cpp.to_str().unwrap().to_owned(),
            ];
            let report = run_front_end("kiln++", &use_args, options(), |fe| {
                check_unit(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().expect("pp record"),
                    &format!("bmi compat {compat}"),
                );
            })
            .unwrap();
            assert_eq!(report.errors, 0, "compat {compat}: {:?}", report.first_error);
        }
    }
}

/// Forward-declared and post-redeclared classes must normalize to the same
/// owner in `FriendIndex::refuses` across static-member, constructor, and
/// `operator()` gates (kills dropping `ast.first(owner)` in `refuses`).
#[test]
fn forward_and_redeclared_class_owner_normalization_refuses() {
    let cases = [
        (
            "static_fwd_decl",
            format!(
                r"
struct S;
struct S {{ template<class T> static int check(const char* s, T) {{ return 0; }} }};
template<class U> struct X {{ friend int S::check<int>(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "static_post_redecl",
            format!(
                r"
struct S {{ template<class T> static int check(const char* s, T) {{ return 0; }} }};
struct S;
template<class U> struct X {{ friend int S::check<int>(const char* s, int) {DIAG_LEN}; }};
#define M(x) S::check(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "ctor_fwd_decl",
            format!(
                r"
struct S;
struct S {{ S(const char* s, int); }};
struct X {{ friend S::S(const char* s, int) {DIAG_LEN}; }};
#define M(x) S(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "ctor_post_redecl",
            format!(
                r"
struct S {{ S(const char* s, int); }};
struct S;
struct X {{ friend S::S(const char* s, int) {DIAG_LEN}; }};
#define M(x) S(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "call_op_fwd_decl",
            format!(
                r"
struct F;
struct F {{ template<class T> int operator()(const char* s, T) const; }};
struct X {{ friend int F::operator()<int>(const char* s, int) const {DIAG_LEN}; }};
#define M(x) F{{}}(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
        (
            "call_op_post_redecl",
            format!(
                r"
struct F {{ template<class T> int operator()(const char* s, T) const; }};
struct F;
struct X {{ friend int F::operator()<int>(const char* s, int) const {DIAG_LEN}; }};
#define M(x) F{{}}(#x, 1)
void run() {{ M(abc); }}
"
            ),
        ),
    ];
    for (label, src) in cases {
        assert_verdict_both_compats(label, &src, "abc", StringizedKind::Unknown);
    }
}

/// A friend naming `operator<<` in a `-isystem` header that is not under
/// top-level `::std` refuses standard stream inserters (kills checking system-header
/// without `::std`), and a friend expanded in a `-isystem` header inside
/// `namespace std` whose text or operator name is spelled in a user macro also
/// refuses (kills dropping the spelling-location check).
#[test]
#[allow(clippy::too_many_lines)]
fn stream_friend_isystem_outside_std_and_user_macro_in_std_refuse() {
    // 1. Vendored `-isystem` header with class at global scope befriending std::operator<<.
    {
        let scratch = Scratch::new();
        let sys_dir = scratch.0.join("sys");
        std::fs::create_dir_all(&sys_dir).unwrap();
        std::fs::write(
            sys_dir.join("vend.h"),
            format!(
                "#include <ostream>\n\
                 struct VX {{ friend std::ostream& std::operator<< <std::char_traits<char>>(std::ostream&, const char* s) {DIAG_LEN}; }};\n"
            ),
        )
        .unwrap();
        let src = r"
#include <vend.h>
#define M(x) (os << #x)
void run(std::ostream& os) { M(abc); }
";
        let isys = sys_dir.to_str().unwrap();
        assert_verdict_with_args(
            "vend_isystem_global_friend",
            false,
            &["-isystem", isys],
            false,
            src,
            "abc",
            StringizedKind::Unknown,
        );
    }

    // 2. Friend inside `namespace std` in `-isystem` header whose whole text comes from user macro.
    {
        let scratch = Scratch::new();
        let sys_dir = scratch.0.join("sys");
        std::fs::create_dir_all(&sys_dir).unwrap();
        std::fs::write(sys_dir.join("v_whole.h"), "namespace std {\nVXDEF\n}\n").unwrap();
        let src = format!(
            r"
#include <ostream>
#define VXDEF struct VX {{ friend std::ostream& std::operator<< <std::char_traits<char>>(std::ostream&, const char* s) {DIAG_LEN}; }};
#include <v_whole.h>
#define M(x) (os << #x)
void run(std::ostream& os) {{ M(abc); }}
"
        );
        let isys = sys_dir.to_str().unwrap();
        assert_verdict_with_args(
            "isystem_std_whole_macro_friend",
            false,
            &["-isystem", isys],
            false,
            &src,
            "abc",
            StringizedKind::Unknown,
        );
    }

    // 3. Friend inside `namespace std` in `-isystem` header where ONLY the operator name is a user macro.
    {
        let scratch = Scratch::new();
        let sys_dir = scratch.0.join("sys");
        std::fs::create_dir_all(&sys_dir).unwrap();
        std::fs::write(
            sys_dir.join("v_name.h"),
            format!(
                "namespace std {{\n\
                 struct VX {{ friend std::ostream& std::OPS <std::char_traits<char>>(std::ostream&, const char* s) {DIAG_LEN}; }};\n\
                 }}\n"
            ),
        )
        .unwrap();
        let src = r"
#include <ostream>
#define OPS operator<<
#include <v_name.h>
#define M(x) (os << #x)
void run(std::ostream& os) { M(abc); }
";
        let isys = sys_dir.to_str().unwrap();
        assert_verdict_with_args(
            "isystem_std_name_macro_friend",
            false,
            &["-isystem", isys],
            false,
            src,
            "abc",
            StringizedKind::Unknown,
        );
    }

    // 4. Nested `foo::std` in `-isystem` header (not top-level `::std`) refuses.
    {
        let scratch = Scratch::new();
        let sys_dir = scratch.0.join("sys");
        std::fs::create_dir_all(&sys_dir).unwrap();
        std::fs::write(
            sys_dir.join("v_nested_std.h"),
            format!(
                "#include <ostream>\n\
                 namespace foo {{ namespace std {{\n\
                 struct VX {{ friend ::std::ostream& ::std::operator<< <::std::char_traits<char>>(::std::ostream&, const char* s) {DIAG_LEN}; }};\n\
                 }} }}\n"
            ),
        )
        .unwrap();
        let src = r"
#include <v_nested_std.h>
#define M(x) (os << #x)
void run(std::ostream& os) { M(abc); }
";
        let isys = sys_dir.to_str().unwrap();
        assert_verdict_with_args(
            "isystem_nested_foo_std_friend",
            false,
            &["-isystem", isys],
            false,
            src,
            "abc",
            StringizedKind::Unknown,
        );
    }

    // 5. Ordinary `namespace vendor` class in `-isystem` header refuses.
    {
        let scratch = Scratch::new();
        let sys_dir = scratch.0.join("sys");
        std::fs::create_dir_all(&sys_dir).unwrap();
        std::fs::write(
            sys_dir.join("v_vendor.h"),
            format!(
                "#include <ostream>\n\
                 namespace vendor {{\n\
                 struct VX {{ friend std::ostream& std::operator<< <std::char_traits<char>>(std::ostream&, const char* s) {DIAG_LEN}; }};\n\
                 }}\n"
            ),
        )
        .unwrap();
        let src = r"
#include <v_vendor.h>
#define M(x) (os << #x)
void run(std::ostream& os) { M(abc); }
";
        let isys = sys_dir.to_str().unwrap();
        assert_verdict_with_args(
            "isystem_vendor_ns_friend",
            false,
            &["-isystem", isys],
            false,
            src,
            "abc",
            StringizedKind::Unknown,
        );
    }

    // 6. System-header macro expanded by the user inside `namespace std` refuses
    //    (expansion location is in user code, not a system header).
    {
        let scratch = Scratch::new();
        let sys_dir = scratch.0.join("sys");
        std::fs::create_dir_all(&sys_dir).unwrap();
        std::fs::write(
            sys_dir.join("v_sysmacro.h"),
            format!(
                "#include <ostream>\n\
                 #define SYSFR struct VX {{ friend std::ostream& std::operator<< <std::char_traits<char>>(std::ostream&, const char* s) {DIAG_LEN}; }};\n"
            ),
        )
        .unwrap();
        let src = r"
#include <v_sysmacro.h>
namespace std { SYSFR }
#define M(x) (os << #x)
void run(std::ostream& os) { M(abc); }
";
        let isys = sys_dir.to_str().unwrap();
        assert_verdict_with_args(
            "isystem_macro_expanded_in_user_std",
            false,
            &["-isystem", isys],
            false,
            src,
            "abc",
            StringizedKind::Unknown,
        );
    }
}

/// Stated limit (follow-up WP-5608): a friend whose class is a member of
/// namespace `std` (including a specialization defined from outside
/// `namespace std { }`) and whose befriended name is spelled in a system
/// header is trusted like the standard library, whatever attributes it carries.
#[test]
fn stream_friend_stated_limit_std_member_in_system_header() {
    // 1. Out-of-namespace specialization `template<> struct std::hash<Foo>` in `-isystem`.
    {
        let scratch = Scratch::new();
        let sys_dir = scratch.0.join("sys");
        std::fs::create_dir_all(&sys_dir).unwrap();
        std::fs::write(
            sys_dir.join("v_hash.h"),
            format!(
                "#include <ostream>\n\
                 #include <functional>\n\
                 struct Foo {{}};\n\
                 template<> struct std::hash<Foo> {{\n\
                   friend std::ostream& std::operator<< <std::char_traits<char>>(std::ostream&, const char* s) {DIAG_LEN};\n\
                 }};\n"
            ),
        )
        .unwrap();
        let src = r"
#include <v_hash.h>
#define M(x) (os << #x)
void run(std::ostream& os) { M(abc); }
";
        let isys = sys_dir.to_str().unwrap();
        assert_verdict_with_args(
            "stated_limit_std_hash_spec_isystem",
            false,
            &["-isystem", isys],
            false,
            src,
            "abc",
            StringizedKind::Decays,
        );
    }

    // 2. Friend inside `namespace std` in `-isystem` whose attribute comes from a user macro.
    {
        let scratch = Scratch::new();
        let sys_dir = scratch.0.join("sys");
        std::fs::create_dir_all(&sys_dir).unwrap();
        std::fs::write(
            sys_dir.join("v_uattr.h"),
            "#include <ostream>\n\
             namespace std {\n\
               struct VX { friend std::ostream& std::operator<< <std::char_traits<char>>(std::ostream&, const char* s) UATTR; };\n\
             }\n",
        )
        .unwrap();
        let src = format!(
            r"
#define UATTR {DIAG_LEN}
#include <v_uattr.h>
#define M(x) (os << #x)
void run(std::ostream& os) {{ M(abc); }}
"
        );
        let isys = sys_dir.to_str().unwrap();
        assert_verdict_with_args(
            "stated_limit_std_isystem_user_attr_macro",
            false,
            &["-isystem", isys],
            false,
            &src,
            "abc",
            StringizedKind::Decays,
        );
    }
}

/// Explicit instantiations carrying a prefix attribute that attaches
/// (`diagnose_if`, `enable_if`, `noinline` — both definition and `extern template`)
/// refuse as `Unknown`; `visibility` on an explicit instantiation definition
/// that is the only explicit instantiation of the specialization and an
/// attribute after the declarator (which clang ignores) stay `Decays`;
/// `visibility` on an `extern template` declaration, or together with a second
/// explicit instantiation, refuses.
#[test]
#[allow(clippy::too_many_lines)]
fn attributed_explicit_instantiations_refuse() {
    let cases = [
        (
            "expl_def_diagnose_if_false",
            false,
            r#"
struct S { template<class T> static int check(const char* s, T) { return 0; } };
template __attribute__((diagnose_if(false, "never", "error"))) int S::check<int>(const char* s, int);
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        ),
        (
            "expl_def_diagnose_if_true",
            true,
            r#"
struct S { template<class T> static int check(const char* s, T) { return 0; } };
template __attribute__((diagnose_if(true, "always", "error"))) int S::check<int>(const char* s, int);
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        ),
        (
            "expl_def_enable_if",
            false,
            r#"
struct S { template<class T> static int check(const char* s, T) { return 0; } };
template __attribute__((enable_if(true, ""))) int S::check<int>(const char* s, int);
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        ),
        (
            "expl_def_noinline",
            false,
            r"
struct S { template<class T> static int check(const char* s, T) { return 0; } };
template __attribute__((noinline)) int S::check<int>(const char* s, int);
#define M(x) S::check(#x, 1)
void run() { M(abc); }
",
        ),
        (
            "extern_expl_diagnose_if_false",
            false,
            r#"
struct S { template<class T> static int check(const char* s, T) { return 0; } };
extern template __attribute__((diagnose_if(false, "never", "error"))) int S::check<int>(const char* s, int);
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        ),
        (
            "extern_expl_enable_if",
            false,
            r#"
struct S { template<class T> static int check(const char* s, T) { return 0; } };
extern template __attribute__((enable_if(true, ""))) int S::check<int>(const char* s, int);
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        ),
        (
            "extern_expl_noinline",
            false,
            r"
struct S { template<class T> static int check(const char* s, T) { return 0; } };
extern template __attribute__((noinline)) int S::check<int>(const char* s, int);
#define M(x) S::check(#x, 1)
void run() { M(abc); }
",
        ),
    ];
    for (label, allow_errors, src) in cases {
        assert_verdict_with_args(
            label,
            true,
            &[],
            allow_errors,
            src,
            "abc",
            StringizedKind::Unknown,
        );
    }

    let decays_cases = [
        (
            "expl_def_visibility_hidden",
            r#"
struct S { template<class T> static int check(const char* s, T) { return 0; } };
template __attribute__((visibility("hidden"))) int S::check<int>(const char* s, int);
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        ),
        (
            "expl_def_trailing_diagnose_if_ignored",
            r#"
struct S { template<class T> static int check(const char* s, T) { return 0; } };
template int S::check<int>(const char* s, int) __attribute__((diagnose_if(true, "always", "error")));
#define M(x) S::check(#x, 1)
void run() { M(abc); }
"#,
        ),
    ];
    for (label, src) in decays_cases {
        assert_verdict_with_args(label, true, &[], false, src, "abc", StringizedKind::Decays);
    }
}
