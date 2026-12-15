//! WP-5359. [class.union.anon], [class.copy.ctor], [class.copy.assign].
//! Provider evidence must not depend on the compiler's deletion or ABI
//! choice for a non-trivial anonymous subobject.
use super::{
    Emission, TuLinkage, attributed_linkage_names, linkage_names, parse, row, scratch,
    variants::deleted,
};
use kiln_ast::{Ast, DeclId, decl::DeclKind, types::TypeView};
use kiln_driver::{
    LinkageEntity,
    linkage_names::{AttributionUnknown, LinkageUnknown, Unknown},
};

const CAUSE: LinkageUnknown = LinkageUnknown::Emission(Unknown::AnonymousSubobject);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Operation {
    DefaultCtor,
    CopyCtor,
    MoveCtor,
    CopyAssign,
    MoveAssign,
    Dtor,
}
use Operation::{CopyAssign, CopyCtor, DefaultCtor, Dtor, MoveAssign, MoveCtor};

// Select the overload from the AST, independently of the ABI names that
// the record is expected to withhold.
fn operation(ast: &Ast, id: DeclId) -> Operation {
    let function = ast.decls.function(id).unwrap();
    let param = ast.lists.iter::<DeclId>(function.params).next();
    let kind = ast.decls.get(id).kind();
    let Some(param) = param else {
        return match kind {
            DeclKind::CXXDestructor => Dtor,
            DeclKind::CXXConstructor => DefaultCtor,
            _ => panic!("unexpected member {id:?}"),
        };
    };
    match (kind, ast.types.canonical_view(ast.decls.get(param).ty().unwrap())) {
        (DeclKind::CXXConstructor, TypeView::LValueRef(_)) => CopyCtor,
        (DeclKind::CXXConstructor, TypeView::RValueRef(_)) => MoveCtor,
        (DeclKind::CXXMethod, TypeView::LValueRef(_)) => CopyAssign,
        (DeclKind::CXXMethod, TypeView::RValueRef(_)) => MoveAssign,
        _ => panic!("unexpected member {id:?}"),
    }
}

fn unknown(tu: &TuLinkage, e: &LinkageEntity, traced: bool) {
    assert_eq!(e.symbols, Err(CAUSE), "{e:?}");
    assert!(e.provider.is_none() && e.provider_kind.is_none() && e.provider_unit.is_none());
    if traced {
        assert!(
            tu.undetermined().iter().any(|u| {
                tu.entities[u.entity].decl == e.decl
                    && u.symbol.is_none()
                    && u.cause == AttributionUnknown::SymbolSet(CAUSE)
            }),
            "{e:?}"
        );
    }
}

pub(super) fn check_owner(
    src: &str,
    owner: &str,
    affected: &[Operation],
    also: impl Fn(&TuLinkage) + Sync,
) {
    let dir = scratch::scratch("abi-provider-uncertain");
    let path = dir.join("unit.cpp");
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, None, &[], |fe| {
            for traced in [false, true] {
                let tu = if traced {
                    attributed_linkage_names(fe, None)
                } else {
                    linkage_names(fe, None)
                };
                // Ut_ functions appear only through this class's group.
                let class = owner.split('<').next().unwrap();
                unknown(&tu, row(&tu, class), traced);
                for &op in affected {
                    let mut members = tu.entities.iter().filter(|e| {
                        e.qualified_name
                            .rsplit_once("::")
                            .is_some_and(|(parent, _)| parent == owner)
                            && operation(fe.ast, e.decl) == op
                    });
                    let member =
                        members.next().unwrap_or_else(|| panic!("{compat} {owner} {op:?}\n{src}"));
                    assert!(members.next().is_none(), "duplicate {owner} {op:?}");
                    assert_eq!(member.emission, Emission::Unknown(Unknown::AnonymousSubobject));
                    assert!(!member.defined_here, "{member:?}");
                    unknown(&tu, member, traced);
                }
                also(&tu);
            }
        });
    }
}

pub(super) fn uncertain(src: &str, affected: &[Operation]) {
    check_owner(src, "legacy::W", affected, |_| {});
}

#[test]
fn direct_and_nested_anonymous_variants_do_not_supply_providers() {
    check_owner(include_str!("deleted.cpp"), "legacy::W", &[CopyCtor, MoveCtor, Dtor], |tu| {
        // This separate named union has no anonymous member.
        let mut count = 0;
        for entry in tu.entities.iter().filter(|e| e.qualified_name.as_ref() == "legacy::U::U") {
            deleted(entry);
            count += 1;
        }
        assert_eq!(count, 2);
    });
    uncertain(include_str!("variant-copy.cpp"), &[CopyCtor, MoveCtor]);
    uncertain(include_str!("variant-assignment.cpp"), &[CopyAssign, MoveAssign]);
    for class in ["legacy::Bad", "legacy::Good"] {
        check_owner(
            include_str!("operations.cpp"),
            class,
            &[CopyCtor, MoveCtor, CopyAssign, MoveAssign],
            |_| {},
        );
    }
}

#[test]
fn move_only_risk_is_not_hidden_by_a_trivial_copy() {
    let src = include_str!("variant-move.cpp");
    // The anonymous struct and nested-union shapes can disagree about
    // whether a move even has a callable entry point (WP-5373).
    for fields in [
        "struct { union { NM a; int x; }; int y; };",
        "union { union { NM a; int x; }; int y; }; int z;",
        "struct { union { struct { NM a; int x; }; }; }; int z;",
        "struct { struct { union { NM a; int x; }; }; }; int z;",
        "union { struct { union { NM a; int x; }; }; }; int z;",
        "union { union { struct { NM a; int x; }; }; }; int z;",
    ] {
        uncertain(
            &src.replace("struct { union { NM a; int x; }; int y; };", fields),
            &[MoveCtor, MoveAssign],
        );
    }
}

#[test]
fn cv_and_reference_members_withhold_the_affected_operations() {
    for field in ["const int c", "int& r"] {
        // Request both assignments without asserting the trait's value.
        let src = format!(
            "namespace legacy {{ struct W {{ struct {{ {field}; int y; }}; }}; bool probe() {{ return __is_assignable(W&, const W&); }} }}"
        );
        uncertain(&src, &[CopyAssign, MoveAssign]);
    }
    uncertain(
        "namespace legacy { struct W { struct { int&& r; int y; }; }; int use(W *p) { W c(*p); return c.y; } }",
        &[DefaultCtor, CopyCtor, CopyAssign, MoveAssign],
    );
    uncertain(
        "namespace legacy { struct W { union { const int m; int x; }; int z; }; void f(W &a, const W &b) { a = b; } }",
        &[CopyAssign, MoveAssign],
    );
}

#[test]
fn instantiated_anonymous_variant_uses_the_concrete_member_type() {
    let src = "namespace legacy { struct NT { NT(); NT(const NT&); int v; };
template<class T> struct W { struct { union { T a; int x; }; int y; }; };
int use(W<NT> *p) { W<NT> c(*p); return c.y; } }";
    check_owner(src, "legacy::W<NT>", &[CopyCtor, MoveCtor], |_| {});
}

// [class.copy.ctor]/8. A const element cannot use the trivial T(T&&).
// Removing the qualifier makes precisely that move available.
#[test]
fn array_elements_can_select_the_copy_even_for_a_move() {
    let src = "namespace legacy { struct T { T(const T&); T(T&&) = default; int x; };
struct W { struct { const T a[2]; int x; }; };
void f(W& w) { W m(static_cast<W&&>(w)); } }";
    uncertain(src, &[CopyCtor, MoveCtor]);
    check_owner(&src.replace("const T a", "T a"), "legacy::W", &[CopyCtor], |tu| {
        let move_entry = tu
            .entities
            .iter()
            .find(|e| {
                e.qualified_name.as_ref() == "legacy::W::W"
                    && e.symbols
                        .as_deref()
                        .is_ok_and(|xs| xs.iter().any(|s| s.name.as_ref() == "_ZN6legacy1WC2EOS0_"))
            })
            .unwrap();
        assert_eq!(move_entry.provider_kind, Some(super::Pattern));
    });
}

#[test]
fn deleted_assignment_is_uncertain_even_when_trivial() {
    let src = "namespace legacy { struct T { T& operator=(const T&) = delete; int x; };
struct W { union { T a; int x; }; };
bool f() { return __is_assignable(W&, const W&); } }";
    uncertain(src, &[CopyAssign, MoveAssign]);
}
