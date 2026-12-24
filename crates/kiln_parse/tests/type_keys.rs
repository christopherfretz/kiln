//! The key printer (spec/types.md §12.1, spec/ast.md §20.5; WP-2477,
//! WP-2545): `AstNames::type_key` prints two different types apart where
//! clang's diagnostic text, which kiln's diagnostic printer follows,
//! prints them alike. Each case parses a TU, takes the types of the
//! variables named `v<N>`, and compares their keys and their diagnostic
//! (canonical) spelling.

use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::diag_names::DiagNames;
use kiln_ast::dump::AstNames;
use kiln_ast::types::{PrintOptions, print_type};
use kiln_ast::{Ast, QualType};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// The types of the variables `v0`, `v1`, ... of `src` (which must
/// compile cleanly), in name order, as (key, diagnostic canonical
/// spelling).
fn keys(src: &str) -> Vec<(String, String)> {
    let interner = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions::default();
    let ast: Ast = parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
    let diags: Vec<String> = sink.take().iter().map(|d| d.message.clone()).collect();
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    let mut vars: Vec<(u32, QualType)> = Vec::new();
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if n.kind() != DeclKind::Var {
            continue;
        }
        let Some(name) = ast.names.simple_spelling(n.name(), &interner) else { continue };
        if let Some(i) = name.strip_prefix('v').and_then(|i| i.parse().ok()) {
            vars.push((i, n.ty().expect("a variable's type")));
        }
    }
    // A function template's variables repeat in each instantiation, in
    // creation order (the pattern's first).
    vars.sort_by_key(|v| v.0);
    let key_names = AstNames::for_keys(&ast, &sm);
    let diag_names = DiagNames::new(&ast, Some(&sm), 19);
    vars.iter()
        .map(|&(_, q)| {
            (key_names.type_key(q), print_type(&ast.types, &diag_names, q, PrintOptions::CANONICAL))
        })
        .collect()
}

/// The types of the variables `v0`, `v1`, ... of `src` as the
/// uncaught-exception note names an exception object's type
/// (`DiagNames::thrown_type_name`, WP-3408) at `-fclang-compat=<compat>`,
/// with the plain diagnostic printer's canonical spelling.
fn thrown(src: &str, compat: u32) -> Vec<(String, String)> {
    let interner = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions::default();
    let ast: Ast = parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
    let diags: Vec<String> = sink.take().iter().map(|d| d.message.clone()).collect();
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    let mut vars: Vec<(u32, QualType)> = Vec::new();
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if n.kind() != DeclKind::Var {
            continue;
        }
        let Some(name) = ast.names.simple_spelling(n.name(), &interner) else { continue };
        if let Some(i) = name.strip_prefix('v').and_then(|i| i.parse().ok()) {
            vars.push((i, n.ty().expect("a variable's type")));
        }
    }
    vars.sort_by_key(|v| v.0);
    let names = DiagNames::new(&ast, Some(&sm), compat);
    vars.iter()
        .map(|&(_, q)| {
            (names.thrown_type_name(q), print_type(&ast.types, &names, q, PrintOptions::CANONICAL))
        })
        .collect()
}

/// WP-3408 (spec/oven.md "Exceptions", spec/types.md §12.1): the
/// thrown-type printer is the diagnostic printer on the canonical,
/// cv-unqualified type, except that a class or enumeration declared in a
/// function prints through it, at both compatibility levels and inside
/// template arguments; so a local class and a class of the unnamed
/// namespace never print as the namespace-scope `error`, which the
/// diagnostic printer prints alike.
#[test]
fn thrown_type_names_follow_one_rule() {
    let src = "struct error {};\n\
               namespace lib { inline namespace v0 { struct error {}; } }\n\
               namespace app { namespace lib { inline namespace v0 { struct error {}; } } }\n\
               namespace m { inline namespace v1 { struct e {}; } inline namespace v2 { struct e {}; } }\n\
               namespace u { namespace { struct error {}; } }\n\
               template <class T> struct box { struct nested {}; };\n\
               using alias = const lib::v0::error;\n\
               error v0;\n\
               lib::v0::error v1;\n\
               alias v2;\n\
               app::lib::v0::error v3;\n\
               m::v1::e v4;\n\
               box<alias>::nested v5;\n\
               u::error v12;\n\
               const app::lib::error *v6;\n\
               void f() { struct error {}; error v7; box<error> v8; }\n\
               namespace q { void g(int) { enum E { x }; struct o { struct in {}; }; E v9; o::in v10; } }\n\
               void h() { struct error {}; error x; volatile error &v11 = x; }\n";
    for compat in [19, 22] {
        let got = thrown(src, compat);
        let t: Vec<&str> = got.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(
            t,
            [
                "error",
                "lib::error",
                "lib::error",
                "app::lib::error",
                "m::v1::e",
                "box<const lib::error>::nested",
                "const app::lib::error *",
                "f()::error",
                "box<f()::error>",
                "q::g(int)::E",
                "q::g(int)::o::in",
                "volatile h()::error &",
                "u::(anonymous namespace)::error",
            ][..],
            "compat {compat}"
        );
        // Where no function is involved it is the diagnostic printer's
        // canonical spelling; there the local classes print bare.
        assert_eq!(got[12].0, got[12].1, "{compat}");
        // `v2`'s type is `const`: an exception object's type drops it.
        assert_eq!(got[2].1, "const lib::error", "{compat}");
        for i in [0, 1, 3, 4, 5, 6] {
            assert_eq!(got[i].0, got[i].1, "{compat}: v{i}");
        }
        assert_eq!(got[7].1, "error", "{compat}");
        assert_eq!(got[8].1, "box<error>", "{compat}");
    }
}

/// Asserts the keys are `want`, all distinct, while the diagnostic
/// spellings of the first two are `alike`.
fn check(src: &str, want: &[&str], alike: &str) {
    let got = keys(src);
    let k: Vec<&str> = got.iter().map(|g| g.0.as_str()).collect();
    assert_eq!(k, want, "keys");
    for (i, a) in k.iter().enumerate() {
        assert!(!k[..i].contains(a), "{a} printed twice");
    }
    assert_eq!(got[0].1, alike);
    assert_eq!(got[1].1, alike);
}

#[test]
fn null_pointer_arguments_keep_their_type() {
    check(
        "template <auto P> struct S {};\n\
         template <int *P> struct T {};\n\
         struct X { int m; };\n\
         S<(int *)nullptr> v0;\n\
         S<(char *)nullptr> v1;\n\
         S<nullptr> v2;\n\
         S<(int X::*)nullptr> v3;\n\
         T<nullptr> v4;\n",
        &[
            "S<(int *)nullptr>",
            "S<(char *)nullptr>",
            "S<nullptr>",
            "S<(int X::*)nullptr>",
            "T<nullptr>",
        ],
        "S<nullptr>",
    );
}

#[test]
fn local_classes_carry_their_function() {
    check(
        "template <class T> struct store {};\n\
         namespace n { void f(int); }\n\
         void n::f(int) { struct Local {}; store<Local> v0; }\n\
         void g() { struct Local {}; store<Local> v1; }\n\
         void g(long) { struct Local { struct In {}; }; store<Local::In> v2; }\n\
         struct C {\n\
           void m() const & { struct Local {}; store<Local> v3; }\n\
           void m() && { struct Local {}; store<Local> v4; }\n\
         };\n\
         template <class U> void k() { struct Local {}; store<Local> v5; }\n\
         template void k<int>();\n\
         template void k<long>();\n\
         void s() { { struct Local {}; store<Local> v6; } { struct Local {}; store<Local> v7; } }\n\
         void t() { static int x; struct Local {}; store<Local> v8; }\n",
        &[
            "store<n::f(int)::Local>",
            "store<g()::Local>",
            "store<g(long)::Local::In>",
            "store<C::m() const &::Local>",
            "store<C::m() &&::Local>",
            "store<k()::Local>",
            "store<k<int>()::Local>",
            "store<k<long>()::Local>",
            "store<s()::Local>",
            "store<s()::Local#2>",
            "store<t()::Local>",
        ],
        "store<Local>",
    );
}

#[test]
fn closures_and_unnamed_local_classes_carry_their_location() {
    let got = keys(
        "template <class T> struct store {};\n\
         void f() { auto l = [] {}; store<decltype(l)> v0; }\n\
         void g() { auto l = [] {}; store<decltype(l)> v1; }\n\
         void h() { struct { int a; } u; store<decltype(u)> v2; }\n\
         void i() { struct { int a; } u; store<decltype(u)> v3; }\n",
    );
    let k: Vec<&str> = got.iter().map(|g| g.0.as_str()).collect();
    assert_eq!(
        k,
        [
            "store<f()::(lambda at t.cpp:2:21)>",
            "store<g()::(lambda at t.cpp:3:21)>",
            "store<h()::(unnamed struct at t.cpp:4:12)>",
            "store<i()::(unnamed struct at t.cpp:5:12)>",
        ]
    );
}

#[test]
fn local_entities_as_values_carry_their_function() {
    check(
        "template <int *P> struct T {};\n\
         template <auto E> struct U {};\n\
         void f() { static int x; T<&x> v0; enum E { e }; U<e> v2; }\n\
         void g() { static int x; T<&x> v1; enum E { e }; U<e> v3; }\n",
        &["T<&f()::x>", "T<&g()::x>", "U<f()::e>", "U<g()::e>"],
        "T<&x>",
    );
}

/// WP-3481 (spec/types.md §12.1 "Declaration keys"): a pointer argument
/// names its object or function by its declaration key, so the static
/// locals `x` of sibling blocks ([stmt.dcl]/3) and two overloads ([over])
/// print apart, where the diagnostic printer prints them alike.
#[test]
fn declarations_as_values_are_told_apart() {
    check(
        "template <int *P> struct T {};\n\
         template <auto F> struct H {};\n\
         int ov(int);\n\
         int ov(long);\n\
         void s() { { static int x; T<&x> v0; } { static int x; T<&x> v1; } }\n\
         H<static_cast<int (*)(int)>(ov)> v2;\n\
         H<static_cast<int (*)(long)>(ov)> v3;\n",
        &["T<&s()::x>", "T<&s()::x#2>", "H<&ov(int)>", "H<&ov(long)>"],
        "T<&x>",
    );
}

/// Parses `src` cleanly and returns `(AstNames::for_keys, AstNames::new)`
/// declaration keys for every explicit instantiation of function `name` in
/// declaration order.
fn fn_spec_keys(src: &str, fn_name: &str) -> Vec<(String, String)> {
    let interner = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions::default();
    let ast: Ast = parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
    let diags: Vec<String> = sink.take().iter().map(|d| d.message.clone()).collect();
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    let key_names = AstNames::for_keys(&ast, &sm);
    let exact_names = AstNames { exact_floats: true, ..AstNames::new(&ast) };
    let mut out = Vec::new();
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if !n.kind().is_function() || ast.spec_info(d).is_none() {
            continue;
        }
        if ast.names.simple_spelling(n.name(), &interner).as_deref() != Some(fn_name) {
            continue;
        }
        let mut exact = String::new();
        exact_names.write_qualified_spec_name(d, &mut exact);
        if let Some((_, info)) = ast.spec_info(d) {
            kiln_ast::types::write_arg_list_scoped_of(
                &ast.types,
                &exact_names,
                d,
                ast.types.canonical_args(info.args),
                &mut exact,
            );
        }
        exact.push_str("()");
        out.push((key_names.decl_key(d), exact));
    }
    out
}

/// WP-3883: floating-point non-type template arguments print losslessly with
/// shortest round-trip digits and type suffix, so distinct values and types
/// never collide.
#[test]
fn float_nttp_keys_are_lossless() {
    let src = "template <auto V> void ei() {}\n\
               struct F { double d; };\n\
               template <const F *P> void pei() {}\n\
               template <F V> void wrap() { pei<&V>(); }\n\
               template void ei<1.0>();\n\
               template void ei<1.0000000000000002>();\n\
               template void ei<1.0f>();\n\
               template void ei<1.0000001f>();\n\
               template void ei<1.0L>();\n\
               template void ei<(_Float16)1.0>();\n\
               template void ei<(__bf16)1.0>();\n\
               template void ei<(__float128)1.0>();\n\
               template void ei<0.0>();\n\
               template void ei<-0.0>();\n\
               template void ei<__builtin_inf()>();\n\
               template void ei<-__builtin_inf()>();\n\
               template void ei<__builtin_inff()>();\n\
               template void ei<__builtin_nan(\"\")>();\n\
               template void ei<-__builtin_nan(\"\")>();\n\
               template void ei<__builtin_nan(\"1\")>();\n\
               template void ei<__builtin_nanf(\"\")>();\n\
               template void ei<F{0.1}>();\n\
               template void ei<F{0.10000000000000002}>();\n\
               template void wrap<F{0.1}>();\n\
               template void wrap<F{0.10000000000000002}>();\n";
    let got = fn_spec_keys(src, "ei");
    let keys: Vec<&str> = got.iter().map(|g| g.0.as_str()).collect();
    let exact: Vec<&str> = got.iter().map(|g| g.1.as_str()).collect();
    assert_eq!(keys, exact, "AstNames::for_keys and AstNames with exact_floats agree");
    assert_eq!(
        keys,
        [
            "ei<1e0>()",
            "ei<1.0000000000000002e0>()",
            "ei<1e0f>()",
            "ei<1.0000001e0f>()",
            "ei<1e0L>()",
            "ei<1e0f16>()",
            "ei<1e0bf16>()",
            "ei<1e0Q>()",
            "ei<0e0>()",
            "ei<-0e0>()",
            "ei<inf>()",
            "ei<-inf>()",
            "ei<(float)inf>()",
            "ei<nan>()",
            "ei<-nan>()",
            "ei<nan(0x1)>()",
            "ei<(float)nan>()",
            "ei<F{1e-1}>()",
            "ei<F{1.0000000000000002e-1}>()",
        ]
    );
    // Every printed name is distinct.
    for (i, k) in keys.iter().enumerate() {
        assert!(!keys[..i].contains(k), "duplicate key: {k}");
    }
    // Pointers to template parameter objects (&F{0.1} vs &F{0.10000000000000002}).
    let ptrs = fn_spec_keys(src, "pei");
    let pkeys: Vec<&str> = ptrs.iter().map(|g| g.0.as_str()).collect();
    assert_eq!(pkeys, ["pei<&F{1e-1}>()", "pei<&F{1.0000000000000002e-1}>()"]);

    // Extended floating types, subnormals, long double precision, and
    // non-`auto` floating NTTP parameters stay distinct too.
    let ext_src = "template <auto V> void ex() {}\n\
                   template <float V> void fv() {}\n\
                   template <double V> void dv() {}\n\
                   template void ex<1.0L>();\n\
                   template void ex<1.0000000000000000002L>();\n\
                   template void ex<(_Float32)1.0>();\n\
                   template void ex<(_Float64)1.0>();\n\
                   template void ex<(_Float128)1.0>();\n\
                   template void ex<(_Float32x)1.0>();\n\
                   template void ex<(_Float64x)1.0>();\n\
                   template void ex<__builtin_bit_cast(double, 1ULL)>();\n\
                   template void ex<__builtin_bit_cast(float, 1U)>();\n\
                   template void fv<1.0f>();\n\
                   template void fv<1.0000001f>();\n\
                   template void dv<1.0>();\n\
                   template void dv<1.0000000000000002>();\n";
    let ex_got = fn_spec_keys(ext_src, "ex");
    let ex_keys: Vec<&str> = ex_got.iter().map(|g| g.0.as_str()).collect();
    assert_eq!(
        ex_keys,
        [
            "ex<1e0L>()",
            "ex<1.0000000000000000002e0L>()",
            "ex<1e0f32>()",
            "ex<1e0f64>()",
            "ex<1e0f128>()",
            "ex<1e0f32x>()",
            "ex<1e0f64x>()",
            "ex<5e-324>()",
            "ex<1e-45f>()",
        ]
    );
    let fv_got = fn_spec_keys(ext_src, "fv");
    let fv_keys: Vec<&str> = fv_got.iter().map(|g| g.0.as_str()).collect();
    assert_eq!(fv_keys, ["fv<1e0f>()", "fv<1.0000001e0f>()"]);
    let dv_got = fn_spec_keys(ext_src, "dv");
    let dv_keys: Vec<&str> = dv_got.iter().map(|g| g.0.as_str()).collect();
    assert_eq!(dv_keys, ["dv<1e0>()", "dv<1.0000000000000002e0>()"]);
}

/// WP-3883: `x86_64` x87 80-bit `long double` encodings canonicalize like LLVM
/// `APFloat` and print losslessly without collisions (runs on both aarch64 and
/// `x86_64` hosts because `fn_spec_keys` targets `Arch::X86_64`).
#[test]
fn x87_long_double_nttp_keys_canonicalize_and_stay_distinct() {
    let x87_src = "\
        struct B { unsigned long long lo; unsigned short hi; unsigned short pad[3]; };\n\
        template <auto V> struct S {};\n\
        template <auto V> void ld() {}\n\
        constexpr long double canon = __builtin_bit_cast(long double, B{0x8000000000000000ull, 0x0001, {}});\n\
        constexpr long double pden  = __builtin_bit_cast(long double, B{0x8000000000000000ull, 0x0000, {}});\n\
        constexpr long double half  = __builtin_bit_cast(long double, B{0x8000000000000000ull, 0x3ffe, {}});\n\
        constexpr long double unn   = __builtin_bit_cast(long double, B{0x4000000000000000ull, 0x3fff, {}});\n\
        constexpr long double pqnan = __builtin_bit_cast(long double, B{0x4000000000000000ull, 0x7fff, {}});\n\
        constexpr long double uzero = __builtin_bit_cast(long double, B{0x0000000000000000ull, 0x3fff, {}});\n\
        constexpr long double pinf  = __builtin_bit_cast(long double, B{0x0000000000000000ull, 0x7fff, {}});\n\
        constexpr long double inf   = __builtin_bit_cast(long double, B{0x8000000000000000ull, 0x7fff, {}});\n\
        constexpr long double pnan  = __builtin_bit_cast(long double, B{0x0000000000000001ull, 0x7fff, {}});\n\
        constexpr long double qnan  = __builtin_bit_cast(long double, B{0xc000000000000000ull, 0x7fff, {}});\n\
        constexpr long double snan  = __builtin_bit_cast(long double, B{0x8000000000000001ull, 0x7fff, {}});\n\
        static_assert(__is_same(S<canon>, S<pden>));\n\
        static_assert(!__is_same(S<unn>, S<half>));\n\
        static_assert(__is_same(S<unn>, S<pqnan>));\n\
        static_assert(__is_same(S<uzero>, S<pinf>));\n\
        static_assert(!__is_same(S<pinf>, S<inf>));\n\
        static_assert(!__is_same(S<pqnan>, S<qnan>));\n\
        static_assert(!__is_same(S<pnan>, S<snan>));\n\
        template void ld<canon>();\n\
        template void ld<half>();\n\
        template void ld<unn>();\n\
        template void ld<pinf>();\n\
        template void ld<inf>();\n\
        template void ld<pnan>();\n\
        template void ld<qnan>();\n\
        template void ld<snan>();\n";
    let ld_got = fn_spec_keys(x87_src, "ld");
    let ld_keys: Vec<&str> = ld_got.iter().map(|g| g.0.as_str()).collect();
    assert_eq!(
        ld_keys,
        [
            "ld<3.3621031431120935063e-4932L>()",
            "ld<5e-1L>()",
            "ld<(long double)nan(raw:0x4000000000000000)>()",
            "ld<(long double)nan(raw:0x0)>()",
            "ld<(long double)inf>()",
            "ld<(long double)nan(raw:0x1)>()",
            "ld<(long double)nan>()",
            "ld<(long double)snan(0x1)>()",
        ]
    );
    for (i, k) in ld_keys.iter().enumerate() {
        assert!(!ld_keys[..i].contains(k), "duplicate x87 key: {k}");
    }
}

/// WP-3884: union values whose active member is an anonymous struct or union
/// print `.<anon N> = ...` (0-based field index) rather than `. = ...`, while
/// named active members stay `.name = ...`.
#[test]
fn union_anon_member_nttp_keys_are_distinct() {
    let src = "union U {\n\
                 struct { int x; int y; };\n\
                 struct { int p; int q; };\n\
                 struct { int r; int s; };\n\
                 int named;\n\
               };\n\
               union U2 {\n\
                 union {\n\
                   struct { int a; };\n\
                   struct { int b; };\n\
                 };\n\
                 int z;\n\
               };\n\
               #define TWO_ANONS struct { int x; }; struct { int y; };\n\
               union Um { TWO_ANONS };\n\
               template <auto V> void ei() {}\n\
               template void ei<U{.x=1}>();\n\
               template void ei<U{.p=1}>();\n\
               template void ei<U{.r=1}>();\n\
               template void ei<U{.named=1}>();\n\
               template void ei<U2{.a=1}>();\n\
               template void ei<U2{.b=1}>();\n\
               template void ei<U2{.z=1}>();\n\
               template void ei<Um{.x=1}>();\n\
               template void ei<Um{.y=1}>();\n";
    let got = fn_spec_keys(src, "ei");
    let keys: Vec<&str> = got.iter().map(|g| g.0.as_str()).collect();
    assert_eq!(
        keys,
        [
            "ei<U{.<anon 0> = {1, 0}}>()",
            "ei<U{.<anon 1> = {1, 0}}>()",
            "ei<U{.<anon 2> = {1, 0}}>()",
            "ei<U{.named = 1}>()",
            "ei<U2{.<anon 0> = {.<anon 0> = {1}}}>()",
            "ei<U2{.<anon 0> = {.<anon 1> = {1}}}>()",
            "ei<U2{.z = 1}>()",
            "ei<Um{.<anon 0> = {1}}>()",
            "ei<Um{.<anon 1> = {1}}>()",
        ]
    );
}

/// WP-3881: `AstNames::write_component` is a public API writing only a
/// declaration's own component (no enclosing scope qualifiers, no template
/// argument lists, no function parameters, no source locations or ordinals).
#[test]
fn write_component_covers_decl_kinds() {
    const SRC: &str = "namespace ns {\n\
                         namespace { struct InAnonNs {}; }\n\
                         struct Outer {\n\
                           struct Inner {};\n\
                           Outer();\n\
                           ~Outer();\n\
                           int operator+(int) const;\n\
                           operator int() const;\n\
                         };\n\
                         template <class T> struct Box {};\n\
                         Box<int> b;\n\
                         template <class T> void f(T) {}\n\
                         template void f<int>(int);\n\
                         typedef struct { int a; } TdAnon;\n\
                         struct { int u; } unnamed_s;\n\
                         enum NamedE { e0 };\n\
                         enum { ae0 } unnamed_e;\n\
                         int operator\"\"_km(unsigned long long);\n\
                         void g(int) { auto lam = [] {}; (void)lam; }\n\
                       }\n";
    let interner = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", SRC.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let ast = parse_file(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &ParseOptions::default(),
    );
    assert!(sink.take().is_empty(), "unexpected diagnostics");

    let names = AstNames::with_sources(&ast, &sm);
    let names_local = AstNames { local_scopes: true, ..names };
    let names_lam = AstNames { closure_as_lambda: true, ..names };
    let comp = |n: &AstNames<'_>, d: kiln_ast::DeclId| {
        let mut s = String::new();
        n.write_component(d, &mut s);
        s
    };
    let find = |kind: DeclKind, pred: &dyn Fn(kiln_ast::DeclId) -> bool| {
        ast.decls
            .ids()
            .find(|&d| ast.decls.get(d).kind() == kind && pred(d))
            .expect("expected declaration")
    };
    let sp = |d| ast.names.simple_spelling(ast.decls.get(d).name(), &interner);

    let outer = find(DeclKind::CXXRecord, &|d| sp(d).as_deref() == Some("Outer"));
    let unnamed_s = find(DeclKind::CXXRecord, &|d| {
        names.is_unnamed(d)
            && ast.decls.typedef_for_anon(d).is_none()
            && ast.closure_lambda(d).is_none()
    });
    let lambda = find(DeclKind::CXXRecord, &|d| ast.closure_lambda(d).is_some());
    let cases = [
        (find(DeclKind::Namespace, &|d| sp(d).as_deref() == Some("ns")), "ns"),
        (find(DeclKind::Namespace, &|d| names.is_unnamed(d)), "(anonymous namespace)"),
        (find(DeclKind::CXXRecord, &|d| sp(d).as_deref() == Some("Inner")), "Inner"),
        (find(DeclKind::CXXConstructor, &|d| ast.decls.get(d).ctx() == Some(outer)), "Outer"),
        (find(DeclKind::CXXDestructor, &|d| ast.decls.get(d).ctx() == Some(outer)), "~Outer"),
        (find(DeclKind::CXXMethod, &|d| comp(&names, d) == "operator+"), "operator+"),
        (find(DeclKind::CXXConversion, &|d| ast.decls.get(d).ctx() == Some(outer)), "operator int"),
        (find(DeclKind::Function, &|d| comp(&names, d) == "operator\"\"_km"), "operator\"\"_km"),
        (
            find(DeclKind::CXXRecord, &|d| {
                ast.spec_info(d).is_some() && sp(d).as_deref() == Some("Box")
            }),
            "Box",
        ),
        (
            find(DeclKind::Function, &|d| {
                ast.spec_info(d).is_some() && sp(d).as_deref() == Some("f")
            }),
            "f",
        ),
        (find(DeclKind::CXXRecord, &|d| ast.decls.typedef_for_anon(d).is_some()), "TdAnon"),
        (unnamed_s, "(anonymous struct)"),
        (lambda, "(anonymous class)"),
        (find(DeclKind::Enum, &|d| sp(d).as_deref() == Some("NamedE")), "NamedE"),
        (find(DeclKind::Enum, &|d| names.is_unnamed(d)), "(anonymous enum)"),
        (find(DeclKind::ParmVar, &|d| names.is_unnamed(d)), ""),
    ];
    for (d, want) in cases {
        assert_eq!(comp(&names, d), want);
    }
    assert_eq!(comp(&names_local, unnamed_s), "(unnamed struct)");
    assert_eq!(comp(&names_lam, lambda), "(lambda)");
}

/// WP-5008: `AstNames::for_keys` (`decl_key` / `type_key`) prints qualified
/// dependent names in function signatures and nested namespaces once, without
/// repeating namespace prefixes or adding a scope to template parameters.
#[test]
fn wp5008_key_printer_does_not_double_qualifiers_or_scope_template_parms() {
    let src = "\
namespace lib {
  namespace inner {
    template <class T> T &&declval();
    template <class T> struct is_void { static constexpr bool value = false; };
  }
  template <bool B, class T = void> struct enable_if {};
  template <class T> struct enable_if<true, T> { using type = T; };
  template <class C>
  int f(C &&, typename enable_if<lib::inner::is_void<decltype(lib::inner::declval<C>())>::value>::type * = nullptr) {
    return 1;
  }
}
";
    let interner = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("wp5008_keys.cpp", src.to_owned()).expect("loc");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let ast = parse_file(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &ParseOptions::default(),
    );
    assert!(sink.take().is_empty(), "unexpected diagnostics");

    let f_decl = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Function
                && ast.names.simple_spelling(ast.decls.get(d).name(), &interner).as_deref()
                    == Some("f")
        })
        .expect("f pattern");
    let key_names = AstNames::for_keys(&ast, &sm);
    let dk = key_names.decl_key(f_decl);
    assert!(
        dk.contains("lib::enable_if<lib::inner::is_void<decltype(lib::inner::declval<type-parameter-0-0>())>::value, void>::type *"),
        "unexpected decl_key: {dk}"
    );
    assert!(!dk.contains("lib::lib::"), "doubled namespace in decl_key: {dk}");
    assert!(!dk.contains("inner::inner::"), "doubled nested namespace in decl_key: {dk}");
    assert!(!dk.contains("(enclosing function)"), "leaked synthetic scope in decl_key: {dk}");
}

/// WP-5676: a copy of a requires-expression that waits for its levels is
/// spelled as its pattern; the key adds the levels, so two types that
/// differ in them alone have two keys. An argument the pattern does not
/// name is not part of the type.
#[test]
fn keys_of_requires_expression_copies_hold_the_known_levels() {
    let got = keys(
        "\
namespace n { struct Y { char c[1]; }; struct Z { char c[2]; }; }
template <bool B> struct V {};
template <class O, class P> struct M {
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
  template <class Q> struct N {
    template <class T> using A = V<requires { requires sizeof(T) == 2; requires sizeof(Q) == 1; }>;
  };
};
template <class T> void f() {
  typename M<n::Y, n::Y>::template A<T> *v0;
  typename M<n::Z, n::Y>::template A<T> *v1;
  typename M<n::Y, n::Z>::template A<T> *v2;
  typename M<n::Y, n::Y>::template N<n::Y>::template A<T> *v3;
  typename M<n::Y, n::Y>::template N<n::Z>::template A<T> *v4;
}
",
    );
    let k: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
    assert!(k[0].contains("} [levels <n::Y>, <type-parameter-0-0>]>"), "{k:?}");
    assert!(k[1].contains("} [levels <n::Z>, <type-parameter-0-0>]>"), "{k:?}");
    assert_eq!(k[2], k[0]);
    assert!(k[3].contains("} [levels <>, <n::Y>, <type-parameter-0-0>]>"), "{k:?}");
    assert!(k[4].contains("} [levels <>, <n::Z>, <type-parameter-0-0>]>"), "{k:?}");
    assert!(got.iter().all(|(_, diagnostic)| !diagnostic.contains("levels")), "{got:?}");
}
