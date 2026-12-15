//! WP-5359. Check both the grouped ABI names and the actual object bindings.
use super::{Definition, Elsewhere, Emission, NoSymbol, OnUse, Pattern, row, with_bindings};
use kiln_driver::{LinkageEntity, LinkageVariant};

pub(super) fn deleted(entry: &LinkageEntity) {
    assert_eq!(entry.emission, Emission::NoSymbol(NoSymbol::Deleted));
    assert!(entry.definition.is_some() && !entry.defined_here);
    assert!(entry.symbols.as_deref().unwrap().is_empty());
    assert!(
        entry.provider.is_none() && entry.provider_unit.is_none() && entry.provider_kind.is_none()
    );
}

// [temp.explicit], [dcl.fct.def.delete]. Both bodies are visible in
// the finished AST. Neither provides the definition in this object.
#[test]
fn explicit_instantiation_declaration_suppresses_visible_inline_bodies() {
    with_bindings(include_str!("suppressed.cpp"), |tu, bindings| {
        for (method, name) in [("k", "_ZN6legacy1RIiE1kEv"), ("g", "_ZN6legacy1RIiE1gEv")] {
            let e = row(tu, &format!("legacy::R<int>::{method}"));
            assert_eq!(e.emission, Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration));
            assert!(e.definition.is_some() && !e.defined_here, "{e:?}");
            assert!(e.provider_kind.is_none() && e.provider.is_none() && e.provider_unit.is_none());
            let [s] = e.symbols.as_deref().unwrap() else { panic!("{e:?}") };
            assert_eq!(s.name.as_ref(), name);
            assert_eq!(bindings[name], 'U');
            assert_eq!(s.emission, e.emission);
            assert!(!s.defined_here && s.provider.is_none() && s.provider_unit.is_none());
            assert_eq!(s.provider_kind, None);
        }
        deleted(row(tu, "legacy::f"));
    });
}

// [temp.param] and Itanium ABI §5.1.4. The addressable template parameter
// object is a separate entry point, even though its owner is a function.
#[test]
fn template_parameter_object_has_its_own_provider() {
    let src = include_str!("parameter.cpp");
    with_bindings(src, |tu, bindings| {
        let e = row(tu, "legacy::f");
        let name = "_ZTAXtlN6legacy1AELi3EEE";
        let object =
            e.symbols.as_deref().unwrap().iter().find(|s| s.name.as_ref() == name).unwrap();
        assert_eq!(bindings[name], 'V');
        assert_eq!(object.variant, LinkageVariant::TemplateParameterObject);
        assert_eq!(object.emission, Emission::OnUse(OnUse::Inline));
        assert!(object.defined_here);
        assert_eq!(object.provider_kind, Some(Pattern));
        assert_eq!(object.provider_unit, tu.main_file);
        assert_eq!(object.provider.as_ref().unwrap().offset as usize, src.find("f()").unwrap());
    });
}

// [temp.spec.partial.member], [temp.mem]. The primary template's own
// definitions are deliberately present and have different source sites.
#[test]
fn partial_specialization_and_member_template_select_their_own_bodies() {
    let src = include_str!("partial.cpp");
    with_bindings(src, |tu, bindings| {
        for (name, fragment, kind, defined, binding) in [
            ("R<char *>::h", "h = 3;", Definition, true, Some('D')),
            ("R<char *>::get", "get() { return h;", Pattern, false, None),
            ("R<float *>::h", "h = 2;", Pattern, false, None),
            ("R<float *>::get", "get() { return 4;", Definition, true, Some('T')),
            ("R<short *>::h", "h = 2;", Pattern, true, Some('V')),
            ("R<short *>::get", "get() { return h;", Pattern, true, Some('W')),
            ("R<int *>::cast", "cast() { return sizeof", Pattern, true, Some('W')),
        ] {
            let e = row(tu, &format!("legacy::{name}"));
            let [s] = e.symbols.as_deref().unwrap() else { panic!("{e:?}") };
            assert_eq!(bindings.get(s.name.as_ref()).copied(), binding, "{name}");
            assert_eq!(e.provider_kind, Some(kind));
            assert_eq!(e.provider_unit, tu.main_file);
            assert_eq!(e.defined_here, defined);
            assert_eq!(e.provider.as_ref().unwrap().offset as usize, src.find(fragment).unwrap());
            assert_eq!(s.provider_kind, e.provider_kind);
            assert_eq!(s.provider_unit, e.provider_unit);
            assert_eq!(s.provider, e.provider);
            assert_eq!(s.defined_here, defined);
        }
    });
}
