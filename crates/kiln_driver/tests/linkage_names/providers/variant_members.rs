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

// A named subobject or base contributes no Ut_ group to its enclosing
// class. Check the individual operation independently of any group row.
fn inspect_operations(
    src: &str,
    owners: &[&str],
    operations: &[Operation],
    check: impl Fn(&TuLinkage, &LinkageEntity, bool) + Sync,
    also: impl Fn(&TuLinkage, bool) + Sync,
) {
    let dir = scratch::scratch("abi-indirect-subobject");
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
                for &owner in owners {
                    for &op in operations {
                        let mut rows = tu.entities.iter().filter(|e| {
                            e.qualified_name.rsplit_once("::").is_some_and(|(p, _)| p == owner)
                                && operation(fe.ast, e.decl) == op
                        });
                        let e =
                            rows.next().unwrap_or_else(|| panic!("{compat} {owner} {op:?}\n{src}"));
                        assert!(rows.next().is_none(), "duplicate {owner} {op:?}");
                        check(&tu, e, traced);
                    }
                }
                also(&tu, traced);
            }
        });
    }
}

fn for_operations(
    src: &str,
    owners: &[&str],
    operations: &[Operation],
    check: impl Fn(&TuLinkage, &LinkageEntity, bool) + Sync,
) {
    inspect_operations(src, owners, operations, check, |_, _| {});
}

pub(super) fn check_owner(
    src: &str,
    owner: &str,
    affected: &[Operation],
    also: impl Fn(&TuLinkage) + Sync,
) {
    inspect_operations(src, &[owner], affected, no_provider, |tu, traced| {
        // Ut_ functions appear only through this class's group.
        let class = owner.split('<').next().unwrap();
        unknown(tu, row(tu, class), traced);
        also(tu);
    });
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

const TRANSFERS: &[Operation] = &[CopyCtor, MoveCtor, CopyAssign, MoveAssign];
const INDIRECT: &str = include_str!("indirect-variants.cpp");
const TRIVIAL: &str = "struct Leaf { int v; };";

fn trivial_leaf() -> String {
    let (_, wrappers) = INDIRECT.split_once("struct W {").unwrap();
    format!("namespace legacy {{\n{TRIVIAL}\nstruct W {{{wrappers}")
}

fn no_provider(tu: &TuLinkage, e: &LinkageEntity, traced: bool) {
    assert_eq!(e.emission, Emission::Unknown(Unknown::AnonymousSubobject), "{e:?}");
    assert!(!e.defined_here, "{e:?}");
    unknown(tu, e, traced);
}

fn pattern(tu: &TuLinkage, e: &LinkageEntity, _: bool) {
    assert_eq!(e.emission, Emission::OnUse(super::OnUse::NotUserProvided), "{e:?}");
    assert!(e.defined_here && e.provider.is_some(), "{e:?}");
    assert_eq!(e.provider_kind, Some(super::Pattern));
    assert_eq!(e.provider_unit, tu.main_file);
    let symbols = e.symbols.as_deref().unwrap();
    assert!(!symbols.is_empty());
    for s in symbols {
        assert_eq!(s.emission, e.emission);
        assert!(s.defined_here);
        assert_eq!(s.provider, e.provider);
        assert_eq!(s.provider_kind, e.provider_kind);
        assert_eq!(s.provider_unit, e.provider_unit);
    }
}

// [dcl.fct.def.default]/5. Defaulted on its first declaration is not
// user-provided, even though the declaration has a written location.
#[test]
fn defaulted_anonymous_operations_are_uncertain() {
    uncertain(INDIRECT, TRANSFERS);
    for_operations(&trivial_leaf(), &["legacy::W"], TRANSFERS, pattern);
}

// [class.copy.ctor]/10 and [class.copy.assign]. A direct base, a
// non-static data member and each element of a member array are
// potentially constructed subobjects. Deep reaches B through all three.
#[test]
fn uncertainty_reaches_bases_named_members_and_arrays() {
    let owners = ["legacy::D", "legacy::H", "legacy::A", "legacy::Mixed", "legacy::Deep"];
    for_operations(INDIRECT, &owners, TRANSFERS, no_provider);
    for_operations(&trivial_leaf(), &owners, TRANSFERS, pattern);
}

// [class.copy.ctor]/8, [class.copy.assign]/4. A leaf with only a
// declared copy constructor selects that copy for an rvalue too.
#[test]
fn indirect_copy_only_leaf_can_affect_a_move() {
    let src = trivial_leaf().replace(TRIVIAL, "struct Leaf { Leaf(); Leaf(const Leaf&); int v; };");
    for_operations(
        &src,
        &["legacy::W", "legacy::D", "legacy::H"],
        &[CopyCtor, MoveCtor],
        no_provider,
    );
}

// WP-5373, [class.copy.ctor], [class.copy.assign]. Keep the real
// by-value ABI use. Kiln's ABI choice does not justify a provider.
#[test]
fn indirect_move_abi_is_not_certified() {
    let src = include_str!("variant-move.cpp").replace(
        "struct W { struct { union { NM a; int x; }; int y; }; };",
        "struct B { union { union { NM a; int x; }; int y; }; int z; };\nstruct D : B { int k; };",
    ).replace('W', "D");
    for_operations(&src, &["legacy::D"], &[MoveCtor, MoveAssign], no_provider);
    for_operations(&src, &["legacy::D"], &[CopyCtor, CopyAssign], pattern);
}

// [over.ics.ref], [class.copy.ctor], [class.copy.assign]. L's
// implicit copy cannot bind to its volatile subobject.
#[test]
fn volatile_class_member_disables_all_copy_and_move_providers() {
    let src = "namespace legacy { struct L { int v; };
struct W { struct { volatile L a; int x; }; };
bool probe() { return __is_constructible(W, const W&) + __is_constructible(W, W&&)
    + __is_assignable(W&, const W&) + __is_assignable(W&, W&&); } }";
    uncertain(src, TRANSFERS);
    for_operations(&src.replace("volatile L", "L"), &["legacy::W"], TRANSFERS, pattern);
}

// [dcl.fct.def.delete], [dcl.fct.def.default]. Neither an explicit
// deletion nor an independent user body delegates to B::operator=.
#[test]
fn independent_assignment_and_explicit_deletion_keep_their_own_answers() {
    let src = format!(
        "{INDIRECT}
namespace legacy {{
struct User {{ B b; User& operator=(const User&); }};
User& User::operator=(const User&) {{ return *this; }}
struct Deleted {{ B b; Deleted& operator=(const Deleted&) = delete; }};
}}"
    );
    for_operations(&src, &["legacy::Deleted"], &[CopyAssign], |_, e, _| deleted(e));
    for_operations(&src, &["legacy::User"], &[CopyAssign], |tu, e, _| {
        assert_eq!(e.provider_kind, Some(super::Definition));
        assert_eq!(e.provider_unit, tu.main_file);
        assert!(e.defined_here);
        assert_eq!(
            e.provider.as_ref().unwrap().offset as usize,
            src.find("operator=(const User&) {").unwrap()
        );
        let [s] = e.symbols.as_deref().unwrap() else { panic!("{e:?}") };
        assert!(s.defined_here);
        assert_eq!(s.provider, e.provider);
        assert_eq!(s.provider_kind, e.provider_kind);
        assert_eq!(s.provider_unit, tu.main_file);
    });
}

fn comparison_records(src: &str, check: impl Fn(&TuLinkage, bool) + Sync) {
    let dir = scratch::scratch("abi-defaulted-comparison");
    let path = dir.join("unit.cpp");
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, None, &[], |fe| {
            check(&linkage_names(fe, None), false);
            check(&attributed_linkage_names(fe, None), true);
        });
    }
}

/// [class.compare.default]/2. The union can change which constrained
/// overload is viable. No spelling from this definition is certified.
#[test]
fn defaulted_comparison_through_anonymous_struct_has_no_provider() {
    let src = "namespace legacy {
        struct S { struct { union { int a; float f; }; int y; };
                   bool operator==(const S&) const = default; };
        template<class T> int eq(const T& a, const T& b) requires requires { a == b; }
            { return a == b ? 1 : 2; }
        template<class T> int eq(const T&, const T&) { return 3; }
        int use(const S& x, const S& y) { return eq(x, y); }
    }";
    comparison_records(src, |tu, traced| {
        no_provider(tu, row(tu, "legacy::S::operator=="), traced);
    });
    let direct = src.replace(
        "struct { union { int a; float f; }; int y; };",
        "union { int a; float f; }; int y;",
    );
    comparison_records(&direct, |tu, _| deleted(row(tu, "legacy::S::operator==")));
}

/// [class.eq], [class.compare.default]. A missing definition is also
/// observable with no union at all. Follow bases and array elements.
#[test]
fn comparison_reaches_anonymous_fields_through_named_subobjects() {
    let src = "namespace legacy {
        struct S { struct { int a; int y; }; bool operator==(const S&) const = default; };
        struct D : S { bool operator==(const D&) const = default; };
        struct H { S s[2]; bool operator==(const H&) const = default; };
        struct F { struct { int a; }; friend bool operator==(const F&, const F&) = default; };
        bool use(const S& x, const S& y) { return x == y; }
    }";
    let check = |tu: &TuLinkage, traced| {
        for name in [
            "legacy::S::operator==",
            "legacy::D::operator==",
            "legacy::H::operator==",
            "legacy::operator==",
        ] {
            no_provider(tu, row(tu, name), traced);
        }
    };
    comparison_records(src, check);
    let nested = src
        .replace(
            "struct { int a; int y; };",
            "struct { struct { union { int a; float f; }; }; int y; };",
        )
        .replace("return x == y;", "return false;");
    comparison_records(&nested, check);
}

/// [class.spaceship], [class.compare.secondary]. Include the implicitly
/// declared equality operator and each explicitly defaulted rewrite.
#[test]
fn three_way_and_secondary_comparisons_have_no_anonymous_provider() {
    let src = "#include <compare>
        namespace legacy {
        struct S { struct { union { int a; float f; }; int y; };
            auto operator<=>(const S&) const = default;
            bool operator!=(const S&) const = default;
            bool operator<(const S&) const = default;
            bool operator<=(const S&) const = default;
            bool operator>(const S&) const = default;
            bool operator>=(const S&) const = default;
        }; }";
    comparison_records(src, |tu, traced| {
        for op in ["<=>", "==", "!=", "<", "<=", ">", ">="] {
            no_provider(tu, row(tu, &format!("legacy::S::operator{op}")), traced);
        }
    });
}

/// [class.eq], [dcl.fct.def.default]. A named subobject with a known
/// comparison, and a handwritten body on an anonymous owner, still emit.
#[test]
fn comparison_provider_controls_match_the_object() {
    super::with_bindings(
        "namespace legacy {
        struct A { int a; int y; bool operator==(const A&) const = default; };
        struct S { A a; bool operator==(const S&) const = default; };
        struct U { struct { int a; }; bool operator==(const U& o) const { return a == o.a; } };
        bool use(const S& x, const S& y, const U& u, const U& v) { return x == y && u == v; }
    }",
        |tu, bindings| {
            for name in ["legacy::S::operator==", "legacy::U::operator=="] {
                let e = row(tu, name);
                assert_eq!(e.provider_kind, Some(super::Pattern));
                assert!(e.defined_here && e.provider.is_some());
                assert_eq!(e.provider_unit, tu.main_file);
                assert_eq!(bindings.get(e.symbols.as_ref().unwrap()[0].name.as_ref()), Some(&'W'));
            }
        },
    );
}

/// [dcl.fct.def.default], [class.compare.default]. A user-provided
/// out-of-line default need not supply a definition for this operator.
/// The constrained call also keeps the program valid without one.
#[test]
fn out_of_line_defaulted_equality_with_anonymous_fields_is_uncertain() {
    for fields in ["struct { int b; };", "struct { struct { int b; }; int c; };"] {
        let src = format!(
            "namespace legacy {{
            template<class X> int p_eq(const X& a, const X& b)
                requires requires {{ a == b; }} {{ return (a == b) ? 1 : 2; }}
            template<class X> int p_eq(const X&, const X&) {{ return 3; }}
            struct T {{ int a; {fields} bool operator==(const T&) const; }};
            bool T::operator==(const T&) const = default;
            int use(const T& a, const T& b) {{ return p_eq(a, b); }}
        }}"
        );
        comparison_records(&src, |tu, traced| {
            no_provider(tu, row(tu, "legacy::T::operator=="), traced);
        });
    }
}

/// [class.spaceship], [class.compare.secondary], [class.friend].
#[test]
fn out_of_line_defaulted_comparison_kinds_have_no_anonymous_provider() {
    let src = "#include <compare>
        namespace legacy {
        struct T { int a; struct { int b; };
            auto operator<=>(const T&) const;
            bool operator==(const T&) const;
        };
        auto T::operator<=>(const T&) const = default;
        bool T::operator==(const T&) const = default;
        struct F { int a; struct { int b; }; friend bool operator==(const F&, const F&); };
        bool operator==(const F&, const F&) = default;
        struct N { int a; struct { int b; };
            bool operator==(const N&) const;
            bool operator!=(const N&) const;
        };
        bool N::operator==(const N&) const = default;
        bool N::operator!=(const N&) const = default;
    }";
    comparison_records(src, |tu, traced| {
        for name in [
            "legacy::T::operator<=>",
            "legacy::T::operator==",
            "legacy::operator==",
            "legacy::N::operator==",
            "legacy::N::operator!=",
        ] {
            no_provider(tu, row(tu, name), traced);
        }
    });
}

/// [temp.inst]. The class specialization can inherit an out-of-line
/// default even when its member has no separate body in the record.
#[test]
fn out_of_line_defaulted_template_comparison_needs_a_proven_provider() {
    let src = "namespace legacy {
        template<class U> struct W { U a; struct { int b; }; bool operator==(const W&) const; };
        template<class U> bool W<U>::operator==(const W&) const = default;
        template<> bool W<char>::operator==(const W&) const { return true; }
        static_assert(sizeof(W<long>) > 0);
        bool use(const W<int>& a, const W<int>& b) { return a == b; }
    }";
    comparison_records(src, |tu, traced| {
        no_provider(tu, row(tu, "legacy::W<int>::operator=="), traced);
        no_provider(tu, row(tu, "legacy::W<long>::operator=="), traced);
        let written = row(tu, "legacy::W<char>::operator==");
        assert_eq!(written.provider_kind, Some(super::Definition));
        assert!(written.defined_here);
    });
}

/// [class.compare.default]. Use the same conservative rule for indirect
/// subobjects, even when both compilers emit a strong definition.
#[test]
fn out_of_line_defaulted_comparison_follows_bases_and_arrays() {
    for owner in [
        "struct T : B { int a; bool operator==(const T&) const; };",
        "struct T { int a; B data[2]; bool operator==(const T&) const; };",
    ] {
        let src = format!(
            "namespace legacy {{
            struct B {{ struct {{ int b; }}; bool operator==(const B&) const = default; }};
            {owner}
            bool T::operator==(const T&) const = default;
            bool use(const T& x, const T& y) {{ return x == y; }}
        }}"
        );
        comparison_records(&src, |tu, traced| {
            no_provider(tu, row(tu, "legacy::T::operator=="), traced);
        });
    }
}

#[test]
fn out_of_line_defaulted_comparison_without_anonymous_fields_is_a_definition() {
    super::with_bindings(
        "namespace legacy {
        struct T { int a; int b; bool operator==(const T&) const; };
        bool T::operator==(const T&) const = default;
    }",
        |tu, bindings| {
            let e = row(tu, "legacy::T::operator==");
            assert_eq!(e.provider_kind, Some(super::Definition));
            assert!(e.provider.is_some() && e.defined_here);
            assert_eq!(e.provider_unit, tu.main_file);
            let [s] = e.symbols.as_deref().unwrap() else { panic!("{e:?}") };
            assert_eq!(bindings.get(s.name.as_ref()), Some(&'T'));
        },
    );
}

/// [class.friend]. A prior declaration can put the first declaration
/// outside the class even though the comparison is a friend.
#[test]
fn out_of_line_defaulted_friend_with_prior_namespace_declaration() {
    let src = "namespace legacy {
        struct F;
        bool operator==(const F&, const F&);
        struct F { int a; struct { int b; }; friend bool operator==(const F&, const F&); };
        bool operator==(const F&, const F&) = default;
    }";
    comparison_records(src, |tu, traced| {
        no_provider(tu, row(tu, "legacy::operator=="), traced);
    });
}

fn check_anonymous_nm_parity(
    label: &str,
    src: &str,
    expect_deleted_superset: bool,
    must_emit_anon: Option<&str>,
) {
    use std::collections::BTreeSet;
    let dir = scratch::scratch(&format!("abi-anon-parity-{label}"));
    let path = dir.join("unit.cpp");
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, None, &[], |fe| {
            let tu = attributed_linkage_names(fe, None);
            let mut recorded = BTreeSet::<String>::new();
            for e in &tu.entities {
                for s in e.symbols.iter().flatten() {
                    recorded.insert(s.name.to_string());
                }
            }
            let mut anon_potential = BTreeSet::<String>::new();
            for u in tu.undetermined() {
                if let Some(names) = &u.original_names {
                    for name in names.iter() {
                        recorded.insert(name.to_string());
                        if u.cause == AttributionUnknown::SymbolSet(CAUSE) {
                            anon_potential.insert(name.to_string());
                        }
                    }
                }
            }
            assert!(!anon_potential.is_empty(), "{label} compat={compat}: no anon spellings");

            let check_obj = |compiler: &str, args: &[&str]| {
                let obj = dir.join(format!("{compiler}-{compat}.o"));
                let mut cmd = super::Command::new(compiler);
                cmd.args(args).args(["-std=c++20", "-O0", "-c"]).arg(&path).arg("-o").arg(&obj);
                super::run(&mut cmd);
                let syms = super::nm(&obj);
                let mut anon_emitted = 0usize;
                for (name, binding) in &syms {
                    if *binding == 'U'
                        || name.starts_with("DW.ref.")
                        || name.starts_with("GCC_except_table")
                        || name == "__clang_call_terminate"
                    {
                        continue;
                    }
                    assert!(
                        recorded.contains(name),
                        "{label} compat={compat} {compiler}: emitted symbol {name} ({binding}) missing from recorded set"
                    );
                    if anon_potential.contains(name) {
                        anon_emitted += 1;
                    }
                }
                if expect_deleted_superset {
                    assert_eq!(
                        anon_emitted, 0,
                        "{label} compat={compat} {compiler}: deleted defaulted ops should emit no symbol"
                    );
                } else {
                    assert!(
                        anon_emitted > 0,
                        "{label} compat={compat} {compiler}: expected emitted AnonymousSubobject symbol in nm"
                    );
                }
                if let Some(required) = must_emit_anon {
                    assert!(
                        syms.get(required).is_some_and(|b| *b != 'U'),
                        "{label} compat={compat} {compiler}: expected {required} in nm"
                    );
                    assert!(
                        anon_potential.contains(required),
                        "{label} compat={compat} {compiler}: expected {required} in original_names"
                    );
                }
            };

            let compat_flag = format!("-fclang-compat={compat}");
            check_obj(env!("CARGO_BIN_EXE_kiln"), &[&compat_flag]);
            let native = format!("clang++-{compat}");
            if super::Command::new(&native).arg("--version").output().is_ok() {
                check_obj(&native, &[]);
            }
        });
    }
}

/// WP-5382. Every defined ABI symbol emitted by `kiln` and `clang++` for
/// anonymous-subobject wrappers (both deleted-defaulted and emitted
/// non-deleted shapes, and `std::variant<int, std::string>`) must appear
/// identically in the union of exact `e.symbols` and conservative
/// `u.original_names` potential spellings.
#[test]
fn anonymous_subobject_potential_spellings_cover_emitted_symbols() {
    check_anonymous_nm_parity(
        "repro1-deleted",
        "\
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace fixed {
  struct W { union { NT a; int x; }; };
  int use(W *w) { return w->x; }
}
namespace legacy { int i = 1; }
",
        true,
        None,
    );
    check_anonymous_nm_parity(
        "repro1-emitted",
        "\
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace fixed {
  struct W { struct { NT a; int x; }; };
  int use(W *w) { W copy(*w); return copy.x; }
}
namespace legacy { int i = 1; }
",
        false,
        None,
    );
    check_anonymous_nm_parity(
        "repro2-variant",
        "\
#include <variant>
#include <string>
namespace legacy { int i = 1; }
int f(std::variant<int, std::string> v) { return (int)v.index() + legacy::i; }
int g() { std::variant<int, std::string> v(std::in_place_index<0>, 7); return f(v); }
",
        false,
        None,
    );
    check_anonymous_nm_parity(
        "repro2-variant-default-ctor",
        "\
#include <variant>
#include <string>
std::variant<int, std::string> make() { return {}; }
",
        false,
        Some(
            "_ZNSt7variantIJiNSt7__cxx1112basic_stringIcSt11char_traitsIcESaIcEEEEEC2EvQ26is_default_constructible_vINSt9_Nth_typeILm0EJDpT_EE4typeEE",
        ),
    );
}
