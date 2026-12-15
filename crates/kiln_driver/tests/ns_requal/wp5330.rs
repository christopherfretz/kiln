//! WP-5330: AST landing classification for `respell_stringized_argument_admissible`
//! (spec/ast.md "Namespace qualifier edits at a written site").

use kiln_driver::{LandingReason, StringizedLandingKind, respell_stringized_argument_admissible};

use super::*;

const COMPATS: [u8; 2] = [19, 22];

const MOVING_NS_PRELUDE: &str = "\
namespace legacy {
namespace detail {
struct S {};
inline int f(S) { return 1; }
}
}
using namespace legacy;
using namespace legacy::detail;
";

fn find_offset(src: &str, needle: &str) -> usize {
    src.find(needle).unwrap_or_else(|| panic!("missing `{needle}` in:\n{src}"))
}

fn spelled_rows(fe: &FrontEnd<'_, '_>, offset: usize, role: RefRole) -> Vec<WrittenRefId> {
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
    fe.ast
        .written_refs
        .iter()
        .filter_map(|(id, r)| {
            (r.role == role && fe.sm.spelling_loc(r.range.lo) == loc).then_some(id)
        })
        .collect()
}

fn check_stringized(
    src: &str,
    needle: &str,
    prefix_len: usize,
    replaced: u8,
    compat: u8,
    expect: Result<(), &[StringizedLandingKind]>,
) {
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", src);
    parse_at_compat(&path, src, compat, |fe, _, _| {
        let opening = ns(fe.ast, &["legacy"]);
        let pp = fe.pp.record().unwrap();
        let acme = fe.ast.symbols().intern("acme");
        let session =
            RequalSession::with_retained_openings(fe.ast, fe.sm, pp, &[opening], acme, &[])
                .unwrap();
        let rows = spelled_rows(fe, find_offset(src, needle) + prefix_len, RefRole::Expr);
        assert!(!rows.is_empty(), "compat {compat}: missing row for `{needle}` in:\n{src}");
        let row = rows[0];
        let target = session.projected_ref_owner(row).unwrap();
        let got = respell_stringized_argument_admissible(&session, row, replaced, target, false);
        match expect {
            Ok(()) => {
                let (new_path, cert) = got.unwrap_or_else(|e| {
                    panic!("compat {compat}: expected Decays certification, got {e:?}\n{src}")
                });
                assert!(!new_path.is_empty(), "compat {compat}: empty respelled path");
                assert_eq!(cert.admissible(), Ok(()), "compat {compat}");
                let kinds: Vec<_> =
                    cert.landings.iter().filter_map(|l| l.stringized_kind).collect();
                assert!(
                    !kinds.is_empty(),
                    "compat {compat}: expected at least one classified stringized landing"
                );
                assert!(
                    kinds.iter().all(|&k| k == StringizedLandingKind::Decays),
                    "compat {compat}: expected all Decays, got {kinds:?}"
                );
            }
            Err(expected_kinds) => {
                assert_eq!(
                    got,
                    Err(RequalReason::Landing(LandingReason::StringizedLanding(
                        expected_kinds.to_vec()
                    ))),
                    "compat {compat}: expected {expected_kinds:?} refusal on:\n{src}"
                );
            }
        }
    });
}

/// WP-5330: all five motivating length-observing shapes (`sizeof`, template
/// `const char(&)[N]` deduction, array-size overload selection, competing
/// `const char(&)[M]` / `const T&` / converting-constructor siblings, and
/// nested `XSTR`/`STR` under `sizeof`) refuse as `LengthObserved` at compat 19
/// and 22.
#[test]
fn wp5330_motivating_length_observed_shapes_refuse() {
    let cases = [
        (
            "sizeof(#expr)",
            "#define EXPECT(expr) ((expr) + int(sizeof(#expr)))\n\
             int run() { return EXPECT(detail::f(S{})) - 16; }\n",
        ),
        (
            "template const char(&)[N] deduction",
            "template <unsigned long N> int size_of(const char (&)[N]) { return int(N); }\n\
             #define EXPECT(expr) ((expr) + size_of(#expr))\n\
             int run() { return EXPECT(detail::f(S{})) - 16; }\n",
        ),
        (
            "array-size overload selection",
            "int sel(const char (&)[15]) { return 15; }\n\
             template <unsigned long N> int sel(const char (&)[N]) { return 99; }\n\
             #define EXPECT(expr) ((expr) + sel(#expr))\n\
             int run() { return EXPECT(detail::f(S{})) - 16; }\n",
        ),
        (
            "pre-edit const char* winner with competing const char(&)[M] sibling",
            "int sel(const char *) { return 1; }\n\
             int sel(const char (&)[21]) { return 21; }\n\
             #define EXPECT(expr) ((expr) + sel(#expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "pre-edit const void* winner with competing size-constrained template const T& sibling",
            "int sel(const void *) { return 1; }\n\
             template <typename T> requires (sizeof(T) > 18) int sel(const T &) { return 2; }\n\
             #define EXPECT(expr) ((expr) + sel(#expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "converting constructor overload with competing const char(&)[21] sibling",
            "struct View {\n\
               View(const char *) {}\n\
               View(const char (&)[21]) {}\n\
             };\n\
             int take(View) { return 0; }\n\
             #define EXPECT(expr) ((expr) + take(#expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "converting constructor template deducing const char(&)[N]",
            "struct TView {\n\
               template <unsigned long N> TView(const char (&)[N]) {}\n\
             };\n\
             int take(TView) { return 0; }\n\
             #define EXPECT(expr) ((expr) + take(#expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "nested XSTR/STR under sizeof",
            "#define STR(x) #x\n\
             #define XSTR(x) STR(x)\n\
             #define EXPECT(expr) ((expr) + int(sizeof(XSTR(expr))))\n\
             int run() { return EXPECT(detail::f(S{})) - 16; }\n",
        ),
    ];

    for compat in COMPATS {
        for (label, body) in cases {
            let src = format!("{MOVING_NS_PRELUDE}{body}");
            check_stringized(
                &src,
                "detail::f(S{})",
                "detail::".len(),
                1,
                compat,
                Err(&[StringizedLandingKind::LengthObserved]),
            );
            let _ = label;
        }
    }
}

/// WP-5330: additional array-type and length-observing contexts (`alignof`,
/// `decltype`, `auto&`, `decltype(auto)`, `const char(&)[N]`, `char[]` init,
/// structured bindings, string UDL, literal concatenation under `sizeof`,
/// subscripting, pointer arithmetic, conditional-operator `sizeof`, range-for,
/// and mixed decaying + length-observing copies) all refuse as `LengthObserved`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5330_additional_length_observed_contexts_refuse() {
    let cases = [
        (
            "alignof(#expr)",
            "#define EXPECT(expr) ((expr) + int(alignof(#expr)))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "decltype(#expr)",
            "#define EXPECT(expr) ([&]() { using T = decltype(#expr); return (expr) + int(sizeof(T)); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "decltype((#expr))",
            "#define EXPECT(expr) ([&]() { using T = decltype((#expr)); return (expr) + int(sizeof(T)); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "auto& binding",
            "#define EXPECT(expr) ([&]() { auto &r = #expr; return (expr) + int(sizeof(r)); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "decltype(auto) binding",
            "#define EXPECT(expr) ([&]() { decltype(auto) r = #expr; return (expr) + int(sizeof(r)); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "explicit const char(&)[N] binding",
            "#define EXPECT(expr) ([&]() { const char (&r)[15] = #expr; return (expr) + int(r[0]); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "char buf[] array initialization",
            "#define EXPECT(expr) ([&]() { char buf[] = #expr; return (expr) + int(buf[0]); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "structured binding from string literal",
            "#define EXPECT(expr) ([&]() { \\\n\
               auto &[c0, c1, c2, c3, c4, c5, c6, c7, c8, c9, c10, c11, c12, c13, c14] = #expr; \\\n\
               return (expr) + int(c0) + int(c14); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "string user-defined literal",
            "int operator\"\"_sv(const char *, unsigned long n) { return int(n); }\n\
             #define EXPECT(expr) ((expr) + (#expr \"\"_sv))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "concatenated #expr \"x\" under sizeof",
            "#define EXPECT(expr) ((expr) + int(sizeof(#expr \"x\")))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "concatenated \"x\" #expr under sizeof",
            "#define EXPECT(expr) ((expr) + int(sizeof(\"x\" #expr)))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "subscript (#expr)[0]",
            "#define EXPECT(expr) ((expr) + int((#expr)[0]))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "pointer arithmetic #expr + 1",
            "int take_ptr(const char *p) { return p != nullptr; }\n\
             #define EXPECT(expr) ((expr) + take_ptr(#expr + 1))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "sizeof on conditional operator with string literal",
            "#define EXPECT(expr) ((expr) + int(sizeof(true ? #expr : \"short\")))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "range-based for over #expr",
            "#define EXPECT(expr) ([&]() { int n = (expr); for (char c : #expr) n += c; return n; }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "address-of array literal &#expr ([conv.array])",
            "#define EXPECT(expr) ((expr) + int(sizeof(*&#expr)))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "non-dependent aggregate InitListExpr into char[16] ([dcl.init.string])",
            "struct Msg { char text[16]; };\n\
             #define EXPECT(expr) ([&]() { Msg m{#expr}; return (expr) + int(m.text[0]); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "field default member initializer into char[16] ([dcl.init.string])",
            "#define EXPECT(expr) ([&]() { struct T { char name[16] = #expr; }; T t; return (expr) + int(t.name[0]); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "parameter default argument binding const char(&)[15] ([dcl.init.ref])",
            "#define EXPECT(expr) ([&]() { auto g = [](const char (&r)[15] = #expr) { return int(r[0]); }; return (expr) + g(); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "constructor member initializer into char[16] field ([dcl.init.string])",
            "#define EXPECT(expr) ([&]() { struct C { char name[16]; C() : name(#expr) {} }; C c; return (expr) + int(c.name[0]); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "decltype through conditional operator ([expr.cond])",
            "#define EXPECT(expr) ([&]() { using T = decltype(true ? #expr : \"short\"); return (expr) + int(sizeof(T)); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "decltype(auto) through conditional operator ([expr.cond], [dcl.type.auto.deduct])",
            "#define EXPECT(expr) ([&]() { decltype(auto) r = (true ? #expr : \"short\"); return (expr) + int(sizeof(r)); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "function pointer taking const char(&)[15] ([conv.array])",
            "void sink_arr(const char (&)[15]) {}\n\
             #define EXPECT(expr) ([&]() { void (*fp)(const char (&)[15]) = &sink_arr; fp(#expr); return (expr); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "structured binding by value from string literal ([dcl.struct.bind])",
            "#define EXPECT(expr) ([&]() { \\\n\
               auto [c0, c1, c2, c3, c4, c5, c6, c7, c8, c9, c10, c11, c12, c13, c14] = #expr; \\\n\
               return (expr) + int(c0) + int(c14); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
    ];

    for compat in COMPATS {
        for (label, body) in cases {
            let src = format!("{MOVING_NS_PRELUDE}{body}");
            check_stringized(
                &src,
                "detail::f(S{})",
                "detail::".len(),
                1,
                compat,
                Err(&[StringizedLandingKind::LengthObserved]),
            );
            let _ = label;
        }
    }
}

/// WP-5330 (`[over.match]`, `[basic.lookup.argdep]`, `[namespace.udir]`,
/// `[namespace.udecl]`, `[over.ics.rank]`): sema's counterfactual overload
/// resolution refuses competing array-bound siblings regardless of how they
/// entered the overload set — ADL, using-directives, derived-class using
/// declarations, template-argument ADL operators, block-scope declarations,
/// member operators, and constructors.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5330_sema_overload_resolution_refuses_nonlocal_array_siblings() {
    let cases = [
        (
            "ADL sibling in associated namespace ([basic.lookup.argdep])",
            "namespace adl { struct Tag {}; int sel(Tag, const char (&)[21]) { return 21; } }\n\
             int sel(adl::Tag, const char *) { return 1; }\n\
             #define EXPECT(expr) ((expr) + sel(adl::Tag{}, #expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "using-directive sibling ([namespace.udir])",
            "namespace extra { int sel(const char (&)[21]) { return 21; } }\n\
             int sel(const char *) { return 1; }\n\
             using namespace extra;\n\
             #define EXPECT(expr) ((expr) + sel(#expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "derived class using Base::sel with array sibling, explicit object ([namespace.udecl])",
            "struct Base { int sel(const char *, int) { return 1; } };\n\
             struct Der : Base {\n\
               using Base::sel;\n\
               int sel(const char (&)[21], int) { return 21; }\n\
             };\n\
             #define EXPECT(expr) ((expr) + Der{}.sel(#expr, 0))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "derived class using Base::sel with array sibling, implicit this ([namespace.udecl])",
            "struct Base { int sel(const char *, int) { return 1; } };\n\
             #define EXPECT(expr) ((expr) + sel(#expr, 0))\n\
             struct Der : Base {\n\
               using Base::sel;\n\
               int sel(const char (&)[21], int) { return 21; }\n\
               int run() { return EXPECT(detail::f(S{})); }\n\
             };\n",
        ),
        (
            "template-argument ADL operator<< sibling ([basic.lookup.argdep], [over.match.oper])",
            "namespace adl {\n\
               struct Tag {};\n\
               template <typename T> struct Box {};\n\
               template <typename T> int operator<<(Box<T>, const char (&)[21]) { return 21; }\n\
             }\n\
             template <typename T> int operator<<(adl::Box<T>, const char *) { return 1; }\n\
             #define EXPECT(expr) ((expr) + (adl::Box<adl::Tag>{} << #expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "block-scope sibling declaration ([basic.lookup.unqual])",
            "int sel(const char *) { return 1; }\n\
             #define EXPECT(expr) ((expr) + sel(#expr))\n\
             int run() {\n\
               int sel(const char *);\n\
               int sel(const char (&)[21]);\n\
               return EXPECT(detail::f(S{}));\n\
             }\n",
        ),
        (
            "member operator<< with competing const char(&)[21] sibling ([over.match.oper])",
            "struct OS {\n\
               int operator<<(const char *) { return 1; }\n\
               int operator<<(const char (&)[21]) { return 21; }\n\
             };\n\
             #define EXPECT(expr) ((expr) + (OS{} << #expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "direct constructor with competing const char(&)[21] sibling ([over.match.ctor])",
            "struct Box {\n\
               int v;\n\
               Box(const char *) : v(1) {}\n\
               Box(const char (&)[21]) : v(21) {}\n\
             };\n\
             #define EXPECT(expr) ((expr) + Box(#expr).v)\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "copy-initialization constructor with competing const char(&)[21] sibling ([over.match.copy])",
            "struct Box {\n\
               int v;\n\
               Box(const char *) : v(1) {}\n\
               Box(const char (&)[21]) : v(21) {}\n\
             };\n\
             #define EXPECT(expr) ([&]() { Box b = #expr; return (expr) + b.v; }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
    ];

    for compat in COMPATS {
        for (label, body) in cases {
            let src = format!("{MOVING_NS_PRELUDE}{body}");
            check_stringized(
                &src,
                "detail::f(S{})",
                "detail::".len(),
                1,
                compat,
                Err(&[StringizedLandingKind::LengthObserved]),
            );
            let _ = label;
        }
    }
}

/// WP-5330 (`[conv.array]`, `[over.ics.rank]`): real standard-library
/// `<iostream>` (`std::cout << #expr`, whose candidate set includes the
/// constrained rvalue-stream insertion template) and `<string>`
/// (`std::string(#expr)` and copy-initialized `std::string s = #expr;`)
/// certify cleanly as `Decays` at compat 19 and 22.
#[test]
fn wp5330_stdlib_iostream_and_string_certify_decays() {
    let iostream_src = format!(
        "#include <iostream>\n\
         {MOVING_NS_PRELUDE}\
         #define EXPECT(expr) (std::cout << #expr, (expr))\n\
         int run() {{ return EXPECT(detail::f(S{{}})); }}\n"
    );
    let string_direct_src = format!(
        "#include <string>\n\
         {MOVING_NS_PRELUDE}\
         #define EXPECT(expr) ([&]() {{ std::string s(#expr); return (expr) + int(s.empty()); }}())\n\
         int run() {{ return EXPECT(detail::f(S{{}})); }}\n"
    );
    let string_copy_src = format!(
        "#include <string>\n\
         {MOVING_NS_PRELUDE}\
         #define EXPECT(expr) ([&]() {{ std::string s = #expr; return (expr) + int(s.empty()); }}())\n\
         int run() {{ return EXPECT(detail::f(S{{}})); }}\n"
    );

    for compat in COMPATS {
        for src in [&iostream_src, &string_direct_src, &string_copy_src] {
            check_stringized(src, "detail::f(S{})", "detail::".len(), 1, compat, Ok(()));
        }
    }
}

/// WP-5330 (`[expr.const]`, `[cpp.stringize]`): a stringized literal reaching
/// any manifestly constant-evaluated context (non-type template argument,
/// `static_assert`, `if constexpr`, `constexpr` / `constinit` initializer)
/// fails closed as `Unknown` even when passed through a decayed `const char *`
/// call, while an ordinary runtime call certifies as `Decays` and direct
/// `sizeof(#expr)` inside `static_assert` stays `LengthObserved`.
#[test]
fn wp5330_manifestly_constant_evaluated_contexts_refuse_unknown() {
    let clen_prelude = "\
        constexpr int clen(const char *s) {\n\
          int n = 0;\n\
          while (s[n]) ++n;\n\
          return n;\n\
        }\n\
        template <int N> struct Pick { static constexpr int v = N; };\n";

    let unknown_cases = [
        (
            "non-type template argument via constexpr call",
            "#define EXPECT(expr) ((expr) + Pick<clen(#expr)>::v)\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "static_assert condition via constexpr call",
            "#define EXPECT(expr) ([&]() { static_assert(clen(#expr) > 0); return (expr); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "if constexpr condition via constexpr call",
            "#define EXPECT(expr) ([&]() { if constexpr (clen(#expr) > 0) return (expr); else return 0; }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "constexpr variable initializer via constexpr call",
            "#define EXPECT(expr) ([&]() { constexpr int n = clen(#expr); return (expr) + n; }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "constexpr variable initialized by lambda macro containing constexpr call",
            "#define EXPECT(expr) ([&]() { return clen(#expr) + (expr); }())\n\
             int run() { constexpr int n = EXPECT(detail::f(S{})); return n; }\n",
        ),
        (
            "constinit variable initializer via constexpr call",
            "#define EXPECT(expr) (clen(#expr) + (expr))\n\
             constinit int g_val = EXPECT(detail::f(S{}));\n",
        ),
    ];

    let runtime_control = format!(
        "{MOVING_NS_PRELUDE}{clen_prelude}\
         #define EXPECT(expr) ([&]() {{ int n = clen(#expr); return (expr) + n; }}())\n\
         int run() {{ return EXPECT(detail::f(S{{}})); }}\n"
    );

    let direct_sizeof_in_static_assert = format!(
        "{MOVING_NS_PRELUDE}\
         #define EXPECT(expr) ([&]() {{ static_assert(sizeof(#expr) == 15); return (expr); }}())\n\
         int run() {{ return EXPECT(detail::f(S{{}})); }}\n"
    );

    for compat in COMPATS {
        for (label, body) in unknown_cases {
            let src = if label.contains("constinit") || label.contains("lambda macro") {
                format!(
                    "namespace legacy {{\n\
                     namespace detail {{\n\
                     struct S {{}};\n\
                     constexpr int f(S) {{ return 1; }}\n\
                     }}\n\
                     }}\n\
                     using namespace legacy;\n\
                     using namespace legacy::detail;\n\
                     {clen_prelude}{body}"
                )
            } else {
                format!("{MOVING_NS_PRELUDE}{clen_prelude}{body}")
            };
            check_stringized(
                &src,
                "detail::f(S{})",
                "detail::".len(),
                1,
                compat,
                Err(&[StringizedLandingKind::Unknown]),
            );
            let _ = label;
        }
        check_stringized(&runtime_control, "detail::f(S{})", "detail::".len(), 1, compat, Ok(()));
        check_stringized(
            &direct_sizeof_in_static_assert,
            "detail::f(S{})",
            "detail::".len(),
            1,
            compat,
            Err(&[StringizedLandingKind::LengthObserved]),
        );
    }
}

/// WP-5330: multi-landing refusals report every delivered stringized landing's
/// classification in preprocessing order rather than only the first failure.
#[test]
fn wp5330_multi_landing_refusal_reports_every_stringized_kind() {
    use StringizedLandingKind as K;

    type MultiCase<'a> = (&'a str, &'a str, Result<(), &'a [K]>);
    let cases: [MultiCase<'_>; 4] = [
        (
            "Decays followed by LengthObserved",
            "int log_msg(int v, const char *) { return v; }\n\
             #define EXPECT(expr) (log_msg((expr), #expr) + int(sizeof(#expr)))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
            Err(&[K::Decays, K::LengthObserved]),
        ),
        (
            "Decays followed by Unknown",
            "int log_msg(int v, const char *) { return v; }\n\
             #define EXPECT(expr) (log_msg((expr), #expr) + ([&]() { static_assert(true, #expr); return 0; }()))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
            Err(&[K::Decays, K::Unknown]),
        ),
        (
            "LengthObserved followed by Unknown",
            "#define EXPECT(expr) (int(sizeof(#expr)) + ([&]() { static_assert(true, #expr); return (expr); }()))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
            Err(&[K::LengthObserved, K::Unknown]),
        ),
        (
            "Two Decays landings both certify",
            "int log_msg(int v, const char *) { return v; }\n\
             #define EXPECT(expr) (log_msg((expr), #expr) + log_msg(0, #expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
            Ok(()),
        ),
    ];

    for compat in COMPATS {
        for (label, body, expect) in cases {
            let src = format!("{MOVING_NS_PRELUDE}{body}");
            check_stringized(&src, "detail::f(S{})", "detail::".len(), 1, compat, expect);
            let _ = label;
        }
    }
}

/// WP-5330: decaying controls (`operator<<` member and free, `printf`,
/// non-overloaded `const char *` param, nested `XSTR`/`STR` diagnostic,
/// `const char *` / `auto` pointer variable, explicit `static_cast<const char *>`,
/// concatenated `#expr "x"` / `"x" #expr` decaying to `const char *`, conditional
/// operator into `const char *`, and `const char *`-only converting constructor)
/// certify cleanly and report `StringizedLandingKind::Decays`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5330_decaying_controls_certify_with_decays_kind() {
    let cases = [
        (
            "member operator<< with non-array sibling overloads",
            "struct OStream {\n\
               OStream &operator<<(const char *) { return *this; }\n\
               OStream &operator<<(const void *) { return *this; }\n\
               OStream &operator<<(int) { return *this; }\n\
               OStream &operator<<(bool) { return *this; }\n\
             };\n\
             OStream &stream();\n\
             #define EXPECT(expr) (stream() << #expr, (expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "free operator<< with non-array sibling overloads",
            "struct Log {};\n\
             Log &operator<<(Log &os, const char *) { return os; }\n\
             Log &operator<<(Log &os, int) { return os; }\n\
             Log &logger();\n\
             #define EXPECT(expr) (logger() << #expr, (expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "variadic printf",
            "int my_printf(const char *fmt, ...);\n\
             #define EXPECT(expr) (my_printf(\"%s\", #expr), (expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "non-overloaded const char* param",
            "int check(int value, const char *) { return value; }\n\
             #define EXPECT(expr) check((expr), #expr)\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "nested XSTR/STR diagnostic",
            "int check(int value, const char *) { return value; }\n\
             #define STR(x) #x\n\
             #define XSTR(x) STR(x)\n\
             #define EXPECT(expr) check((expr), XSTR(expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "const char* variable and auto pointer variable",
            "#define EXPECT(expr) ([&]() { const char *p = #expr; auto q = #expr; return (expr) + (p == q); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "explicit static_cast<const char*>",
            "int check(int value, const char *) { return value; }\n\
             #define EXPECT(expr) check((expr), static_cast<const char *>(#expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "concatenated #expr \"x\" decaying to const char*",
            "int check(int value, const char *) { return value; }\n\
             #define EXPECT(expr) check((expr), #expr \"x\")\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "concatenated \"x\" #expr decaying to const char*",
            "int check(int value, const char *) { return value; }\n\
             #define EXPECT(expr) check((expr), \"x\" #expr)\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "conditional operator decaying into const char*",
            "int check(int value, const char *) { return value; }\n\
             #define EXPECT(expr) check((expr), true ? #expr : \"fallback\")\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "const char*-only converting constructor",
            "struct PlainMsg { PlainMsg(const char *) {} };\n\
             int check(int value, PlainMsg) { return value; }\n\
             #define EXPECT(expr) check((expr), #expr)\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "function pointer taking const char*",
            "void sink_ptr(const char *) {}\n\
             #define EXPECT(expr) ([&]() { void (*fp)(const char *) = &sink_ptr; fp(#expr); return (expr); }())\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "non-template const char* unconditionally beats unconstrained template const T& ([over.match.best])",
            "int sel(const char *) { return 1; }\n\
             template <typename T> int sel(const T &) { return 2; }\n\
             #define EXPECT(expr) ((expr) + sel(#expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
        (
            "non-template converting ctor beats template array ctor for every length ([over.match.best])",
            "struct View {\n\
               View(const char *) {}\n\
               template <unsigned long N> View(const char (&)[N]) {}\n\
             };\n\
             int take(View) { return 0; }\n\
             #define EXPECT(expr) ((expr) + take(#expr))\n\
             int run() { return EXPECT(detail::f(S{})); }\n",
        ),
    ];

    for compat in COMPATS {
        for (label, body) in cases {
            let src = format!("{MOVING_NS_PRELUDE}{body}");
            check_stringized(&src, "detail::f(S{})", "detail::".len(), 1, compat, Ok(()));
            let _ = label;
        }
    }
}

/// WP-5330: unprovable landings (inside an uninstantiated dependent template
/// call, an unevaluated `static_assert` message, or a `[[deprecated(#expr)]]`
/// attribute with no `StringLiteral` AST expression node) fail closed as
/// `Unknown`.
#[test]
fn wp5330_unknown_landings_refuse_as_unknown() {
    let dependent_template = format!(
        "{MOVING_NS_PRELUDE}\
         #define EXPECT(expr) ((expr) + dep_sink(t, #expr))\n\
         template <typename T>\n\
         int dep_wrap(T t) {{ return EXPECT(detail::f(S{{}})); }}\n"
    );

    let static_assert_msg = format!(
        "{MOVING_NS_PRELUDE}\
         #define EXPECT(expr) ([&]() {{ static_assert(true, #expr); return (expr); }}())\n\
         int run() {{ return EXPECT(detail::f(S{{}})); }}\n"
    );

    let deprecated_attr_msg = format!(
        "{MOVING_NS_PRELUDE}\
         #define EXPECT(expr) ([&]() {{ [[deprecated(#expr)]] int unused = 0; (void)unused; return (expr); }}())\n\
         int run() {{ return EXPECT(detail::f(S{{}})); }}\n"
    );

    let unknown_attr_msg = format!(
        "{MOVING_NS_PRELUDE}\
         #define EXPECT(expr) ([&]() {{ [[unknown_vendor::tag(#expr)]] int unused = 0; (void)unused; return (expr); }}())\n\
         int run() {{ return EXPECT(detail::f(S{{}})); }}\n"
    );

    for compat in COMPATS {
        for src in
            [&dependent_template, &static_assert_msg, &deprecated_attr_msg, &unknown_attr_msg]
        {
            check_stringized(
                src,
                "detail::f(S{})",
                "detail::".len(),
                1,
                compat,
                Err(&[StringizedLandingKind::Unknown]),
            );
        }
    }
}
