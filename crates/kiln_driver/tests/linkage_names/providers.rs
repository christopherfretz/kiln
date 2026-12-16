//! WP-5359. spec/abi.md “Translation-unit linkage names”. The provider
//! belongs to the source of the ABI entry, including grouped children.
use std::collections::BTreeMap;

use super::{
    Command, Elsewhere, Emission, OnUse, Path, TuLinkage, linkage_names, nm, parse, row, run,
    scratch,
};
use ProviderKind::{Definition, Pattern};
use kiln_driver::{
    DeclIdentityMove, ProviderKind, attributed_linkage_names, attributed_linkage_names_after_move,
    linkage_names::NoSymbol,
};

const MEMBERS: &str = include_str!("providers.cpp");
const ANONYMOUS: &str = "namespace legacy { struct W { struct { int as; }; union { int bs; }; }; inline int ua() { return W{}.as + W{}.bs; } }";
const SPECIALS: &str = "namespace legacy { int use(W p) { W q; W r = p; W s = static_cast<W&&>(q); s = p; r = static_cast<W&&>(s); return r.as; } }";
const LAMBDA: &str = "namespace legacy { class Buf; struct S { int k = [](Buf *b) { return 1; }(nullptr); }; class Buf { public: int v; }; int unrelated() { return S{}.k; } }";

fn objects(path: &Path, compat: u32, tu: &TuLinkage) -> BTreeMap<String, char> {
    let obj = path.with_extension("o");
    let compile = |cmd: &mut Command| {
        run(cmd.args(["-std=c++20", "-O0", "-c"]).arg(path).arg("-o").arg(&obj));
        nm(&obj)
    };
    let actual =
        compile(Command::new(env!("CARGO_BIN_EXE_kiln")).arg(format!("-fclang-compat={compat}")));
    let native = format!("clang++-{compat}");
    if Command::new(&native).arg("--version").output().is_ok() {
        assert_eq!(actual, compile(&mut Command::new(native)));
    }
    for (name, binding) in &actual {
        // Undefined references still participate in object parity. Only
        // definitions need a source in this translation unit.
        if *binding == 'U' {
            continue;
        }
        let symbol = tu
            .entities
            .iter()
            .flat_map(|e| e.symbols.iter().flatten())
            .find(|s| s.name.as_ref() == name)
            .unwrap_or_else(|| panic!("unreported {name}"));
        assert!(symbol.provider.is_some() && symbol.provider_unit == tu.main_file, "{name}");
        assert!(symbol.defined_here, "{name}");
        assert!(matches!(binding, 'D' | 'W' | 'V' | 'T'), "{name} {binding}");
    }
    for group in &tu.entities {
        for s in group.symbols.iter().flatten() {
            if matches!(s.emission, Emission::Always(_)) {
                assert!(actual.contains_key(s.name.as_ref()), "{s:?}");
            } else if !s.defined_here {
                assert!(actual.get(s.name.as_ref()).is_none_or(|b| *b == 'U'), "{s:?}");
            }
        }
    }
    actual
}

fn check(source: &str, test: impl Fn(&TuLinkage)) {
    with_bindings(source, |tu, _| test(tu));
}

fn with_bindings(source: &str, test: impl Fn(&TuLinkage, &BTreeMap<String, char>)) {
    let dir = scratch::scratch("abi-entry-provider");
    let path = dir.join("unit.cpp");
    std::fs::write(&path, source).unwrap();
    for compat in [19, 22] {
        let (plain, traced) = parse(&path, compat, None, &[], |fe| {
            let traced = attributed_linkage_names(fe, None);
            if source == LAMBDA {
                let buf = row(&traced, "legacy::Buf").decl;
                let mv = DeclIdentityMove::new(fe.ast, fe.sm, super::RENAME, &[buf], &[]).unwrap();
                let projected = attributed_linkage_names_after_move(fe, &mv);
                let proj_syms = row(&projected, "legacy::S").symbols.as_deref().unwrap();
                let orig_syms = row(&traced, "legacy::S").symbols.as_deref().unwrap();
                assert_eq!(proj_syms.len(), orig_syms.len());
                for (p, o) in proj_syms.iter().zip(orig_syms) {
                    assert!(p.member_key.is_some() && o.member_key.is_some());
                    assert_eq!(p.name, o.name);
                    assert_eq!(p.variant, o.variant);
                    assert_eq!(p.attribution, o.attribution);
                    assert_eq!(p.defined_here, o.defined_here);
                    assert_eq!(p.provider, o.provider);
                    assert_eq!(p.provider_unit, o.provider_unit);
                    assert_eq!(p.provider_kind, o.provider_kind);
                    assert_eq!(p.emission, o.emission);
                }
            }
            (linkage_names(fe, None), traced)
        });
        let actual = objects(&path, compat, &plain);
        test(&plain, &actual);
        test(&traced, &actual);
    }
}

// [class.union.anon], [class.copy.ctor], [class.copy.assign], [class.dtor].
#[test]
fn anonymous_special_members_have_their_own_sources() {
    for (suffix, count) in [("", 4), (SPECIALS, 20)] {
        check(&format!("{ANONYMOUS}\n{suffix}"), |tu| {
            let w = row(tu, "legacy::W");
            assert_eq!(w.emission, Emission::NoSymbol(NoSymbol::NotDynamic));
            assert!(w.provider.is_none() && w.provider_kind.is_none() && w.provider_unit.is_none());
            let children = w.symbols.as_deref().unwrap();
            assert_eq!(children.len(), count);
            for s in children {
                assert_eq!(s.emission, Emission::OnUse(OnUse::NotUserProvided));
                assert_eq!(s.provider_kind, Some(Pattern));
                assert!(s.defined_here);
                assert_eq!(s.provider_unit, tu.main_file);
                let token = if s.name.contains("Ut0_") { "union {" } else { "struct {" };
                assert_eq!(
                    s.provider.as_ref().unwrap().offset as usize,
                    ANONYMOUS.find(token).unwrap(),
                    "{s:?}"
                );
            }
        });
    }
}

// [expr.prim.lambda.closure], including the synthetic conversion and invoker.
#[test]
fn default_member_initializer_closure_has_a_provider_per_name() {
    check(LAMBDA, |tu| {
        let aggregate = row(tu, "legacy::S");
        assert_eq!(aggregate.emission, Emission::NoSymbol(NoSymbol::NotDynamic));
        assert!(aggregate.provider.is_none());
        let children = aggregate.symbols.as_deref().unwrap();
        assert_eq!(children.len(), 5);
        for s in children {
            assert_eq!(s.provider_kind, Some(Pattern), "{s:?}");
            assert!(s.defined_here);
            assert_eq!(s.provider_unit, tu.main_file);
            assert_eq!(
                s.provider.as_ref().unwrap().offset as usize,
                LAMBDA.find("[]").unwrap(),
                "{s:?}"
            );
        }
    });
}

// [temp.inst]/3, [temp.explicit], [temp.expl.spec]/14.
#[test]
fn member_patterns_do_not_claim_a_concrete_definition() {
    check(MEMBERS, |tu| {
        for (name, fragment, provider_kind, defined) in [
            ("R<char>::get", "get() { return h;", Pattern, false),
            ("R<float>::h", "h = 1;", Pattern, false),
            ("R<short>::get", "get() { return h;", Pattern, true),
            ("R<short>::h", "h = 1;", Pattern, true),
            ("R<int>::get", "get() { return h;", Definition, true),
            ("R<int>::h", "h = 1;", Definition, true),
            ("R<long>::get", "get() { return h;", Definition, true),
            ("R<long>::h", "h = 1;", Definition, true),
            ("R<char>::h", "h = 2;", Definition, true),
            ("R<float>::get", "get() { return 4;", Definition, true),
            ("S::x", "x = 3;", Definition, true),
            ("S::f", "f() { return x;", Pattern, true),
        ] {
            let e = row(tu, &format!("legacy::{name}"));
            assert_eq!(e.provider_kind, Some(provider_kind), "{name}");
            assert_eq!(
                e.provider.as_ref().unwrap().offset as usize,
                MEMBERS.find(fragment).unwrap(),
                "{name}"
            );
            assert_eq!(e.provider_unit, tu.main_file);
            assert_eq!(e.defined_here, defined, "{name}");
            assert_eq!(e.definition.is_some(), defined, "{name}");
            let [s] = e.symbols.as_deref().unwrap() else { panic!("{name}") };
            assert_eq!(s.provider, e.provider);
            assert_eq!(s.provider_unit, e.provider_unit);
            assert_eq!(s.provider_kind, e.provider_kind);
            assert_eq!(s.defined_here, defined);
        }
        let passive = row(tu, "legacy::R<char>::get");
        assert_eq!(passive.emission, Emission::OnUse(OnUse::ImplicitInstantiation));
        for name in ["R<unsigned int>::h", "R<double>::get", "R<bool>::get", "R<bool>::h"] {
            let e = row(tu, &format!("legacy::{name}"));
            assert!(
                matches!(
                    e.emission,
                    Emission::Elsewhere(
                        Elsewhere::NoDefinition | Elsewhere::ExplicitInstDeclaration
                    )
                ),
                "{e:?}"
            );
            assert!(e.provider_kind.is_none() && e.provider.is_none() && e.provider_unit.is_none());
            let [s] = e.symbols.as_deref().unwrap() else { panic!("{name}") };
            assert!(
                s.provider_kind.is_none()
                    && s.provider.is_none()
                    && s.provider_unit.is_none()
                    && !s.defined_here
            );
        }
    });
}

// [dcl.inline], [basic.def.odr]. A header definition may supply multiple TUs.
#[test]
fn header_inline_is_a_pattern() {
    let dir = scratch::scratch("abi-provider-header");
    let path = dir.join("use.cpp");
    std::fs::write(&path, "#include \"decl.h\"\nint use() { return f(); }\n").unwrap();
    std::fs::write(dir.join("decl.h"), "inline int f() { return 1; }\n").unwrap();
    for compat in [19, 22] {
        let tu = parse(&path, compat, None, &[], |fe| linkage_names(fe, None));
        let f = row(&tu, "f");
        let [s] = f.symbols.as_deref().unwrap() else { panic!("{f:?}") };
        assert_eq!(s.provider_kind, Some(Pattern));
        assert_eq!(f.provider_kind, s.provider_kind);
        assert_eq!(s.provider_unit, tu.main_file);
        assert!(s.defined_here && s.provider.as_ref().unwrap().file.ends_with("decl.h"));
        objects(&path, compat, &tu);
    }
}

#[path = "providers/deep_identity.rs"]
mod deep_identity;
#[path = "providers/nesting.rs"]
mod nesting;
#[path = "providers/variant_members.rs"]
mod variant_members;
#[path = "providers/variants.rs"]
mod variants;
