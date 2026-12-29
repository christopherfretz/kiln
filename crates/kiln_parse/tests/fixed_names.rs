//! spec/ast.md §18.15.2. Check the public table against the recorded
//! selections in [stmt.ranged], [dcl.struct.bind] and [dcl.fct.def.coroutine].
use kiln_ast::written_refs::TokenLessRole as Role;
use kiln_parse::ParseOptions;
use kiln_parse::fixed_names::{NameClass, RoleName, classify, roles};

#[test]
fn every_identifier_has_a_selected_declaration() {
    let dumps = [
        include_str!("../../../tests/conformance/written_refs/token-less-range-for.refs"),
        include_str!("../../../tests/conformance/written_refs/token-less-struct-bind.refs"),
        include_str!("../../../tests/conformance/written_refs/token-less-coroutines.refs"),
    ];
    let mut identifiers = 0;
    for (index, (role, names)) in roles().enumerate() {
        assert_eq!(role as usize, index);
        assert!(!names.is_empty());
        for &name in names {
            let spelling = match name {
                RoleName::Identifier(id) => {
                    identifiers += 1;
                    assert!(
                        dumps.iter().flat_map(|dump| dump.lines()).any(|line| {
                            let Some((left, target)) = line.split_once(" -> ") else {
                                return false;
                            };
                            left.starts_with("token-less  ")
                                && left.split_whitespace().nth(2).and_then(|s| s.split('[').next())
                                    == Some(role.spelling())
                                && target
                                    .split(['<', '@'])
                                    .next()
                                    .and_then(|s| s.rsplit("::").next())
                                    == Some(id)
                        }),
                        "{role:?} -> {id}"
                    );
                    id
                }
                RoleName::Operator(op) => op.spelling(),
                _ => continue,
            };
            assert!(
                classify(spelling, &ParseOptions::default()).contains(&NameClass::TokenLess(role))
            );
        }
    }
    assert_eq!(identifiers, 17);
}

#[test]
fn operators_can_belong_to_several_roles() {
    let opts = ParseOptions::default();
    let equality = classify("==", &opts);
    for role in [Role::RangeNe, Role::DefaultedCmpMember, Role::TypeQuery] {
        assert!(equality.contains(&NameClass::TokenLess(role)));
    }
    assert!(classify("new[]", &opts).contains(&NameClass::TokenLess(Role::OperatorNew)));
    assert!(classify("Begin", &opts).is_empty());
}
