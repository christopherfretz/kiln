//! WP-5359. Nested anonymous records can have uncertain ABI names even
//! when a named member of the same owner has a well-defined provider.

use super::{
    Definition, Emission, OnUse, Pattern, row,
    variant_members::{
        Operation::{CopyAssign, CopyCtor, DefaultCtor, Dtor, MoveAssign, MoveCtor},
        check_owner, uncertain,
    },
    with_bindings,
};

// [class.copy.ctor], [class.copy.assign]. Check both the direct member and
// the operation reached by falling back from an rvalue to a copy.
#[test]
fn nontrivial_subobjects_at_every_depth_are_uncertain() {
    let one = include_str!("nested-union.cpp");
    let two = one.replace("union { NT a; int x; };", "struct { union { NT a; int x; }; };");
    for src in [one, two.as_str(), include_str!("deleted-copy.cpp")] {
        uncertain(src, &[CopyCtor, MoveCtor, Dtor]);
    }
    uncertain(
        include_str!("deleted-operations.cpp"),
        &[CopyCtor, MoveCtor, CopyAssign, MoveAssign],
    );
    uncertain(
        include_str!("nested.cpp"),
        &[DefaultCtor, CopyCtor, MoveCtor, CopyAssign, MoveAssign, Dtor],
    );
}

// [class.dtor]. The out-of-line destructor itself has a definition.
// Continuing to report this provider must not certify the nested group.
#[test]
fn implicit_and_user_provided_destructors_are_distinct() {
    uncertain(include_str!("nontrivial.cpp"), &[Dtor]);
    check_owner(include_str!("user.cpp"), "legacy::W", &[DefaultCtor, CopyCtor], |tu| {
        let parent = row(tu, "legacy::W::~W");
        assert_eq!(parent.provider_kind, Some(Definition));
        assert_eq!(parent.provider_unit, tu.main_file);
        assert!(parent.defined_here);
        let entries = parent.symbols.as_deref().unwrap();
        assert_eq!(entries.len(), 2);
        for name in ["_ZN6legacy1WD1Ev", "_ZN6legacy1WD2Ev"] {
            let s = entries.iter().find(|s| s.name.as_ref() == name).unwrap();
            assert!(s.defined_here);
            assert_eq!(s.provider, parent.provider);
            assert_eq!(s.provider_kind, Some(Definition));
            assert_eq!(s.provider_unit, tu.main_file);
        }
    });
}

#[test]
fn ordinary_member_next_to_a_trivial_union_keeps_its_providers() {
    let src = include_str!("usable.cpp");
    check_owner(src, "legacy::W", &[CopyCtor, MoveCtor, CopyAssign, MoveAssign, Dtor], |tu| {
        for suffix in ["D2Ev", "C2ERKS0_", "C2EOS0_", "aSERKS0_", "aSEOS0_"] {
            let name = format!("_ZN6legacy5Named{suffix}");
            let s = tu
                .entities
                .iter()
                .flat_map(|e| e.symbols.iter().flatten())
                .find(|s| s.name.as_ref() == name)
                .unwrap();
            assert_eq!(s.emission, Emission::OnUse(OnUse::NotUserProvided));
            assert_eq!(s.provider_kind, Some(Pattern));
            assert_eq!(s.provider_unit, tu.main_file);
            assert!(s.defined_here);
            assert_eq!(s.provider.as_ref().unwrap().offset as usize, src.find("Named {").unwrap());
        }
    });
}

#[test]
fn trivial_nested_variants_still_have_exact_child_providers() {
    for outer in ["struct", "union"] {
        let src = format!(
            "namespace legacy {{
struct W {{ {outer} {{ union {{ int a; int x; }}; int y; }}; }};
void use(W &w, W &q) {{ W c = w; W m = static_cast<W&&>(c); q = m; w = static_cast<W&&>(q); }}
}}"
        );
        with_bindings(&src, |tu, _| {
            let children = row(tu, "legacy::W").symbols.as_deref().unwrap();
            assert_eq!(children.len(), 18);
            for s in children {
                let token = if s.name.starts_with("_ZN6legacy1WUt_Ut_") {
                    "union { int a"
                } else {
                    assert!(s.name.starts_with("_ZN6legacy1WUt_"));
                    if outer == "struct" { "struct { union" } else { "union { union" }
                };
                assert_eq!(s.emission, Emission::OnUse(OnUse::NotUserProvided));
                assert_eq!(s.provider_kind, Some(Pattern));
                assert_eq!(s.provider_unit, tu.main_file);
                assert!(s.defined_here);
                assert_eq!(s.provider.as_ref().unwrap().offset as usize, src.find(token).unwrap());
            }
        });
    }
}
