//! WP-5336, spec/abi.md "Symbol dependencies". The entity key supports
//! reverse lookup even when the input cannot prove every written site.
use kiln_driver::linkage_names::{DependencySites, SiteCause, TuLinkage};

use super::{attributed_linkage_names, compare, dependency, key, named_symbol, parse};

fn check(
    tu: &TuLinkage,
    symbol: &str,
    entity: &str,
    expected: &[u32],
    incomplete: Option<SiteCause>,
) {
    let moved = key(tu, entity);
    let dep = dependency(named_symbol(tu, symbol), moved);
    let mut got: Vec<_> = dep.occurrences.iter().map(|site| site.offset).collect();
    got.sort_unstable();
    match &dep.sites {
        DependencySites::Exact => assert_eq!(got, expected, "{symbol}"),
        DependencySites::Incomplete(cause) => {
            assert_eq!(Some(cause), incomplete.as_ref(), "{symbol}");
            // Partial diagnostics may retain proven sites. Never invent
            // the target's declaration as a stand-in for a missing use.
            assert!(got.iter().all(|n| expected.contains(n)), "{symbol}: {got:?}");
        }
    }
    compare(tu, &[moved]);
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
const ALIAS: &str = "namespace a { struct S {}; }
using Alias = a::S;
void via(Alias) {}
";

/// [class.conv.fct], [temp.expl.spec], [temp.explicit]. The conversion
/// type supplies the argument of T and T* on both routes.
#[test]
fn conversion_template_specialization_and_instantiation() {
    let cause = Some(SiteCause::ConversionTemplate);
    parse(CV, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        check(&tu, "_ZN1XcvT_IN1a1SEEEv", "a::S", &[151], cause);
        check(&tu, "_ZN1XcvT_IPN1a1SEEEv", "a::S", &[194], cause);
    });
    parse(PTR, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        check(&tu, "_ZN1XcvPT_IN1a1SEEEv", "a::S", &[168], cause);
        check(&tu, "_ZN1XcvPT_IN1a1REEEv", "a::R", &[200], cause);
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
        let cause = Some(SiteCause::SpecializationResult);
        check(&tu, "_Z2mkIN1a1SEET_v", "a::S", &[84, 92], cause);
        check(&tu, "_Z2idIN1a1SEET_S2_", "a::S", &[168, 176], cause);
    });
}

/// [cpp.replace], [cpp.subst]. Two substitutions of a single argument
/// still have one physical spelling. A body is not part of the signature.
#[test]
fn macro_signatures_with_and_without_bodies() {
    let cause = Some(SiteCause::MacroExpansion);
    parse(SPEC, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        check(&tu, "_Z1tIN1a1SEEvT_", "a::S", &[124], cause);
        check(&tu, "_Z1tIN1a1REEvT_", "a::R", &[135], cause);
    });
    parse(DECL, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        check(&tu, "_Z2ddN1a1SE", "a::S", &[50], cause);
        check(&tu, "_Z1tIN1a1SEEvT_", "a::S", &[117, 123], cause);
        check(&tu, "_Z2ggN1a1SE", "a::S", &[151], cause);
    });
}

/// [cpp.replace], [dcl.fct.default], [dcl.init]. The argument and
/// initializer spellings at 60 and 93 do not supply the ABI name.
#[test]
fn macro_default_arguments_and_variable_initializers() {
    parse(DEFAULT, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let cause = Some(SiteCause::MacroExpansion);
        check(&tu, "_Z2daN1a1SE", "a::S", &[51], cause);
        check(&tu, "vi", "a::S", &[83], cause);
        assert!(dependency(named_symbol(&tu, "vi"), key(&tu, "a::S")).tag_conditional);
    });
}

/// [dcl.typedef]. Only Alias is written in the contributing declaration.
/// The mangled type's own declaration and the alias definition are elsewhere.
#[test]
fn unwritten_type_does_not_acquire_its_declaration_site() {
    parse(ALIAS, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let moved = key(&tu, "a::S");
        let dep = dependency(named_symbol(&tu, "_Z3viaN1a1SE"), moved);
        assert_eq!(dep.sites, DependencySites::Incomplete(SiteCause::NotWritten));
        assert!(dep.occurrences.is_empty());
        compare(&tu, &[moved]);
    });
}
