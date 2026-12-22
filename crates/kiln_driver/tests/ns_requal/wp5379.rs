//! WP-5379, [cpp.stringize], [conv.array], [over.match], [expr.const].
//! The edit changes the literal's bound from 15 to 21. Each delivered
//! literal needs its own proof, even if the expression is delivered once.

use super::{RefRole, RequalReason, RequalSession, Scratch, ns, parse_at_compat, spell};
use kiln_driver::{
    LandingReason, StringizedKind, respell_stringized_argument_admissible,
    stringized_argument_certificate,
};
use std::process::Command;

const CALL: &str = "EXPECT(detail::f(S{}))";
const RUN: &str = "int run() { return EXPECT(detail::f(S{})); }";
const STR: &str = "#define STR(x) #x\n#define XSTR(x) STR(x)\n";
const CHECK: &str = "int check(int v, const char*) { return v; }";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Decays(usize),
    Refuse,
    Unknown,
    LengthObserved,
}

fn program(decls: &str, body: &str, use_site: &str) -> String {
    format!(
        "namespace legacy {{ namespace detail {{ struct S {{}}; constexpr int f(S) {{ return 1; }} }} }}
using namespace legacy;
using namespace legacy::detail;
{decls}
#define EXPECT(expr) {body}
{use_site}\n"
    )
}

// Diagnostics may echo the changed text. The program still executes the
// sink, with stdout redirected, and reports its semantic result on stderr.
fn native(dir: &Scratch, src: &str, compat: u8) -> Option<Vec<u8>> {
    let main = r#"
#include <cstdio>
int main() {
    if (!std::freopen("/dev/null", "w", stdout)) return 2;
    int result = run();
    std::fprintf(stderr, "%d\n", result);
    return result != 1;
}
"#;
    let path = dir.write("native.cpp", &format!("{src}{main}"));
    let exe = path.with_extension("exe");
    let compiler = format!("clang++-{compat}");
    let output =
        match Command::new(&compiler).arg("-std=c++20").arg(&path).arg("-o").arg(&exe).output() {
            Ok(output) => output,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => panic!("{compiler}: {e}"),
        };
    assert!(output.status.success(), "{src}\n{}", String::from_utf8_lossy(&output.stderr));
    let run = Command::new(&exe).output().unwrap();
    assert!(run.status.success() && run.stdout.is_empty(), "{src}\n{run:?}");
    assert_eq!(run.stderr, b"1\n");
    Some(run.stderr)
}

fn check(src: &str, want: Want) {
    let dir = Scratch::new();
    let path = dir.write("probe.cpp", src);
    for compat in [19, 22] {
        let edited = parse_at_compat(&path, src, compat, |fe, _, _| {
            let opening = ns(fe.ast, &["legacy"]);
            let acme = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[opening],
                acme,
                &[],
            )
            .unwrap();
            // As in wp5025, select the expression by its *spelling* in the
            // argument, rather than the expansion site of the outer macro.
            let offset = src.find(CALL).unwrap() + "EXPECT(detail::".len();
            let at = Some((fe.main_file.unwrap(), u32::try_from(offset).unwrap()));
            let row = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    (r.role == RefRole::Expr
                        && !r.range.lo.is_file()
                        && fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo)) == at)
                        .then_some(id)
                })
                .unwrap_or_else(|| panic!("missing expression, compat {compat}:\n{src}"));
            let target = session.projected_ref_owner(row).unwrap();
            let detail = stringized_argument_certificate(&session, row, 1, target, false).unwrap();
            let kinds: Vec<_> = detail
                .landings
                .iter()
                .filter_map(|l| {
                    assert_eq!(
                        l.stringized_kind.is_some(),
                        l.stringized_at.is_some(),
                        "{src}\n{l:?}"
                    );
                    l.stringized_kind
                })
                .collect();
            assert!(!kinds.is_empty(), "no literal in {detail:?}\n{src}");
            let answer = respell_stringized_argument_admissible(&session, row, 1, target, false);
            if let Want::Decays(count) = want {
                let (parts, cert) = answer.unwrap_or_else(|e| panic!("{compat} {e:?}\n{src}"));
                assert_eq!(cert, detail);
                assert_eq!(cert.admissible(), Ok(()));
                assert_eq!(kinds, vec![StringizedKind::Decays; count], "{src}");
                let qualifier = spell(fe.ast, &parts, false);
                assert_eq!(qualifier, "acme::detail::");
                let range = cert.site.lo as usize..cert.site.hi as usize;
                assert_eq!(&src[range.clone()], "detail::f");
                let mut moved = src.to_owned();
                moved.replace_range(range, &format!("{qualifier}f"));
                Some(moved.replace("namespace legacy", "namespace acme"))
            } else {
                assert!(
                    matches!(
                        answer,
                        Err(RequalReason::Landing(
                            LandingReason::StringizedUnknown | LandingReason::LengthObserved
                        ))
                    ),
                    "{compat} {answer:?}\n{src}"
                );
                assert_eq!(answer.unwrap_err(), detail.admissible().unwrap_err());
                assert!(kinds.iter().any(|k| *k != StringizedKind::Decays), "{src}");
                if want == Want::LengthObserved {
                    assert_eq!(kinds, [StringizedKind::LengthObserved], "{src}");
                    assert_eq!(
                        detail.admissible(),
                        Err(RequalReason::Landing(LandingReason::LengthObserved))
                    );
                }
                if want == Want::Unknown {
                    assert_eq!(kinds, [StringizedKind::Unknown], "{src}");
                }
                None
            }
        });
        if let Some(edited) = edited {
            assert_eq!(native(&dir, src, compat), native(&dir, &edited, compat));
        }
    }
}

fn accepts(decls: &str, body: &str, count: usize) {
    check(&program(decls, body, RUN), Want::Decays(count));
}

fn refuses(decls: &str, body: &str) {
    check(&program(decls, body, RUN), Want::Refuse);
}

#[test]
fn d1_direct_pointer_and_ellipsis_calls_decay() {
    accepts(CHECK, "check((expr), #expr)", 1);
    accepts("int check(int v, const char* const) { return v; }", "check((expr), #expr)", 1);
    accepts("int check(int v, const void*) { return v; }", "check((expr), #expr)", 1);
    accepts("extern \"C\" int printf(const char*, ...);", "(printf(\"%s\", #expr), (expr))", 1);
}

// Default symbol visibility does not change argument passing or overload resolution.
#[test]
fn d1_default_visibility_preserves_pointer_decay() {
    accepts(
        "__attribute__((visibility(\"default\"))) int check(int v, const char*) { return v; }",
        "check((expr), #expr)",
        1,
    );
}

// The annotated format is fixed. The literal is a variadic argument
// passed to %s, where [expr.call] performs array-to-pointer conversion.
#[test]
fn d1_printf_format_preserves_variadic_decay() {
    accepts(
        "__attribute__((format(printf, 1, 2))) int report(const char*, ...) { return 1; }",
        "(report(\"%s\", #expr), (expr))",
        1,
    );
}

#[test]
fn d1_nested_stringize_and_each_concatenated_copy_decay() {
    accepts(&format!("{CHECK}\n{STR}"), "check((expr), XSTR(expr))", 1);
    accepts(
        "void log(const char*) {}",
        "(log(#expr \" suffix\"), log(\"prefix \" #expr), (expr))",
        2,
    );
}

#[test]
fn d2_system_ostream_and_chained_insertion_decay() {
    accepts("#include <iostream>", "(std::cout << #expr, (expr))", 1);
    accepts("#include <iostream>", "(std::cout << 1 << #expr << 2, (expr))", 1);
    accepts("#include <sstream>\nstd::ostringstream out;", "(out << #expr, (expr))", 1);
}

#[test]
fn d3_direct_test_helper_and_single_constructor_decay() {
    accepts(
        "namespace testing::internal { int report(const char*, int value) { return value; } }",
        "::testing::internal::report(#expr, (expr))",
        1,
    );
    accepts(
        "namespace testing::internal { struct Message { explicit Message(const char*) {} }; }",
        "(::testing::internal::Message(#expr), (expr))",
        1,
    );
}

// [temp.deduct.call], [expr.sizeof]. These are the length-sensitive
// cases from the split-lookup probes. The nested diagnostic twin above
// uses the same STR/XSTR chain without a length observer.
#[test]
fn array_bound_deduction_overload_sizeof_and_nested_sizeof_refuse() {
    refuses(
        "template<unsigned long N> int size_of(const char (&)[N]) { return int(N); }",
        "((expr) + size_of(#expr))",
    );
    refuses("", "((expr) + int(sizeof(#expr)))");
    refuses(
        "int sel(const char (&)[15]) { return 15; }
        template<unsigned long N> int sel(const char (&)[N]) { return 99; }",
        "((expr) + sel(#expr))",
    );
    refuses(STR, "((expr) + int(sizeof(XSTR(expr))))");
}

#[test]
fn a_single_unsafe_copy_refuses_the_whole_edit() {
    for body in ["(log(#expr), (expr) + sizeof(#expr))", "((expr) + sizeof(#expr) + log(#expr))"] {
        refuses("int log(const char*) { return 0; }", body);
    }
}

// [basic.lookup.unqual], [namespace.udecl], [basic.lookup.argdep]. An
// unselected candidate can become viable at the edited bound.
#[test]
fn d1_rejects_overloaded_using_and_adl_sets() {
    for decls in [
        "int sel(const char*); int sel(int);",
        "namespace A { int sel(const char*); } namespace B { int sel(int); }
         using A::sel; using B::sel;",
        "int sel(const char*, long = 0);
         template<unsigned long N> requires (N == 21) int sel(const char(&)[N]);",
    ] {
        refuses(decls, "((expr) + sel(#expr))");
    }
    refuses(
        "namespace A { struct Tag {}; template<unsigned long N> requires (N == 21)
             int sel(Tag, const char(&)[N], int); } int sel(A::Tag, const char*, long);",
        "((expr) + sel(A::Tag{}, #expr, 0))",
    );
    refuses(
        "namespace A { enum Kind { k }; int sel(Kind, int); }
             int sel(A::Kind, const char*);",
        "((expr) + sel(A::k, #expr))",
    );
}

#[test]
fn d1_rejects_indirect_calls_and_nonpointer_parameters() {
    for decls in [
        "int invoke(const char*); auto sel = &invoke;",
        "int sel(const char (&)[15]);",
        "int sel(bool);",
        "int sel(const volatile char*);",
        "int sel(const char* const&);",
        "struct Text { Text(const char*); }; int sel(Text);",
        "struct F { int operator()(const char*) const; int operator()(int) const; }; F sel;",
    ] {
        refuses(decls, "((expr) + sel(#expr))");
    }
    // WP-5520 R2 certifies a sole non-template `operator()(const char*) const`.
    check(
        &program(
            "struct F { int operator()(const char*) const { return 0; } }; F sel;",
            "((expr) + sel(#expr))",
            RUN,
        ),
        Want::Decays(1),
    );
}

#[test]
fn d1_rejects_constexpr_consteval_and_builtin_calls() {
    for kind in ["constexpr", "consteval"] {
        refuses(&format!("{kind} int sel(const char*) {{ return 1; }}"), "((expr) + sel(#expr))");
    }
    refuses("", "((expr) + __builtin_strlen(#expr))");
}

#[test]
fn d1_rejects_attributed_parameters_and_functions() {
    for decls in [
        "int sel(const char* const p __attribute__((pass_object_size(0))));",
        "int sel(const char*) __attribute__((nonnull(1)));",
        "[[gnu::nonnull(1)]] int sel(const char*);",
        "int sel(const char*) __attribute__((diagnose_if(false, \"test\", \"warning\")));",
        "int sel(const char*) __attribute__((enable_if(true, \"test\")));",
    ] {
        refuses(decls, "((expr) + sel(#expr))");
    }
    refuses(
        "void* alloc(const char*, unsigned long) __attribute__((alloc_size(2)));",
        "(alloc(#expr, 4), (expr))",
    );
}

// [expr.call]. No special credit for builtins that receive a decayed
// pointer but can still see the size of its underlying object.
#[test]
fn object_size_modes_refuse_even_after_decay() {
    for builtin in ["__builtin_object_size", "__builtin_dynamic_object_size"] {
        for mode in [0, 1] {
            refuses("", &format!("((expr) + int({builtin}(#expr, {mode})))"));
        }
    }
}

// [temp.deduct.call], [temp.arg.explicit]. Even the *selected* overload
// can have a plain pointer parameter before a different candidate wins.
#[test]
fn d1_rejects_templates_abbreviations_packs_and_explicit_arguments() {
    for decls in [
        "template<class T = int> int sel(const char*, T = 0);",
        "int sel(auto);",
        "template<class... T> int sel(T...);",
    ] {
        refuses(decls, "((expr) + sel(#expr))");
    }
    let overloads = "template<class T> int sel(T, int) { return 21; }
        template<class T> int sel(const char*, long) { return 1; }";
    refuses(overloads, "((expr) + sel<const char (&)[21]>(#expr, 0))");
    refuses(
        &format!("struct H {{ {overloads} }};"),
        "((expr) + H{}.template sel<const char (&)[21]>(#expr, 0))",
    );
    refuses(
        "template<class... T> int sel(T..., int);
             template<class T> int sel(const char*, long);",
        "((expr) + sel<const char (&)[21]>(#expr, 0))",
    );
}

// [temp.constr], [temp.deduct]. Check the same latent overload under
// constraints, substitution failure, template owners and call operators.
#[test]
fn constrained_and_substitution_candidates_refuse() {
    let overloads = "int sel(const char*, long) { return 1; }
        template<unsigned long N> requires (N == 21) int sel(const char(&)[N], int) { return 21; }";
    refuses(overloads, "((expr) + sel(#expr, 0))");
    refuses(
        "int sel(const char*, long);
        template<unsigned long N, class = int[(N == 21) ? 1 : -1]> int sel(const char(&)[N], int);",
        "((expr) + sel(#expr, 0))",
    );
    refuses(&format!("struct H {{ {overloads} }};"), "((expr) + H{}.sel(#expr, 0))");
    refuses(
        &format!("template<class> struct H {{ {overloads} }};"),
        "((expr) + H<int>{}.sel(#expr, 0))",
    );
    refuses(
        &format!("struct H {{ {} }};", overloads.replace("sel(", "operator()(")),
        "((expr) + H{}(#expr, 0))",
    );
    refuses(
        "struct P { P(const char*); template<unsigned long N> requires (N == 21)
        P(const char(&)[N]); }; int take(P);",
        "((expr) + take(#expr))",
    );
}

#[test]
fn d2_rejects_user_candidates_even_if_the_system_overload_wins() {
    let custom = "template<unsigned long N> requires (N == 21)
        std::ostream& operator<<(std::ostream&, const char(&)[N]);";
    for user in [custom.to_owned(), format!("namespace std {{ {custom} }}")] {
        refuses(&format!("#include <iostream>\n{user}"), "(std::cout << #expr, (expr))");
    }
    refuses(
        "#include <iostream>\nstruct Sink : std::ostream {
        void operator<<(const char*); }; extern Sink sink;",
        "(sink << #expr, (expr))",
    );
}

#[test]
fn d2_rejects_nonstandard_receivers_and_nonchar_streams() {
    refuses(
        "struct Log {}; int operator<<(Log&, const char*); Log os;",
        "((os << #expr) + (expr))",
    );
    refuses("#include <iostream>", "(std::wcout << #expr, (expr))");
}

#[test]
fn d3_requires_a_single_plain_constructor_of_a_nontemplate_class() {
    for decl in [
        "Message(const char*); Message(int);",
        "template<class T = int> Message(const char*);",
        "constexpr Message(const char*) {}",
        "consteval Message(const char*) {}",
        "Message(const char*) __attribute__((nonnull));",
        "Message(const char* const __attribute__((pass_object_size(0))));",
        "Message(bool);",
        "Message(const void*);",
        "Message(const char*, long = 0); template<unsigned long N> requires (N == 21)
          Message(const char(&)[N]);",
    ] {
        refuses(&format!("struct Message {{ {decl} }};"), "(Message(#expr), (expr))");
    }
    refuses(
        "template<class> struct Message { Message(const char*); };",
        "(Message<int>(#expr), (expr))",
    );
    refuses("struct Message { Message(const char*); };", "(Message{#expr}, (expr))");
}

// [over.match.class.deduct], [dcl.init.list]. A guide may observe the
// bound even though the constructed object's constructor takes a pointer.
#[test]
fn deduction_guides_aggregates_and_braced_calls_refuse() {
    let guide = "template<unsigned long N> struct Size { static constexpr int value = int(N); };
        template<class T> struct W { W(const char*) {} int v() const { return T::value; } };
        template<unsigned long N> W(const char(&)[N]) -> W<Size<N>>;";
    refuses(guide, "((expr) + W(#expr).v())");
    refuses(guide, "((expr) + []{ W w = #expr; return w.v(); }())");
    refuses("struct A { const char* p; };", "(A{#expr}, (expr))");
    refuses("#include <span>", "(std::span(#expr), (expr))");
    let overloaded = "struct P { const char* p; }; int sel(P, long) { return 1; }
        int sel(const char*, int) { return 2; }";
    check(&program(overloaded, "((expr) + sel({#expr}, 0))", RUN), Want::Unknown);
}

const LENGTH: &str = "constexpr int clen(const char* s) {
    int n = 0; while (s[n]) ++n; return n;
}
template<int N> struct Pick { static constexpr int v = N; };";

// [expr.prim.lambda.closure], [expr.const]. A call operator can be
// constexpr even when that specifier was omitted at its definition.
#[test]
fn constant_lambda_and_nested_length_computations_refuse() {
    for specifier in ["constexpr", ""] {
        let use_site = format!(
            "auto L = []() {specifier} {{ return {CALL}; }};
             int run() {{ return Pick<decltype(L){{}}()>::v; }}"
        );
        check(&program(LENGTH, "((expr) + clen(#expr))", &use_site), Want::Refuse);
    }
    refuses(
        LENGTH,
        "([&](){ auto L = [](){ return clen(#expr); }; return (expr) + Pick<decltype(L){}()>::v; }())",
    );
}

#[test]
fn constant_default_arguments_and_default_member_initializers_refuse() {
    refuses(
        LENGTH,
        "([&](){ struct L { static constexpr int g(int k = clen(#expr)) { return k; } }; return (expr) + Pick<L::g()>::v; }())",
    );
    refuses(
        LENGTH,
        "([&](){ struct T { int k = clen(#expr); }; constexpr T t{}; return (expr) + Pick<t.k>::v; }())",
    );
}

#[test]
fn nested_requirement_and_trailing_requires_clause_refuse() {
    refuses(
        LENGTH,
        "((expr) + []<class T = int>() { return requires { requires clen(#expr) < 16; } ? 1 : 21; }())",
    );
    refuses(LENGTH, "((expr) + []<class T = int>() requires (clen(#expr) < 16) { return 1; }())");
}

// Keep the immediate callee identical to the direct positive. Every
// refusal here must come from the literal's enclosing context.
const ORDINARY: &str = "check((expr), #expr)";

#[test]
fn direct_decay_in_default_arguments_and_member_initializers_refuses() {
    for context in [
        "int run(int k = EXPECT(detail::f(S{}))) { return k; }",
        "struct A { int field = EXPECT(detail::f(S{})); };",
    ] {
        check(&program(CHECK, ORDINARY, context), Want::Refuse);
    }
}

#[test]
fn direct_decay_in_constant_function_and_lambda_bodies_refuses() {
    for context in [
        "constexpr int run(bool b) { return b ? EXPECT(detail::f(S{})) : 0; }",
        "consteval int run(bool b) { return b ? EXPECT(detail::f(S{})) : 0; }",
        "auto L = [](bool b) constexpr { return b ? EXPECT(detail::f(S{})) : 0; };",
        "auto L = [](bool b) consteval { return b ? EXPECT(detail::f(S{})) : 0; };",
    ] {
        check(&program(CHECK, ORDINARY, context), Want::Refuse);
    }
}

// [expr.const]. The short circuit keeps the fixture well-formed while
// the call occupies a potentially constant-evaluated expression.
#[test]
fn direct_decay_in_constant_expression_contexts_refuses() {
    for context in [
        "constexpr int v = true ? 1 : EXPECT(detail::f(S{}));",
        "static_assert(true || EXPECT(detail::f(S{})));",
        "template<int> struct Pick {}; Pick<true ? 1 : EXPECT(detail::f(S{}))> p;",
        "int a[true ? 1 : EXPECT(detail::f(S{}))];",
        "int run(){ if constexpr (true || EXPECT(detail::f(S{}))) return 1; return 0; }",
    ] {
        check(&program(CHECK, ORDINARY, context), Want::Refuse);
    }
}

#[test]
fn direct_decay_in_unevaluated_contexts_refuses() {
    refuses(CHECK, "__builtin_constant_p(check((expr), #expr))");
    refuses(CHECK, "int(__builtin_object_size((check((expr), #expr), (char*)0), 0))");
    for context in [
        "using Result = decltype(EXPECT(detail::f(S{})));",
        "int run() { return sizeof(EXPECT(detail::f(S{}))); }",
        "int run() { return noexcept(EXPECT(detail::f(S{}))); }",
        "bool ok = requires { EXPECT(detail::f(S{})); };",
    ] {
        check(&program(CHECK, ORDINARY, context), Want::Refuse);
    }
}

#[test]
fn array_reference_deduction_initialization_and_other_uses_refuse() {
    for body in [
        "([&]{ char a[] = #expr; return (expr) + sizeof(a); }())",
        "([&]{ auto s = #expr; return (expr) + *s; }())",
        "([&]{ const auto& a = #expr; return (expr) + sizeof(a); }())",
        "((expr) + sizeof(decltype(#expr)))",
        "((expr) + alignof(decltype(#expr)))",
        "((expr) + #expr[0])",
        "(static_cast<const char*>(#expr), (expr))",
    ] {
        refuses("", body);
    }
}

#[test]
fn d3_qualified_helper_in_a_switch_branch_decays() {
    let decls = r#"namespace testing::internal {
        struct Result { int value; };
        __attribute__((visibility("default"))) int report(const Result& r, const char*) {
            return r.value;
        }
    }"#;
    let body = "switch (0) case 0: default: if (false) return 0; else return ::testing::internal::report(::testing::internal::Result{(expr)}, #expr)";
    check(&program(decls, body, RUN.replace("return EXPECT", "EXPECT").as_str()), Want::Decays(1));
}

#[path = "wp5379/stream.rs"]
mod stream;

#[path = "wp5379/guards.rs"]
mod guards;

#[test]
fn d1_diagnose_if_after_definition_still_observes_the_string() {
    // Clang diagnoses the respelled length (20 > 18) even when sema
    // discards the attribute on the declaration after the definition.
    for severity in ["warning", "error"] {
        let late = format!(
            r#"int check(int v, const char* p) __attribute__((diagnose_if(__builtin_strlen(p) > 18, "long", "{severity}")));"#
        );
        check(&program(&format!("{CHECK}\n{late}"), ORDINARY, RUN), Want::Unknown);
        check(&program(&format!("{late}\n{CHECK}"), ORDINARY, RUN), Want::Unknown);
    }
}

#[test]
fn d1_attribute_exceptions_require_a_single_declaration() {
    let vis = r#"__attribute__((visibility("default"))) int check(int, const char*);"#;
    for decls in [format!("{vis}\n{CHECK}"), format!("{CHECK}\n{vis}")] {
        check(&program(&decls, ORDINARY, RUN), Want::Unknown);
    }
    check(
        &program(&format!("int check(int, const char*);\n{CHECK}"), ORDINARY, RUN),
        Want::Decays(1),
    );
}

#[test]
fn d1_ignored_attribute_syntax_also_blocks_a_chain() {
    // These spellings need not produce any AttrId in the kept lists.
    for decl in [
        "struct Friend { friend int check(int, const char*) __attribute__((unknown_sink)); };",
        "__attribute__((unknown_sink)) int check(int, const char*);",
        "int check(int, const char*) __attribute__((unknown_sink));",
        "int check(int, const char* __attribute__((unknown_sink)));",
        "[[vendor::unknown_sink]] int check(int, const char*);",
        "#define ATTR __attribute__((unknown_sink))\nint check(int, const char*) ATTR;",
    ] {
        check(&program(&format!("{CHECK}\n{decl}"), ORDINARY, RUN), Want::Unknown);
    }
}

#[test]
fn d3_constructor_chain_checks_attributes_on_the_definition() {
    for attr in ["__attribute__((visibility(\"default\")))", "__attribute__((unknown_sink))"] {
        let decls = format!(
            "struct Message {{ explicit Message(const char*); }};\n{attr} Message::Message(const char*) {{}}"
        );
        check(&program(&decls, "(Message(#expr), (expr))", RUN), Want::Unknown);
    }
}

#[test]
fn d1_format_on_a_redeclaration_refuses() {
    let decls = "int report(const char*, ...);
        __attribute__((format(printf, 1, 2))) int report(const char*, ...) { return 1; }";
    check(&program(decls, "(report(\"%s\", #expr), (expr))", RUN), Want::Unknown);
}

// Even on a sole declaration, any written attribute outside `{visibility, format}`
// (including attributes discarded by semantic triage, such as `diagnose_as_builtin`,
// or combined in one attribute list with `format`) refuses as Unknown.
#[test]
fn d1_sole_declaration_unkept_written_attributes_refuse() {
    let body = "(copy(buf, #expr), (expr))";
    for decls in [
        "char* copy(char* d, const char* s) __attribute__((diagnose_as_builtin(__builtin_strcpy, 1, 2)));\nchar buf[15];",
        "[[clang::diagnose_as_builtin(__builtin_strcpy, 1, 2)]] char* copy(char* d, const char* s);\nchar buf[15];",
        "char* copy(char* d, const char* s, ...) __attribute__((format(printf, 2, 3), diagnose_as_builtin(__builtin_strcpy, 1, 2)));\nchar buf[15];",
    ] {
        check(&program(decls, body, RUN), Want::Unknown);
    }
    // Also refuse a variadic call landing in `...` when the sole declaration
    // mixes `format` with a non-exempt dropped attribute in one list.
    let mixed_variadic = "char* copy(char* d, const char* fmt, ...) __attribute__((format(printf, 2, 3), diagnose_as_builtin(__builtin_strcpy, 1, 2)));\nchar buf[15];";
    check(&program(mixed_variadic, "(copy(buf, \"%s\", #expr), (expr))", RUN), Want::Unknown);
}

// A `format`-annotated function, `format_arg` callee, or implicit `printf`-family
// library builtin certifies only at `...` variadic argument positions—never at
// the format-string parameter or a `format_arg` parameter.
#[test]
fn d1_format_and_format_arg_refuse_fixed_positions_and_allow_ellipsis() {
    // 1. `<stdio.h>` `printf` format-string position refuses as Unknown.
    check(&program("#include <stdio.h>", "(printf(\"%\" #expr, 1), (expr))", RUN), Want::Unknown);
    // 2. User `format(printf, ...)` format-string position refuses as Unknown.
    let user_fmt = "int report(const char*, ...) __attribute__((format(printf, 1, 2)));";
    check(&program(user_fmt, "(report(\"%\" #expr, 1), (expr))", RUN), Want::Unknown);
    // 3. `format_arg` callee refuses as Unknown.
    let fmt_arg = "const char* tr(const char*) __attribute__((format_arg(1)));";
    check(&program(fmt_arg, "(tr(#expr), (expr))", RUN), Want::Unknown);
    // 4. Controls: landing in `...` still certifies with Clang 19 & 22 parity.
    accepts("#include <stdio.h>", "(printf(\"%s\", #expr), (expr))", 1);
    accepts(
        "__attribute__((format(printf, 1, 2))) int report(const char*, ...) { return 1; }",
        "(report(\"%s\", #expr), (expr))",
        1,
    );
}

// `#pragma GCC visibility push(default)` attaches `AttrKind::VISIBILITY` without
// written attribute syntax. A chain still refuses, while a sole declaration certifies.
#[test]
fn d1_pragma_visibility_chain_refuses_and_sole_decl_certifies() {
    let chain = r"
#pragma GCC visibility push(default)
int check(int v, const char*);
#pragma GCC visibility pop
int check(int v, const char*) { return v; }
";
    check(&program(chain, ORDINARY, RUN), Want::Unknown);

    let sole = r"
#pragma GCC visibility push(default)
int check(int v, const char*) { return v; }
#pragma GCC visibility pop
";
    accepts(sole, ORDINARY, 1);
}
