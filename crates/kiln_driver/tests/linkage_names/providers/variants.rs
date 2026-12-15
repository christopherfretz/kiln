//! WP-5359. Check both the grouped ABI names and the actual object bindings.
use super::{Definition, Elsewhere, Emission, NoSymbol, OnUse, Pattern, row, with_bindings};
use kiln_driver::{LinkageEntity, LinkageVariant};

// [class.copy.ctor]/10, [class.copy.assign]/7, [class.union.anon].
#[test]
fn deleted_anonymous_union_constructors_have_no_entry_points() {
    with_bindings(include_str!("deleted.cpp"), |tu, bindings| {
        let children = row(tu, "legacy::W").symbols.as_deref().unwrap();
        // NT's assignment is trivial. Its user-provided copy constructor
        // is also selected for an rvalue, deleting both union constructors.
        assert_eq!(children.len(), 2);
        for child in children {
            assert!(matches!(
                child.name.as_ref(),
                "_ZN6legacy1WUt_aSERKS1_" | "_ZN6legacy1WUt_aSEOS1_"
            ));
            assert_eq!(child.provider_kind, Some(Pattern));
            assert!(child.defined_here);
        }
        for owner in ["legacy::U::U", "legacy::W::W"] {
            let mut count = 0;
            for entry in tu.entities.iter().filter(|e| e.qualified_name.as_ref() == owner) {
                deleted(entry);
                count += 1;
            }
            assert_eq!(count, 3, "{owner}");
        }
        assert!(!bindings.keys().any(|name| name.starts_with("_ZN6legacy1WUt_")));
    });
}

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

// [class.dtor], [class.copy.ctor], [class.copy.assign]. The anonymous
// structs supply their own non-trivial members at each nesting depth.
#[test]
fn nested_struct_special_members_are_emitted_from_their_own_patterns() {
    let src = include_str!("nested.cpp");
    with_bindings(src, |tu, bindings| {
        let w = row(tu, "legacy::W");
        let children = w.symbols.as_deref().unwrap();
        for (prefix, suffix, token) in [
            ("_ZN6legacy1WUt_", "S1_", "struct { struct"),
            ("_ZN6legacy1WUt_Ut_", "S2_", "struct { NT"),
        ] {
            for operation in ["D2Ev", "C2ERK", "C2EO", "aSERK", "aSEO"] {
                let ty = if operation == "D2Ev" { "" } else { suffix };
                let name = format!("{prefix}{operation}{ty}");
                assert_eq!(bindings[&name], 'W');
                let child = children.iter().find(|s| s.name.as_ref() == name).unwrap();
                assert_eq!(child.emission, Emission::OnUse(OnUse::NotUserProvided));
                assert_eq!(child.provider_kind, Some(Pattern));
                assert_eq!(child.provider_unit, tu.main_file);
                assert!(child.defined_here);
                assert_eq!(
                    child.provider.as_ref().unwrap().offset as usize,
                    src.find(token).unwrap()
                );
            }
        }
    });
}

#[test]
fn nontrivial_child_destruction_survives_a_user_provided_parent_destructor() {
    for (src, binding) in [(include_str!("nontrivial.cpp"), 'W'), (include_str!("user.cpp"), 'T')] {
        with_bindings(src, |tu, bindings| {
            let parent = row(tu, "legacy::W::~W");
            let expected = if binding == 'T' { Definition } else { Pattern };
            assert_eq!(parent.provider_kind, Some(expected));
            assert_eq!(bindings["_ZN6legacy1WD2Ev"], binding);
            let children = row(tu, "legacy::W").symbols.as_deref().unwrap();
            let name = "_ZN6legacy1WUt_D2Ev";
            let child = children.iter().find(|s| s.name.as_ref() == name).unwrap();
            assert_eq!(bindings[name], 'W');
            assert_eq!(child.provider_kind, Some(Pattern));
            assert_eq!(child.provider_unit, tu.main_file);
            assert!(child.defined_here);
            assert_eq!(
                child.provider.as_ref().unwrap().offset as usize,
                src.find("struct {").unwrap()
            );
        });
    }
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

// Inspect the semantic decision before grouping or object emission can
// hide it. A non-trivial operation on a variant member deletes the
// corresponding union operation ([class.copy.ctor]/10, [class.copy.assign]/7).
#[test]
fn sema_marks_only_the_anonymous_unions_copy_and_move_operations_deleted() {
    use super::super::{parse, scratch};
    use kiln_ast::decl::{DeclKind, DefinitionBits, TagKind};

    let dir = scratch::scratch("abi-provider-union");
    let path = dir.join("operations.cpp");
    std::fs::write(&path, include_str!("operations.cpp")).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, None, &[], |fe| {
            let ast = fe.ast;
            let mut counts = [[0; 2]; 2];
            for class in ast.decls.ids() {
                let Some(record) = ast.decls.record(class) else { continue };
                if !record.defn.contains(DefinitionBits::ANONYMOUS) {
                    continue;
                }
                let union = record.tag == TagKind::Union;
                for member in ast.members(class) {
                    let kind = ast.decls.get(member).kind();
                    let op = match kind {
                        DeclKind::CXXConstructor => 0,
                        DeclKind::CXXMethod => 1,
                        _ => continue,
                    };
                    let method = ast.decls.function(member).unwrap();
                    if ast.lists.is_empty(method.params) {
                        continue; // M has no default constructor.
                    }
                    assert_eq!(method.spec.is_deleted(), union, "{compat} {member:?}");
                    counts[usize::from(union)][op] += 1;
                }
            }
            assert_eq!(counts, [[2, 2], [2, 2]], "{compat}");
        });
    }
}
