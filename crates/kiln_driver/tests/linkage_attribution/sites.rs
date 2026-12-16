//! WP-5336, spec/abi.md "Symbol dependencies". The entity key supports
//! reverse lookup even when the input cannot prove every written site.
use kiln_ast::names::DeclName;
use kiln_driver::linkage_names::{DependencySites, SiteCause, TuLinkage};
use kiln_driver::{decl_identity_key, front_end::FrontEnd};

use super::{attributed_linkage_names, compare, dependency, key, named_symbol, parse};

fn check(
    tu: &TuLinkage,
    symbol: &str,
    entity: &str,
    expected: &[u32],
    incomplete: Option<SiteCause>,
) {
    check_key(tu, symbol, key(tu, entity), expected, incomplete);
}

fn check_key(
    tu: &TuLinkage,
    symbol: &str,
    moved: &[u8],
    expected: &[u32],
    incomplete: Option<SiteCause>,
) {
    let dep = dependency(named_symbol(tu, symbol), moved);
    let mut got: Vec<_> = dep.occurrences.iter().map(|site| site.offset).collect();
    got.sort_unstable();
    assert_eq!(
        dep.sites,
        incomplete.map_or(DependencySites::Exact, DependencySites::Incomplete),
        "{symbol}"
    );
    assert_eq!(got, expected, "{symbol}");
    compare(tu, &[moved]);
}

fn namespace_key(fe: &FrontEnd<'_, '_>, name: &str) -> Box<[u8]> {
    let ast = fe.ast;
    let id = DeclName::ident(ast.symbols().get(name).unwrap());
    let ns = ast.lookup_local(ast.tu, id).single().unwrap();
    decl_identity_key(ast, fe.sm, ns, None).unwrap()
}

const CV: &str = "namespace a { struct S {}; }
struct X { template<class T> operator T(); };
template<class T> X::operator T() { return T{}; }
template<> X::operator a::S() { return {}; }
template X::operator a::S*();
";
const PTR: &str = "namespace a { struct S {}; struct R {}; }
struct X { template<class T> operator T*(); };
template<class T> X::operator T*() { return nullptr; }
template X::operator a::S*();
template<> X::operator a::R*() { return nullptr; }
";
const EXPLICIT: &str = "namespace a { struct S {}; }
struct X { explicit(sizeof(a::S) > 0) operator a::S(); };
X::operator a::S() { return {}; }
";
const RESULT: &str = "namespace a { struct S {}; }
template<class T> T mk() { return T{}; }
template<> a::S mk<a::S>() { return {}; }
template<class T> T id(T x) { return x; }
template<> a::S id(a::S x) { return x; }
";
const SPEC: &str = "namespace a { struct S {}; struct R {}; }
template<class T> void t(T) {}
#define SPEC(T) template<> void t<T>(T) {}
SPEC(a::S)
SPEC(a::R)
";
const DECL: &str = "namespace a { struct S {}; }
#define D void dd(a::S);
D
template<class T> void t(T);
#define SP template<> void t<a::S>(a::S);
SP
#define G void gg(a::S) {}
G
";
const DEFAULT: &str = "namespace a { struct S {}; }
#define DA void da(a::S s = a::S{});
DA
#define VI a::S vi = a::S{};
VI
";

/// [class.conv.fct], [temp.expl.spec], [temp.explicit]. The conversion
/// type supplies the argument of T and T* on both routes.
#[test]
fn conversion_template_specialization_and_instantiation() {
    let cause = Some(SiteCause::ConversionTemplate);
    parse(CV, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        check(&tu, "_ZN1XcvT_IN1a1SEEEv", "a::S", &[], cause);
        check(&tu, "_ZN1XcvT_IPN1a1SEEEv", "a::S", &[], cause);
    });
    parse(PTR, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        check(&tu, "_ZN1XcvPT_IN1a1SEEEv", "a::S", &[], cause);
        check(&tu, "_ZN1XcvPT_IN1a1REEEv", "a::R", &[], cause);
    });
}

/// [class.conv.fct], [temp.expl.spec], [temp.explicit]. The enclosing
/// namespace is implicit on both declarations. Only the conversion type
/// supplies an unmatched template argument.
#[test]
fn conversion_template_separates_the_implicit_namespace_prefix() {
    let src = "namespace a { struct S {}; }
namespace n {
struct X { template<class T> operator T(); };
template<class T> X::operator T() { return T{}; }
template<> X::operator a::S() { return {}; }
template X::operator a::S*();
}
";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let namespace = namespace_key(fe, "n");
        for symbol in ["_ZN1n1XcvT_IN1a1SEEEv", "_ZN1n1XcvT_IPN1a1SEEEv"] {
            check_key(&tu, symbol, &namespace, &[], Some(SiteCause::NotWritten));
            check(&tu, symbol, "a::S", &[], Some(SiteCause::ConversionTemplate));
        }
    });
}

/// [dcl.fct.spec], [class.conv.fct]. The explicit-specifier operand
/// at 59 is not a third spelling of the conversion type.
#[test]
fn conversion_excludes_explicit_operand() {
    parse(EXPLICIT, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        check(&tu, "_ZN1XcvN1a1SEEv", "a::S", &[79, 102], None);
    });
}

/// [temp.expl.spec], Itanium ABI §5.1.5. A written result can spell
/// the same argument as the declarator-id or a substituted parameter.
#[test]
fn specialization_results_and_arguments() {
    parse(RESULT, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        check(&tu, "_Z2mkIN1a1SEET_v", "a::S", &[84, 92], None);
        check(&tu, "_Z2idIN1a1SEET_S2_", "a::S", &[168, 176], None);
    });
}

/// [cpp.replace], [cpp.subst]. Two substitutions of a single argument
/// still have one physical spelling. A body is not part of the signature.
#[test]
fn macro_signatures_with_and_without_bodies() {
    let cause = Some(SiteCause::MacroExpansion);
    parse(SPEC, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        check(&tu, "_Z1tIN1a1SEEvT_", "a::S", &[], cause);
        check(&tu, "_Z1tIN1a1REEvT_", "a::R", &[], cause);
    });
    parse(DECL, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        check(&tu, "_Z2ddN1a1SE", "a::S", &[50], None);
        check(&tu, "_Z1tIN1a1SEEvT_", "a::S", &[117, 123], None);
        check(&tu, "_Z2ggN1a1SE", "a::S", &[], cause);
    });
}

/// [cpp.replace], [dcl.fct.default], [dcl.init]. The argument and
/// initializer spellings at 60 and 93 do not supply the ABI name.
#[test]
fn macro_default_arguments_and_variable_initializers() {
    parse(DEFAULT, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let cause = Some(SiteCause::MacroExpansion);
        check(&tu, "_Z2daN1a1SE", "a::S", &[], cause);
        check(&tu, "vi", "a::S", &[], cause);
        assert!(dependency(named_symbol(&tu, "vi"), key(&tu, "a::S")).tag_conditional);
    });
}

const PREFIX: &str = "namespace a { struct S {}; }
#define DECL(n) void n(a::S);
namespace q { DECL(fd) }
";

/// [namespace.def], [cpp.replace]. The unqualified declarator has no
/// written q prefix, even though its parameter keeps both type spellings.
#[test]
fn macro_owner_does_not_obscure_an_implicit_namespace() {
    parse(PREFIX, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let fd = "_ZN1q2fdEN1a1SE";
        check(&tu, fd, "a::S", &[55], None);
        check_key(&tu, fd, &namespace_key(fe, "a"), &[52], None);
        check_key(&tu, fd, &namespace_key(fe, "q"), &[], Some(SiteCause::NotWritten));
    });
}

const CLASS: &str = "namespace a { struct S {}; }
#define CLS(n) struct n { a::S s; };
CLS(K)
struct P { a::S s; };
void mk() { K k; K k2 = k; P p; P p2 = p; }
";

/// [class.ctor], [class.copy.ctor], [class.dtor]. Implicit members have
/// neither a written declarator nor a class prefix in either class.
#[test]
fn implicit_members_of_macro_and_plain_classes() {
    parse(CLASS, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let cause = Some(SiteCause::NotWritten);
        for class in ["P", "K"] {
            for variant in
                ["C1Ev", "C2Ev", "C1ERKS_", "C2ERKS_", "C1EOS_", "C2EOS_", "D1Ev", "D2Ev"]
            {
                let name = format!("_ZN1{class}{variant}");
                let sym = named_symbol(&tu, &name);
                // The default, copy and move constructors share a qualified name.
                let owner = tu
                    .entities
                    .iter()
                    .find(|e| e.symbols.as_ref().is_ok_and(|syms| syms.contains(sym)))
                    .unwrap();
                check_key(&tu, &name, owner.key.as_deref().unwrap(), &[], cause);
                check(&tu, &name, class, &[], cause);
            }
        }
    });
}

const DEDUCTION: &str = "namespace a { struct S {}; }
#define DEF template<class T> void mt(T) {}
DEF
template<class T> void pt(T) {}
void c() { mt(a::S{}); pt(a::S{}); }
";

/// [temp.deduct.call]. A call argument is not a written template
/// argument in the function's signature, regardless of its definition.
#[test]
fn deduced_arguments_of_macro_and_plain_templates() {
    parse(DEDUCTION, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        for name in ["_Z2ptIN1a1SEEvT_", "_Z2mtIN1a1SEEvT_"] {
            check(&tu, name, "a::S", &[], Some(SiteCause::NotWritten));
            check_key(&tu, name, &namespace_key(fe, "a"), &[], Some(SiteCause::NotWritten));
        }
    });
}

const RESULT_ALIAS: &str = "namespace a { struct S {}; }
using Al = a::S;
template<class T> Al f(T) { return {}; }
void u() { f(1); }
void via(Al) {}
";

const SPECIALIZED_ALIAS: &str = "namespace a { struct S {}; }
using Al = a::S;
template<class T> Al f(T) { return {}; }
template<> Al f<int>(int) { return {}; }
template<> a::S f<long>(long) { return {}; }
";

/// [dcl.typedef], [temp.inst], [temp.expl.spec]. Al is the only
/// spelling in the implicit instantiation and in the ordinary parameter.
/// Only a written specialization can have an unmatched specialized result.
#[test]
fn unwritten_type_does_not_acquire_its_declaration_site() {
    parse(RESULT_ALIAS, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        for name in ["_Z3viaN1a1SE", "_Z1fIiEN1a1SET_"] {
            check(&tu, name, "a::S", &[], Some(SiteCause::NotWritten));
        }
    });
    parse(SPECIALIZED_ALIAS, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        check(&tu, "_Z1fIiEN1a1SET_", "a::S", &[], Some(SiteCause::SpecializationResult));
        check(&tu, "_Z1fIlEN1a1SET_", "a::S", &[142], None);
    });
}

const IMPLICIT_CV: &str = "namespace a { struct S {}; }
struct X { template<class T> operator T(); };
template<class T> X::operator T() { return T{}; }
void use() { X x; a::S s = x; (void)s; }
";

/// [temp.deduct.conv]. The destination of a conversion used at a call
/// site supplies neither a written conversion-type-id nor its prefix.
#[test]
fn implicit_conversion_instantiation_has_no_written_target() {
    parse(IMPLICIT_CV, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let cv = "_ZN1XcvT_IN1a1SEEEv";
        let cause = Some(SiteCause::NotWritten);
        check(&tu, cv, "a::S", &[], cause);
        check_key(&tu, cv, &namespace_key(fe, "a"), &[], cause);
    });
}

const PLAIN: &str = "namespace a { struct S {}; struct R {}; }
template<class T> void t(T) {}
template<> void t<a::S>(a::S) {}
template<> void t<a::R>(a::R) {}
void gg(a::S) {}
void da(a::S s = a::S{});
a::S vi = a::S{};
struct X { operator a::S(); operator a::S*(); operator a::R*(); };
";

/// [temp.expl.spec], [dcl.fct.default], [dcl.init], [class.conv.fct].
/// The plain twins keep every contributing type site and exclude operands.
#[test]
fn ordinary_signatures_have_exact_sites() {
    parse(PLAIN, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        check(&tu, "_Z1tIN1a1SEEvT_", "a::S", &[94, 100], None);
        check(&tu, "_Z1tIN1a1REEvT_", "a::R", &[127, 133], None);
        check(&tu, "_Z2ggN1a1SE", "a::S", &[150], None);
        check(&tu, "_Z2daN1a1SE", "a::S", &[167], None);
        check(&tu, "vi", "a::S", &[185], None);
        check(&tu, "_ZN1XcvN1a1SEEv", "a::S", &[223], None);
        check(&tu, "_ZN1XcvPN1a1SEEv", "a::S", &[240], None);
        check(&tu, "_ZN1XcvPN1a1REEv", "a::R", &[258], None);
    });
}

const WRITTEN: &str = "namespace a { struct S {}; }
namespace q { void fd(a::S); }
void q::fd(a::S) {}
void via(a::S) {}
template<class T> void pt(T) {}
template<> void pt<a::S>(a::S) {}
struct P { P(const P&); };
P::P(const P&) {}
";

/// [namespace.memdef], [class.copy.ctor], [temp.expl.spec]. Qualified
/// names and explicit arguments retain the sites absent in implicit forms.
#[test]
fn written_prefixes_and_arguments_have_exact_sites() {
    parse(WRITTEN, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let fd = "_ZN1q2fdEN1a1SE";
        check_key(&tu, fd, &namespace_key(fe, "q"), &[65], None);
        check(&tu, fd, "a::S", &[54, 74], None);
        check(&tu, "_Z3viaN1a1SE", "a::S", &[92], None);
        check(&tu, "_Z2ptIN1a1SEEvT_", "a::S", &[152, 158], None);
        check(&tu, "_ZN1PC1ERKS_", "P::P", &[194], None);
        check(&tu, "_ZN1PC1ERKS_", "P", &[183, 191, 202], None);
    });
}
