//! WP-5359. [class.copy.ctor]/10 and [class.copy.assign]/7 apply to
//! anonymous structs too, including each enclosing anonymous record.
use super::{Emission, OnUse, Pattern, row, with_bindings};

#[test]
fn union_deletion_propagates_through_every_anonymous_wrapper() {
    let one = include_str!("nested-union.cpp");
    let two = one.replace("union { NT a; int x; };", "struct { union { NT a; int x; }; };");
    for (src, depth) in [(one, 2), (two.as_str(), 3)] {
        with_bindings(src, |tu, bindings| {
            let children = row(tu, "legacy::W").symbols.as_deref().unwrap();
            // Every level retains both trivial assignments. Neither copy
            // nor move construction has a C1 or C2 entry at any level.
            assert_eq!(children.len(), 2 * depth);
            let records =
                src.match_indices("struct {").map(|(offset, _)| offset).chain(src.find("union {"));
            for (level, offset) in (1..=depth).zip(records) {
                let path = "Ut_".repeat(level);
                for op in ["aSERK", "aSEO"] {
                    let name = format!("_ZN6legacy1W{path}{op}S{level}_");
                    let s = children.iter().find(|s| s.name.as_ref() == name).unwrap();
                    assert_eq!(s.emission, Emission::OnUse(OnUse::NotUserProvided));
                    assert!(s.defined_here);
                    assert_eq!(s.provider_kind, Some(Pattern));
                    assert_eq!(s.provider_unit, tu.main_file);
                    assert_eq!(s.provider.as_ref().unwrap().offset as usize, offset);
                }
            }
            assert!(!bindings.keys().any(|name| name.starts_with("_ZN6legacy1WUt_")));
        });
    }
    // A variant with non-trivial assignment also deletes both enclosing
    // assignments. The source checks the four traits of the named owner.
    with_bindings(include_str!("deleted-operations.cpp"), |tu, _| {
        assert!(row(tu, "legacy::W").symbols.as_deref().unwrap().is_empty());
    });
}

#[test]
fn direct_deleted_subobject_operations_need_no_union() {
    let src = include_str!("deleted-copy.cpp");
    with_bindings(src, |tu, bindings| {
        let children = row(tu, "legacy::W").symbols.as_deref().unwrap();
        assert_eq!(children.len(), 2);
        for name in ["_ZN6legacy1WUt_D1Ev", "_ZN6legacy1WUt_D2Ev"] {
            let s = children.iter().find(|s| s.name.as_ref() == name).unwrap();
            assert!(s.defined_here);
            assert_eq!(s.provider_kind, Some(Pattern));
            assert_eq!(s.provider.as_ref().unwrap().offset as usize, src.find("struct {").unwrap());
        }
        assert!(!bindings.keys().any(|name| name.starts_with("_ZN6legacy1WUt_")));
    });
}

#[test]
fn usable_named_and_anonymous_subobjects_still_emit_all_operations() {
    let src = include_str!("usable.cpp");
    with_bindings(src, |tu, bindings| {
        for (prefix, suffix, token) in [
            ("_ZN6legacy5Named", "S0_", "Named {"),
            ("_ZN6legacy1W", "S0_", "W {"),
            ("_ZN6legacy1WUt_", "S1_", "struct { struct"),
            ("_ZN6legacy1WUt_Ut_", "S2_", "struct { NT"),
        ] {
            for operation in ["D2Ev", "C2ERK", "C2EO", "aSERK", "aSEO"] {
                let ty = if operation == "D2Ev" { "" } else { suffix };
                let name = format!("{prefix}{operation}{ty}");
                assert_eq!(bindings[&name], 'W');
                let s = tu
                    .entities
                    .iter()
                    .flat_map(|e| e.symbols.iter().flatten())
                    .find(|s| s.name.as_ref() == name)
                    .unwrap();
                assert_eq!(s.emission, Emission::OnUse(OnUse::NotUserProvided));
                assert_eq!(s.provider_kind, Some(Pattern));
                assert_eq!(s.provider.as_ref().unwrap().offset as usize, src.find(token).unwrap());
            }
        }
    });
}
