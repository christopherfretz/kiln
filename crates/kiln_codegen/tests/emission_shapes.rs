//! The emission query's answers on the test shapes of spec/abi.md
//! "Emission query" (WP-3867), each next to the symbols code generation
//! emits for it. The symbols are the ones `clang++-19 -c` gives the same
//! source at `-O0` (`nm`: `U` undefined, `W` weak definition), which the
//! corpus `ir` tests of the same shapes compare in full
//! (`tests/conformance/{temp.explicit,class.dtor,class.virtual,dcl.inline}/emission-*`).

use std::sync::Arc;

use kiln_abi::emission::{
    Always, Elsewhere, Emission, EmissionOpts, EmissionQuery, NoSymbol, OnUse, Unknown,
};
use kiln_abi::mangle::{self, AnonIds, Structor};
use kiln_abi::{Arch, Target};
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::{Ast, DeclId};
use kiln_codegen::{CodegenOptions, emit_with_debug};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_llvm::{Linkage, Module};
use kiln_parse::{ConstexprLimits, ParseOptions, ParsedTu, parse_tu};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// How the module has a symbol (`nm`'s letter: `U`, `W`, `T`), or `-`
/// when the module does not name it.
fn nm(m: &Module, name: &str) -> char {
    let text = m.to_text();
    let named = text.matches(&format!("@{name}(")).count()
        + text.matches(&format!("@{name},")).count()
        + text.matches(&format!("@{name} ")).count();
    if let Some(f) = m.get_function(name) {
        let f = m.func(f);
        if f.is_declaration() || f.linkage == Linkage::AvailableExternally {
            return if named >= 2 { 'U' } else { '-' };
        }
        return match f.linkage {
            Linkage::External => 'T',
            Linkage::Internal | Linkage::Private => 't',
            _ => 'W',
        };
    }
    if let Some(g) = m.get_global(name) {
        let g = m.global(g);
        if g.initializer().is_none() || g.linkage == Linkage::AvailableExternally {
            return 'U';
        }
        return if g.linkage == Linkage::External { 'D' } else { 'V' };
    }
    '-'
}

struct Unit {
    tu: ParsedTu,
    module: Module,
    o: EmissionOpts,
}

fn lower(src: &str, c: Option<kiln_lex::CStd>) -> Unit {
    let sm = SourceManager::new();
    let file = sm.add_virtual(if c.is_some() { "t.c" } else { "t.cpp" }, src.to_owned()).unwrap();
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::AArch64);
    let mut tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        target.clone(),
        &ParseOptions { c, ..ParseOptions::default() },
        ConstexprLimits::default(),
    );
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(errors.is_empty(), "{errors:?}");
    let opts = CodegenOptions {
        source_filename: "t.cpp".to_owned(),
        exceptions: true,
        ident: "kiln".to_owned(),
        c,
        ..CodegenOptions::default()
    };
    let (m, _) = emit_with_debug(&mut tu.ast, &mut tu.oven, &target, &opts, Some(&sm));
    let module = m.expect("codegen");
    Unit { tu, module, o: EmissionOpts { c: c.is_some(), ..EmissionOpts::default() } }
}

/// The function or class (by its vtable `_ZTV...`) whose symbol is
/// `sym`.
fn entity(ast: &Ast, sym: &str) -> DeclId {
    let mut anon = AnonIds::default();
    for d in ast.decls.ids() {
        if ast.first(d) != d {
            continue;
        }
        let kind = ast.decls.get(d).kind();
        let names: Vec<String> = match kind {
            DeclKind::CXXConstructor => [Structor::Complete, Structor::Base]
                .into_iter()
                .map(|v| mangle::mangle_structor(ast, &mut anon, d, v))
                .collect(),
            DeclKind::CXXDestructor => [Structor::Complete, Structor::Base, Structor::Deleting]
                .into_iter()
                .map(|v| mangle::mangle_structor(ast, &mut anon, d, v))
                .collect(),
            k if k.is_function()
                && !matches!(
                    ast.fn_emission(d, EmissionOpts::default()),
                    Emission::NoSymbol(NoSymbol::Dependent | NoSymbol::Incomplete)
                ) =>
            {
                vec![mangle::mangle_decl(ast, &mut anon, d)]
            }
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
                if ast.definition(d).is_some()
                    && !matches!(
                        ast.vtable_emission(d, EmissionOpts::default()),
                        Emission::NoSymbol(_) | Emission::Unknown(_)
                    ) =>
            {
                vec![mangle::mangle_class_special(ast, &mut anon, "_ZTV", d)]
            }
            _ => continue,
        };
        if names.iter().any(|n| n == sym) {
            return d;
        }
    }
    panic!("no entity has symbol {sym}");
}

/// Checks the answer for `sym` and its `nm` letter in the module.
fn check(u: &Unit, sym: &str, want: Emission, letter: char) {
    let ast = &u.tu.ast;
    let d = entity(ast, sym);
    let got =
        if sym.starts_with("_ZTV") { ast.vtable_emission(d, u.o) } else { ast.fn_emission(d, u.o) };
    assert_eq!(got, want, "{sym}");
    assert_eq!(nm(&u.module, sym), letter, "{sym} in the module");
}

fn used(u: &Unit, sym: &str) -> bool {
    let ast = &u.tu.ast;
    ast.decls.get(ast.first(entity(ast, sym))).has(DeclFlags::USED)
}

const EID: Emission = Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration);
const NOT_USER_PROVIDED: Emission = Emission::OnUse(OnUse::NotUserProvided);

/// [temp.explicit]/12-14: `extern template struct TM<int>` with a base
/// whose destructor is virtual: the vtable is external, `h` is defined
/// elsewhere, the implicitly declared (virtual) destructor and
/// constructor are inline and defined here. clang 19: `U _ZTV2TMIiE`,
/// `U _ZN2TMIiE1hEv`, `W _ZN2TMIiED2Ev`, `W _ZN2TMIiEC2Ev`.
#[test]
fn extern_template_implicit_virtual_dtor() {
    let u = lower(
        "struct Base { virtual ~Base(); };
         template <class T> struct TM : Base { void h(); };
         extern template struct TM<int>;
         void use() { TM<int> t; t.h(); }",
        None,
    );
    check(&u, "_ZTV2TMIiE", EID, 'U');
    check(&u, "_ZN2TMIiE1hEv", EID, 'U');
    check(&u, "_ZN2TMIiED2Ev", NOT_USER_PROVIDED, 'W');
    check(&u, "_ZN2TMIiEC2Ev", NOT_USER_PROVIDED, 'W');
    check(&u, "_ZN4BaseD2Ev", Emission::Elsewhere(Elsewhere::NoDefinition), 'U');
    check(&u, "_Z3usev", Emission::Always(Always::Strong), 'T');
}

/// The same with `virtual ~TM() = default` ([dcl.fct.def.default]/5).
/// clang 19: `U _ZTV2TMIiE`, `W _ZN2TMIiED2Ev`.
#[test]
fn extern_template_defaulted_virtual_dtor() {
    let u = lower(
        "struct Base { virtual ~Base(); };
         template <class T> struct TM : Base { virtual ~TM() = default; void h(); };
         extern template struct TM<int>;
         void use() { TM<int> t; t.h(); }",
        None,
    );
    check(&u, "_ZTV2TMIiE", EID, 'U');
    check(&u, "_ZN2TMIiED2Ev", NOT_USER_PROVIDED, 'W');
    check(&u, "_ZN2TMIiE1hEv", EID, 'U');
}

/// `struct S { S() = default; };` under `extern template`. clang 19:
/// `W _ZN1SIiEC2Ev`, `U _ZN1SIiE1fEv`.
#[test]
fn extern_template_defaulted_ctor() {
    let u = lower(
        "struct M { M(); };
         template <class T> struct S { S() = default; M m; void f(); };
         extern template struct S<int>;
         void use() { S<int> s; s.f(); }",
        None,
    );
    check(&u, "_ZN1SIiEC2Ev", NOT_USER_PROVIDED, 'W');
    check(&u, "_ZN1SIiE1fEv", EID, 'U');
}

/// A pure virtual destructor `B::~B() = 0`: `D`'s destructor invokes it
/// (clang 19: `U _ZN1BD2Ev`); it is USED ([basic.def.odr]/10, the USED
/// contract), and `B` has no vtable here.
#[test]
fn pure_virtual_dtor() {
    let u = lower(
        "struct B { virtual ~B() = 0; };
         struct D : B { ~D(); };
         D::~D() {}",
        None,
    );
    check(&u, "_ZN1BD2Ev", Emission::Elsewhere(Elsewhere::PureNoBody), 'U');
    assert!(used(&u, "_ZN1BD2Ev"), "an invoked pure virtual destructor is USED");
    check(&u, "_ZN1DD2Ev", Emission::Always(Always::Strong), 'T');
    check(&u, "_ZTV1D", Emission::Always(Always::Strong), 'D');
    check(&u, "_ZTV1B", Emission::OnUse(OnUse::Inline), '-');
}

/// A pure `f()` called qualified as `B::f()` is USED and referenced
/// (clang 19: `U _ZN1B1fEv`); a virtual call alone neither.
#[test]
fn pure_virtual_qualified_call() {
    let u = lower(
        "struct B { virtual void f() = 0; };
         struct D : B { void f() override; };
         void D::f() { B::f(); }",
        None,
    );
    check(&u, "_ZN1B1fEv", Emission::Elsewhere(Elsewhere::PureNoBody), 'U');
    assert!(used(&u, "_ZN1B1fEv"), "a pure virtual function named by a qualified-id is USED");
    let u = lower(
        "struct B { virtual void f() = 0; };
         void g(B* b) { b->f(); }",
        None,
    );
    check(&u, "_ZN1B1fEv", Emission::Elsewhere(Elsewhere::PureNoBody), '-');
    assert!(!used(&u, "_ZN1B1fEv"), "a virtual call does not make a pure function USED");
    assert!(!u.tu.ast.vtable_names(entity(&u.tu.ast, "_ZN1B1fEv")));
}

/// GNU `extern inline` with `gnu_inline`: the library defines it
/// (clang 19 at -O0: `U _Z2gii`).
#[test]
fn gnu_inline_extern_inline() {
    let u = lower(
        "extern inline __attribute__((gnu_inline)) int gi(int x) { return x + 1; }
         int use(int y) { return gi(y); }",
        None,
    );
    check(&u, "_Z2gii", Emission::Elsewhere(Elsewhere::GnuInline), 'U');
}

/// C99 6.7.4/7: an inline definition without an `extern` declaration is
/// not an external definition (clang 19: `U f`).
#[test]
fn c_inline_definition() {
    let u = lower(
        "inline int f(void) { return 1; }
         int use(void) { return f(); }",
        Some(kiln_lex::CStd::C17),
    );
    check(&u, "f", Emission::Elsewhere(Elsewhere::CInlineDefinition), 'U');
    check(&u, "use", Emission::Always(Always::Strong), 'T');
}

/// W-5: unit a implicitly instantiates `TM<int>::h` (clang 19: `W`);
/// unit b declares `extern template struct TM<int>` and calls `h`
/// (clang 19: `U`), whose definition [temp.explicit]/14 requires from
/// an explicit instantiation definition elsewhere, not from a's copy.
#[test]
fn w5_implicit_then_extern() {
    let tm = "template <class T> struct TM { int h() { return 1; } };";
    let a = lower(&format!("{tm} int a() {{ TM<int> t; return t.h(); }}"), None);
    let b = lower(
        &format!("{tm} extern template struct TM<int>; int b() {{ TM<int> t; return t.h(); }}"),
        None,
    );
    check(&a, "_ZN2TMIiE1hEv", Emission::OnUse(OnUse::ImplicitInstantiation), 'W');
    check(&b, "_ZN2TMIiE1hEv", EID, 'U');
}

/// [expr.prim.lambda.closure]/8-11: the conversion to function pointer
/// and the static invoker have no body in the AST, code generation
/// synthesizes them, inline as the call operator. clang 19:
/// `W _ZZ1fvENKUliE_cvPFiiEEv`, `W _ZZ1fvENUliE_8__invokeEi`, and the
/// same for the closure in `g<int>`. The pack expansion in `h` probes
/// its pattern once: the closure that probe began and threw away has no
/// symbol, the one per element has (`W _ZZ1hIJilEEivENKUlvE_clEv`,
/// `W _ZZ1hIJilEEivENKUlvE0_clEv`).
#[test]
fn closure_thunks_and_probe_closures() {
    let u = lower(
        "inline int f() { int (*p)(int) = [](int x) { return x + 1; }; return p(1); }
         template <class T> int g() { T (*p)() = [] { return T(2); }; return p(); }
         template <class... A> int h() { return (0 + ... + [] { return (int)sizeof(A); }()); }
         int use() { return f() + g<int>() + h<int, long>(); }",
        None,
    );
    let inline = Emission::OnUse(OnUse::Inline);
    check(&u, "_ZZ1fvENKUliE_clEi", inline, 'W');
    check(&u, "_ZZ1fvENKUliE_cvPFiiEEv", inline, 'W');
    check(&u, "_ZZ1fvENUliE_8__invokeEi", inline, 'W');
    // A closure member in an instantiation is inline, not itself an
    // instantiation (no template link of its own).
    check(&u, "_ZZ1gIiEivENKUlvE_cvPFivEEv", inline, 'W');
    check(&u, "_ZZ1gIiEivENUlvE_8__invokeEv", inline, 'W');
    check(&u, "_ZZ1hIJilEEivENKUlvE_clEv", inline, 'W');
    check(&u, "_ZZ1hIJilEEivENKUlvE0_clEv", inline, 'W');
    let ast = &u.tu.ast;
    let abandoned = ast
        .decls
        .ids()
        .filter(|&d| ast.fn_emission(d, u.o) == Emission::NoSymbol(NoSymbol::Incomplete))
        .count();
    assert!(abandoned > 0, "the probe's closure members");
}

/// An unused member of an implicit instantiation answers `OnUse` when
/// its pattern is defined here and `Elsewhere(NoDefinition)` when not,
/// never `Unknown`; deleted and immediate functions have no symbol.
#[test]
fn unused_instantiation_members_and_no_symbol() {
    let u = lower(
        "template <class T> struct X { void d() {} void n(); };
         void use() { X<int> x; (void)x; }
         void del() = delete;
         consteval int ce() { return 1; }
         int k = ce();",
        None,
    );
    let ast = &u.tu.ast;
    let o = u.o;
    let mut members = 0;
    for d in ast.decls.ids() {
        if !ast.decls.get(d).kind().is_function() || ast.first(d) != d {
            continue;
        }
        let name = mangle::decl_name(ast, d);
        let a = ast.fn_emission(d, o);
        assert!(!matches!(a, Emission::Unknown(_)), "{name}: {a:?}");
        let in_x_int = ast.decls.get(d).ctx().is_some_and(|c| ast.spec_info(c).is_some());
        match (name.as_str(), in_x_int) {
            ("d", true) => {
                members += 1;
                assert_eq!(a, Emission::OnUse(OnUse::ImplicitInstantiation));
            }
            ("n", true) => {
                members += 1;
                assert_eq!(a, Emission::Elsewhere(Elsewhere::NoDefinition));
            }
            ("d" | "n", false) => assert_eq!(a, Emission::NoSymbol(NoSymbol::Dependent)),
            ("del", _) => assert_eq!(a, Emission::NoSymbol(NoSymbol::Deleted)),
            ("ce", _) => assert_eq!(a, Emission::NoSymbol(NoSymbol::Immediate)),
            _ => {}
        }
    }
    assert_eq!(members, 2);
    assert_ne!(Emission::Unknown(Unknown::Invalid), Emission::Unknown(Unknown::Module));
}

/// The answers for the functions named `name`, in declaration order.
fn answers(u: &Unit, name: &str) -> Vec<Emission> {
    let ast = &u.tu.ast;
    ast.decls
        .ids()
        .filter(|&d| ast.first(d) == d && ast.decls.get(d).kind().is_function())
        .filter(|&d| mangle::decl_name(ast, d) == name)
        .map(|d| ast.fn_emission(d, u.o))
        .collect()
}

/// [basic.link]/6: a block-scope declaration in a template redeclares the
/// function of the enclosing namespace. One dependent redeclaration, before
/// or after the definition, does not make that function dependent (WP-5913).
#[test]
fn a_function_redeclared_in_a_template_keeps_its_answer() {
    const PLACES: [&str; 5] = [
        "template <class T> int t() { int h(); return h(); }",
        "template <class T> int t() { int h(); return h(); } int go() { return t<int>(); }",
        "template <class T> struct A { int m() { int h(); return h(); } };",
        "int go() { auto l = [](auto) { int h(); return h(); }; return l(1); }",
        "template <class T> int t() {
           if constexpr (sizeof(T) == 999) { int h(); return h(); }
           return 0;
         } int go() { return t<int>(); }",
    ];
    for place in PLACES {
        for (decl, def, want, letter) in [
            ("int h();", "int h() { return 1; }", Emission::Always(Always::Strong), 'T'),
            (
                "inline int h();",
                "inline int h() { return 1; } int k() { return h(); }",
                Emission::OnUse(OnUse::Inline),
                'W',
            ),
            (
                "static int h();",
                "static int h() { return 1; } int k() { return h(); }",
                Emission::OnUse(OnUse::Internal),
                't',
            ),
            (
                "int h();",
                "int k() { return h(); }",
                Emission::Elsewhere(Elsewhere::NoDefinition),
                'U',
            ),
        ] {
            let internal = decl.starts_with("static");
            // An instantiation of a block-scope declaration of a `static`
            // function is refused today, and so is one declared after it.
            if internal && place.contains("go()") {
                continue;
            }
            let sym = if internal { "_ZL1hv" } else { "_Z1hv" };
            for src in [format!("{decl}\n{place}\n{def}"), format!("{decl}\n{def}\n{place}")] {
                let u = lower(&src, None);
                assert_eq!(answers(&u, "h"), [want], "{src}");
                check(&u, sym, want, letter);
            }
        }
    }
}

/// A qualified friend declaration in a class template redeclares its
/// target: a member, constructor or conversion function of another class or
/// a function of a namespace. The target keeps its answer (WP-5913).
#[test]
fn the_target_of_a_qualified_friend_of_a_template_keeps_its_answer() {
    const STRONG: (Emission, char) = (Emission::Always(Always::Strong), 'T');
    const INLINE: (Emission, char) = (Emission::OnUse(OnUse::Inline), 'W');
    const NONE: (Emission, char) = (Emission::Elsewhere(Elsewhere::NoDefinition), 'U');
    for (decl, friend, def, sym, (want, letter)) in [
        ("struct M { int m(); };", "int M::m()", "int M::m() { return 1; }", "_ZN1M1mEv", STRONG),
        (
            "struct M { int m(); };",
            "int M::m()",
            "inline int M::m() { return 1; } int k() { return M().m(); }",
            "_ZN1M1mEv",
            INLINE,
        ),
        ("struct M { int m(); };", "int M::m()", "int k() { return M().m(); }", "_ZN1M1mEv", NONE),
        ("struct M { M(); };", "M::M()", "M::M() {}", "_ZN1MC2Ev", STRONG),
        (
            "struct M { operator int(); };",
            "M::operator int()",
            "M::operator int() { return 1; }",
            "_ZN1McviEv",
            STRONG,
        ),
        ("namespace n { int h(); }", "int n::h()", "int n::h() { return 1; }", "_ZN1n1hEv", STRONG),
        ("int h();", "int ::h()", "int h() { return 1; }", "_Z1hv", STRONG),
    ] {
        for used in ["", "A<int> a;"] {
            let place = format!("template <class T> struct A {{ friend {friend}; }}; {used}");
            for src in [format!("{decl}\n{place}\n{def}"), format!("{decl}\n{def}\n{place}")] {
                let u = lower(&src, None);
                check(&u, sym, want, letter);
            }
        }
    }
}

/// What the rule must keep out: a friend DEFINED in a class template that
/// is never instantiated (its context is the namespace, so only its own
/// declaration is dependent), and an overload whose dependent signature is
/// another function than the one of the same name at namespace scope.
#[test]
fn dependent_functions_of_a_template_have_no_symbol() {
    const DEPENDENT: Emission = Emission::NoSymbol(NoSymbol::Dependent);
    const STRONG: Emission = Emission::Always(Always::Strong);
    let u = lower("template <class T> struct A { friend int f(A *) { return 1; } };", None);
    assert_eq!(answers(&u, "f"), [DEPENDENT]);
    let u = lower("template <class T> struct A { friend int f(); };", None);
    assert_eq!(answers(&u, "f"), [DEPENDENT]);
    for tail in ["", " int go() { return t<long>(); }"] {
        let u = lower(
            &format!(
                "int h();
                 template <class T> int t() {{ int h(T); return h(T()); }}
                 int h() {{ return 1; }}{tail}"
            ),
            None,
        );
        let got = answers(&u, "h");
        assert_eq!(got[..2], [STRONG, DEPENDENT], "{tail}");
        if !tail.is_empty() {
            assert_eq!(got[2..], [Emission::Elsewhere(Elsewhere::NoDefinition)]);
            assert_eq!(nm(&u.module, "_Z1hl"), 'U');
        }
        assert_eq!(nm(&u.module, "_Z1hv"), 'T');
    }
}

/// The linkage of function `name` in the module.
fn linkage(m: &Module, name: &str) -> Linkage {
    m.func(m.get_function(name).unwrap_or_else(|| panic!("no function {name}"))).linkage
}

/// GNU `used`, `constructor` and `destructor` keep a definition the unit
/// does not use (`Always(Retained)`, with its definition's linkage);
/// `retain` alone does not. GNU `weak` gives `weak` (`Always(Weak)`, or
/// `OnUse` with `weak` linkage when inline). A member defaulted on its
/// first declaration is not instantiated by an explicit instantiation
/// definition: `linkonce_odr` where used, as an out-of-line `= default`
/// is not. Symbols as clang 19 (`nm`, and its IR's linkage).
#[test]
fn retained_weak_and_defaulted_under_explicit_instantiation() {
    const RETAINED: Emission = Emission::Always(Always::Retained);
    let u = lower(
        "template <class T> struct U { [[gnu::used]] int f() { return 1; } int g() { return 2; } };
         U<int> u;
         [[gnu::used]] inline int ui() { return 3; }
         [[gnu::used]] static int st() { return 4; }
         __attribute__((constructor)) static void c() {}
         __attribute__((destructor)) inline void dd() {}
         [[gnu::retain]] static int rt() { return 5; }
         [[gnu::retain, gnu::used]] static int rtu() { return 5; }
         __attribute__((weak)) inline int wi() { return 6; }
         __attribute__((weak)) inline int wu() { return 6; }
         int usewu() { return wu(); }
         __attribute__((weak)) int ws() { return 7; }
         template <class T> struct E { E() = default; E(const E &) = default;
                                       virtual ~E() = default; void m() {} };
         template struct E<int>;
         void use() { E<int> e; E<int> e2(e); }
         template <class T> struct G { G(); ~G(); };
         template <class T> G<T>::G() = default;
         template <class T> G<T>::~G() = default;
         template struct G<int>;",
        None,
    );
    let m = &u.module;
    for (sym, letter, l) in [
        ("_ZN1UIiE1fEv", 'W', Linkage::LinkOnceOdr),
        ("_Z2uiv", 'W', Linkage::LinkOnceOdr),
        ("_ZL2stv", 't', Linkage::Internal),
        ("_ZL1cv", 't', Linkage::Internal),
        ("_Z2ddv", 'W', Linkage::LinkOnceOdr),
        ("_ZL3rtuv", 't', Linkage::Internal),
    ] {
        check(&u, sym, RETAINED, letter);
        assert_eq!(linkage(m, sym), l, "{sym}");
    }
    check(&u, "_ZN1UIiE1gEv", Emission::OnUse(OnUse::ImplicitInstantiation), '-');
    check(&u, "_ZL2rtv", Emission::OnUse(OnUse::Internal), '-');
    check(&u, "_Z2wiv", Emission::OnUse(OnUse::Inline), '-');
    check(&u, "_Z2wuv", Emission::OnUse(OnUse::Inline), 'W');
    assert_eq!(linkage(m, "_Z2wuv"), Linkage::Weak);
    check(&u, "_Z2wsv", Emission::Always(Always::Weak), 'W');
    assert_eq!(linkage(m, "_Z2wsv"), Linkage::Weak);
    for sym in ["_ZN1EIiEC2Ev", "_ZN1EIiEC2ERKS0_", "_ZN1EIiED2Ev", "_ZN1EIiED0Ev"] {
        check(&u, sym, NOT_USER_PROVIDED, 'W');
        assert_eq!(linkage(m, sym), Linkage::LinkOnceOdr, "{sym}");
    }
    for sym in ["_ZN1EIiE1mEv", "_ZN1GIiEC2Ev", "_ZN1GIiED2Ev"] {
        check(&u, sym, Emission::Always(Always::WeakOdr), 'W');
        assert_eq!(linkage(m, sym), Linkage::WeakOdr, "{sym}");
    }
}

/// The first body of b is a GNU extern inline definition. The later
/// definition supplies its symbol and its place in the constructor list.
#[test]
fn a_constructor_uses_the_emitted_definition_in_c() {
    use kiln_abi::emission::Emit;
    use kiln_abi::startup::ctor_dtor_functions;

    let unit = lower(
        "__attribute__((constructor)) void a(void) {}
         extern inline __attribute__((gnu_inline, constructor)) void b(void) {}
         __attribute__((constructor)) void y(void) {}
         inline __attribute__((gnu_inline)) void b(void) {}
         __attribute__((constructor)) void z(void) {}",
        Some(kiln_lex::CStd::C17),
    );
    let ast = &unit.tu.ast;
    let mut anon = AnonIds::default();
    let functions = ctor_dtor_functions(Emit::new(ast, unit.o));
    let answers: Vec<_> = functions
        .iter()
        .map(|f| (mangle::mangle_decl(ast, &mut anon, f.decl), f.at_definition))
        .collect();
    let expected = [("a", true), ("b", false), ("y", true), ("b", true), ("z", true)];
    assert_eq!(answers, expected.map(|(name, at)| (name.to_owned(), at)));
    let ir = unit.module.to_text();
    let list = ir.lines().find(|line| line.starts_with("@llvm.global_ctors")).unwrap();
    let names: Vec<_> = list
        .split("ptr @")
        .skip(1)
        .map(|s| s.split([',', ' ']).next().unwrap().trim_matches('"'))
        .collect();
    assert_eq!(names, ["a", "y", "b", "z"]);
}
