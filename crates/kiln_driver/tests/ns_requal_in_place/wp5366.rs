//! WP-5366. A specialization and its out-of-line member must continue
//! to name the same primary and class after a namespace split.
use super::member::clang;
use super::*;
use kiln_driver::{
    MemberDeclaratorForm::Unrooted,
    OpeningWrapSegment,
    SplitSide::{Moved, Retained},
    respell_admissible, respell_member_declarator_admissible,
};

const PRIMARY: &str = "template<class T> struct ScalarTraits;";
const EXPLICIT: &str = "template<> struct ScalarTraits<int> { static int f(); };";

#[derive(Clone, Copy)]
enum Expected {
    Moves,
    PrimaryStays,
    PlainOnly,
    Refused(RequalReason),
}

fn declarator_offsets(src: &str, definition: &str) -> (usize, usize) {
    // The template head may qualify a concept in the same namespace.
    let qualifier_start = definition.find("yaml::ScalarTraits").unwrap();
    let start = src.find(definition).unwrap() + qualifier_start;
    let terminal = start + definition[qualifier_start..].find(">::").unwrap() + 3;
    (start, terminal)
}

fn check(decl: &str, definition: &str, call: &str, expected: Expected) {
    let src = format!(
        "namespace legacy {{ namespace yaml {{
int held() {{ return 1; }}
{PRIMARY}
{decl}
int extra() {{ return 2; }}
}} }}
using namespace legacy;
{definition}
int main() {{ return {call}; }}
"
    );
    let cut =
        src.find(if matches!(expected, Expected::PrimaryStays) { decl } else { PRIMARY }).unwrap();
    let (start, terminal) = declarator_offsets(&src, definition);
    let files = Sources::new("", &src);
    for compat in ["19", "22"] {
        files.check_with_args(compat, &["-std=c++20"], |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let yaml = ast.symbols().intern("yaml");
            let outer = opening(fe, "main.cpp", "legacy");
            let inner = opening(fe, "main.cpp", "yaml");
            let at = |offset| fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
            let segments = [outer, inner].map(|opening| {
                [
                    OpeningWrapSegment { opening, start: None, end: Some(at(cut)), side: Retained },
                    OpeningWrapSegment { opening, start: Some(at(cut)), end: None, side: Moved },
                ]
            });
            let split = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[outer],
                segments.as_flattened(),
                acme,
                &[],
            )
            .unwrap();
            assert!(split.unplaced_members().is_empty(), "{:?}", split.unplaced_members());
            let find = |offset, role| {
                ast.written_refs
                    .iter()
                    .find_map(|(id, r)| (r.role == role && r.range.lo == at(offset)).then_some(id))
                    .unwrap_or_else(|| {
                        panic!("missing {role:?} at {} in {definition}", &src[offset..])
                    })
            };
            let id = find(terminal, RefRole::Redecl);
            let qualifier = find(start + "yaml::".len(), RefRole::Nns);
            // Get the destination independently. Even a caller with a
            // valid target must not separate a specialization from its primary.
            let extra = ast.symbols().intern("extra");
            let moved = ast
                .decls
                .ids()
                .find(|&d| ast.decls.get(d).name().as_ident() == Some(extra))
                .unwrap();
            let target = split.projected_owner(moved).unwrap();
            assert!(matches!(target, NsRef::New(_)));
            let projection = split.projected_ref_owner(qualifier);
            let plain = respell_admissible(&split, id, 1, target, false);
            let member = respell_member_declarator_admissible(&split, id, 1, target, Unrooted);
            if matches!(expected, Expected::PrimaryStays) {
                assert_eq!(projection, Err(RequalReason::QualifierUnstable));
                assert_eq!(plain, Err(RequalReason::QualifierUnstable));
                assert_eq!(member, Err(RequalReason::QualifierUnstable));
                return;
            }
            assert_eq!(projection, Ok(target));
            if matches!(expected, Expected::PlainOnly) {
                assert_eq!(plain, Ok(vec![acme, yaml]));
                assert_eq!(member, Err(RequalReason::DeclaratorId));
                return;
            }
            if let Expected::Refused(reason) = expected {
                assert_eq!(plain, Err(reason));
                assert_eq!(member, Err(reason));
                return;
            }
            let edit = member
                .unwrap_or_else(|why| panic!("{definition} at {compat}: {why:?}, plain {plain:?}"));
            assert_eq!(edit.namespace_prefix, [acme, yaml]);
            assert_eq!(plain, Ok(vec![acme, yaml]));
            let byte = |loc| usize::try_from(fe.sm.offset_of(loc).unwrap().1).unwrap();
            assert_eq!(byte(edit.declarator_id.lo), start);
            assert!(edit.trailing_return.is_none() && !edit.is_unchanged());
            let prefix = edit
                .namespace_prefix
                .iter()
                .map(|s| s.as_str(ast.symbols()))
                .collect::<Vec<_>>()
                .join("::");
            let mut image = src.clone();
            image.replace_range(start..start + 4, &prefix);
            image.insert_str(cut, "} } namespace acme { namespace yaml {\n");
            let image = image.replace("return yaml::", "return acme::yaml::");
            clang(&files, compat, &image, None);
        });
    }
}

/// [temp.expl.spec], [namespace.memdef].
#[test]
fn explicit_specialization_and_primary_move_together() {
    check(
        EXPLICIT,
        "int yaml::ScalarTraits<int>::f() { return 0; }",
        "yaml::ScalarTraits<int>::f()",
        Expected::Moves,
    );
}

/// [temp.spec.partial.member]. U and T denote equivalent parameters.
#[test]
fn member_of_a_partial_specialization_moves_with_its_primary() {
    check(
        "template<class T> struct ScalarTraits<T*> { static constexpr int k = 7; static int f(); };",
        "template<class U> int yaml::ScalarTraits<U*>::f() { return k; }",
        "yaml::ScalarTraits<int*>::f() - 7",
        Expected::Moves,
    );
}

/// [class.nest], [temp.expl.spec]. A nested class can be defined at namespace scope.
#[test]
fn nested_class_of_a_moved_specialization() {
    check(
        "template<> struct ScalarTraits<int> { static constexpr int k = 5; struct Nested; };",
        "struct yaml::ScalarTraits<int>::Nested { static int f() { return k; } };",
        "yaml::ScalarTraits<int>::Nested::f() - 5",
        Expected::Moves,
    );
}

/// [temp.expl.spec]. A specialization cannot follow the new namespace
/// when its primary stays in the old namespace.
#[test]
fn specialization_cannot_move_away_from_its_primary() {
    check(
        EXPLICIT,
        "int yaml::ScalarTraits<int>::f() { return 0; }",
        "yaml::ScalarTraits<int>::f()",
        Expected::PrimaryStays,
    );
}

/// [basic.lookup.unqual], [namespace.memdef]. The class and primary
/// agree but the unqualified function stays in `legacy::yaml`.
#[test]
fn moved_specialization_loses_a_body_binding() {
    check(
        EXPLICIT,
        "int yaml::ScalarTraits<int>::f() { return held(); }",
        "yaml::ScalarTraits<int>::f() - 1",
        Expected::Refused(RequalReason::QualifierUnstable),
    );
}

/// [temp.spec.partial.member], [temp.over.link]. A constraint needs
/// additional evidence beyond matching the canonical arguments.
#[test]
fn constrained_partial_is_not_an_ordinary_current_instantiation() {
    check(
        "template<class T> requires (sizeof(T) > 0) struct ScalarTraits<T*> { static int f(); };",
        "template<class U> requires (sizeof(U) > 0) int yaml::ScalarTraits<U*>::f() { return 0; }",
        "yaml::ScalarTraits<int*>::f()",
        Expected::Refused(RequalReason::MemberSpecialization),
    );
}

/// [class.static.data], [temp.expl.spec]. A data definition has the
/// same semantic owner as the declaration inside the specialization.
#[test]
fn moved_specialization_keeps_a_static_data_member() {
    check(
        "template<> struct ScalarTraits<int> { static int f; };",
        "int yaml::ScalarTraits<int>::f = 3;",
        "yaml::ScalarTraits<int>::f - 3",
        Expected::Moves,
    );
}

/// [basic.lookup.unqual], [temp.expl.spec]. Even though the member's
/// own template-id contains only int, its owner's definition uses held.
#[test]
fn moved_specialization_loses_an_argument_binding() {
    check(
        "template<> struct ScalarTraits<decltype(held())> { static int f(); };",
        "int yaml::ScalarTraits<int>::f() { return 0; }",
        "yaml::ScalarTraits<int>::f()",
        Expected::Refused(RequalReason::QualifierUnstable),
    );
}

/// [temp.param], [temp.spec.partial.member]. A type constraint on the
/// parameter is a separate obligation even without a requires-clause.
#[test]
fn constrained_type_parameter_of_a_partial_is_refused() {
    check(
        "template<class T> concept C = sizeof(T) > 0; template<C T> struct ScalarTraits<T*> { static int f(); };",
        "template<yaml::C U> int yaml::ScalarTraits<U*>::f() { return 0; }",
        "yaml::ScalarTraits<int*>::f()",
        Expected::Refused(RequalReason::MemberSpecialization),
    );
}

/// [temp.variadic], [temp.spec.partial.member]. A function type can
/// hide a pack expansion inside a single type argument.
#[test]
fn pack_parameter_of_a_partial_is_refused() {
    check(
        "template<class... T> struct ScalarTraits<void(T...)> { static int f(); };",
        "template<class... U> int yaml::ScalarTraits<void(U...)>::f() { return 0; }",
        "yaml::ScalarTraits<void(int, char)>::f()",
        Expected::Refused(RequalReason::MemberSpecialization),
    );
}

/// [temp.expl.spec], [class.nest]. Only Nested is explicitly specialized.
/// Its enclosing class is an implicit instantiation.
#[test]
fn explicit_member_class_specialization_of_an_instantiation_is_refused() {
    check(
        "template<class T> struct ScalarTraits { struct Nested { static int f() { return 7; } }; }; template<> struct ScalarTraits<int>::Nested;",
        "template<> struct yaml::ScalarTraits<int>::Nested { static int f() { return 0; } };",
        "yaml::ScalarTraits<int>::Nested::f()",
        Expected::PlainOnly,
    );
}
