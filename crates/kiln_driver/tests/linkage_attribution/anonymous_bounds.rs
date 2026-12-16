//! WP-5382. [class.union.anon], [class.copy.ctor], [class.copy.assign].
//! Conservative dependency bounds and potential ABI spellings for
//! `Emission::Unknown(Unknown::AnonymousSubobject)` entities and groups.
use super::{DeclName, compare, parse, parse_with_standard};
use kiln_ast::{Ast, DeclId};
use kiln_driver::linkage_names::{Emission, LinkageUnknown, Unknown};
use kiln_driver::{
    AttributionUnknown, DeclIdentityMove, DependencyBound, DependencyMatches, NamespaceRename,
    TuLinkage, Undetermined, attributed_linkage_names, attributed_linkage_names_after_move,
    decl_identity_key, linkage_names,
};

const MOVE: NamespaceRename<'static> = NamespaceRename { from: &["legacy"], to: &["acme"] };
const ANON_CAUSE: AttributionUnknown =
    AttributionUnknown::SymbolSet(LinkageUnknown::Emission(Unknown::AnonymousSubobject));

fn lookup(ast: &Ast, ctx: DeclId, name: &str) -> DeclId {
    ast.lookup_local(ctx, DeclName::ident(ast.symbols().get(name).unwrap())).single().unwrap()
}

fn anon_rows(tu: &TuLinkage) -> Vec<&Undetermined> {
    tu.undetermined().iter().filter(|u| u.cause == ANON_CAUSE).collect()
}

fn assert_certified_with_names(tu: &TuLinkage, u: &Undetermined, normalized: bool) {
    assert_eq!(u.cause, ANON_CAUSE, "{u:?}");
    assert!(u.symbol.is_none(), "{u:?}");
    assert!(matches!(u.original_keys, DependencyBound::Certified(_)), "{u:?}");
    assert!(matches!(u.projected_keys, DependencyBound::Certified(_)), "{u:?}");
    assert!(u.original_names.as_ref().is_some_and(|names| !names.is_empty()), "{u:?}");
    if normalized {
        assert!(u.projected_names.is_none(), "{u:?}");
    } else {
        assert_eq!(u.projected_names, u.original_names, "{u:?}");
    }
    let e = &tu.entities[u.entity];
    assert_eq!(e.symbols, Err(LinkageUnknown::Emission(Unknown::AnonymousSubobject)), "{e:?}");
    if e.emission == Emission::Unknown(Unknown::AnonymousSubobject) {
        assert!(e.provider.is_none() && e.provider_kind.is_none() && e.provider_unit.is_none());
        assert!(!e.defined_here, "{e:?}");
    }
}

/// [class.union.anon], [class.copy.ctor], [class.dtor]. An untouched wrapper
/// with an anonymous union of a non-trivial member keeps its uncertain
/// emission/symbols contract while certifying conservative bounds and
/// potential ABI spellings (including deleted defaulted operations that emit
/// no symbol), so an unrelated namespace move returns `Complete`.
#[test]
fn untouched_anonymous_union_wrapper_certifies_and_excludes_unrelated_move() {
    let src = "\
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace fixed {
  struct W { union { NT a; int x; }; };
  int use(W *w) { return w->x; }
}
namespace legacy { int i = 1; }
";
    parse(src, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let acme_key = decl_identity_key(ast, fe.sm, legacy, Some(MOVE)).unwrap();
        let fixed = lookup(ast, ast.tu, "fixed");
        let fixed_w = lookup(ast, fixed, "W");
        let fixed_key = decl_identity_key(ast, fe.sm, fixed, None).unwrap();
        let fixed_w_key = decl_identity_key(ast, fe.sm, fixed_w, None).unwrap();

        let before = attributed_linkage_names(fe, None);
        let projected = attributed_linkage_names(fe, Some(MOVE));
        let plan = DeclIdentityMove::new(ast, fe.sm, MOVE, &[legacy], &[]).unwrap();
        let moved = attributed_linkage_names_after_move(fe, &plan);

        for (tu, normalized) in [(&before, false), (&projected, true), (&moved, true)] {
            let rows = anon_rows(tu);
            assert_eq!(rows.len(), 4, "expected W group + copy/move/dtor: {rows:?}");
            for u in &rows {
                assert_certified_with_names(tu, u, normalized);
                let e = &tu.entities[u.entity];
                assert!(e.provider.is_none(), "{e:?}");
                assert!(u.original_keys.may_depend_on(&[&fixed_key]));
                assert!(u.original_keys.may_depend_on(&[&fixed_w_key]));
                assert!(!u.original_keys.may_depend_on(&[&legacy_key]));
                assert!(!u.projected_keys.may_depend_on(&[&acme_key]));
            }
            assert!(
                matches!(tu.symbols_depending_on(&[&legacy_key]), DependencyMatches::Complete(_)),
                "{:?}",
                tu.symbols_depending_on(&[&legacy_key])
            );
            compare(tu, &[&legacy_key]);
        }

        // Superset contract: deleted defaulted operations emit no symbol, yet
        // record their potential Itanium ABI spellings as conservative evidence.
        let mut recorded: Vec<&str> = anon_rows(&before)
            .into_iter()
            .flat_map(|u| u.original_names.as_deref().unwrap().iter().map(AsRef::as_ref))
            .collect();
        recorded.sort_unstable();
        for potential in [
            "_ZN5fixed1WC1ERKS0_",
            "_ZN5fixed1WC2ERKS0_",
            "_ZN5fixed1WC1EOS0_",
            "_ZN5fixed1WC2EOS0_",
            "_ZN5fixed1WD1Ev",
            "_ZN5fixed1WD2Ev",
            "_ZN5fixed1WUt_C1ERKS1_",
            "_ZN5fixed1WUt_D1Ev",
        ] {
            assert!(
                recorded.binary_search(&potential).is_ok(),
                "missing potential spelling {potential} in {recorded:?}"
            );
        }

        // Plain non-attributed linkage_names keeps the exact WP-5359 contract:
        // potential spellings are recorded when mangling succeeds, while bounds
        // stay Uncertified without a NameTrace.
        let unattributed = linkage_names(fe, None);
        for u in anon_rows(&unattributed) {
            assert_eq!(u.original_keys, DependencyBound::Uncertified);
            assert_eq!(u.projected_keys, DependencyBound::Uncertified);
            assert!(u.original_names.as_ref().is_some_and(|n| !n.is_empty()));
        }
    });
}

/// [variant.variant], [class.union.anon]. Standard `std::variant<int, std::string>`
/// storage and special-member groups—including C++20's constrained defaulted
/// `variant()` constructor—certify with zero uncertified `AnonymousSubobject`
/// rows and exclude unrelated namespace moves at both C++17 and C++20.
#[test]
fn std_variant_untouched_storage_and_special_members_certify() {
    let src = "\
#include <variant>
#include <string>
namespace legacy { int i = 1; }
int f(std::variant<int, std::string> v) { return (int)v.index() + legacy::i; }
";
    for standard in ["c++17", "c++20"] {
        parse_with_standard(src, standard, true, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
            let acme_key = decl_identity_key(ast, fe.sm, legacy, Some(MOVE)).unwrap();

            let before = attributed_linkage_names(fe, None);
            let projected = attributed_linkage_names(fe, Some(MOVE));

            for (tu, normalized) in [(&before, false), (&projected, true)] {
                let mut variadic_union_certified = 0usize;
                let mut default_ctor_certified = 0usize;
                for u in anon_rows(tu) {
                    let e = &tu.entities[u.entity];
                    assert_certified_with_names(tu, u, normalized);
                    assert!(!u.original_keys.may_depend_on(&[&legacy_key]), "{standard}: {e:?}");
                    assert!(!u.projected_keys.may_depend_on(&[&acme_key]), "{standard}: {e:?}");
                    if e.qualified_name.contains("_Variadic_union") {
                        variadic_union_certified += 1;
                    }
                    if e.qualified_name.ends_with("::variant")
                        && ast.decls.function(e.decl).is_some_and(|f| ast.lists.len(f.params) == 0)
                    {
                        default_ctor_certified += 1;
                    }
                }
                if standard == "c++20" {
                    assert!(
                        variadic_union_certified > 0,
                        "expected certified _Variadic_union rows in C++20 std::variant"
                    );
                    assert_eq!(
                        default_ctor_certified, 1,
                        "expected constrained C++20 variant() default ctor to certify"
                    );
                }
            }
        });
    }
}

/// [variant.variant], [class.union.anon]. `std::variant<int, NT>` certifies
/// every row and answers `DependencyMatches::Complete` for an unrelated
/// namespace move at both `-std=c++17` and `-std=c++20` (compat 19 & 22).
#[test]
fn std_variant_nontrivial_member_certifies_complete_at_cpp17_and_cpp20() {
    let src = "\
#include <variant>
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace legacy { int i = 1; }
int f(std::variant<int, NT> v) { return (int)v.index() + legacy::i; }
";
    for standard in ["c++17", "c++20"] {
        parse_with_standard(src, standard, true, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
            let acme_key = decl_identity_key(ast, fe.sm, legacy, Some(MOVE)).unwrap();
            let projected = attributed_linkage_names(fe, Some(MOVE));

            let mut variadic_union_certified = 0usize;
            for u in anon_rows(&projected) {
                let e = &projected.entities[u.entity];
                assert_certified_with_names(&projected, u, true);
                assert!(!u.original_keys.may_depend_on(&[legacy_key.as_ref()]), "{e:?}");
                assert!(!u.projected_keys.may_depend_on(&[acme_key.as_ref()]), "{e:?}");
                if e.qualified_name.contains("_Variadic_union") {
                    variadic_union_certified += 1;
                }
            }
            if standard == "c++20" {
                assert!(variadic_union_certified > 0);
            }
            assert!(
                matches!(
                    projected.symbols_depending_on(&[legacy_key.as_ref()]),
                    DependencyMatches::Complete(_)
                ),
                "{standard}: {:?}",
                projected.symbols_depending_on(&[legacy_key.as_ref()])
            );
        });
    }
}

/// [class.union.anon], [temp.spec]. Moving the enclosing wrapper itself or a
/// template argument naming a moved member type keeps `legacy` in
/// `original_keys` and `acme` in `projected_keys` so reverse queries never
/// certify away affected potential spellings.
#[test]
fn moving_wrapper_or_template_member_type_keeps_bounds_dependent() {
    // 1. Moving the wrapper `legacy::W -> acme::W`.
    let move_wrapper = "\
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace legacy {
  struct W { union { NT a; int x; }; };
  int use(W *w) { return w->x; }
}
";
    parse(move_wrapper, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let w = lookup(ast, legacy, "W");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let acme_key = decl_identity_key(ast, fe.sm, legacy, Some(MOVE)).unwrap();
        let w_orig = decl_identity_key(ast, fe.sm, w, None).unwrap();
        let w_proj = decl_identity_key(ast, fe.sm, w, Some(MOVE)).unwrap();

        let projected = attributed_linkage_names(fe, Some(MOVE));
        let rows = anon_rows(&projected);
        assert_eq!(rows.len(), 4);
        for u in &rows {
            assert_certified_with_names(&projected, u, true);
            assert!(u.original_keys.may_depend_on(&[&legacy_key]));
            assert!(u.original_keys.may_depend_on(&[&w_orig]));
            assert!(u.projected_keys.may_depend_on(&[&acme_key]));
            assert!(u.projected_keys.may_depend_on(&[&w_proj]));
        }
        let DependencyMatches::Partial { undetermined, .. } =
            projected.symbols_depending_on(&[&legacy_key])
        else {
            panic!("moving legacy::W must keep AnonymousSubobject rows dependent");
        };
        assert_eq!(undetermined.len(), 4);

        // Selective move of `legacy::W` only.
        let plan = DeclIdentityMove::new(ast, fe.sm, MOVE, &[w], &[]).unwrap();
        let selective = attributed_linkage_names_after_move(fe, &plan);
        let w_sel_proj = plan.entity_key(w).unwrap();
        for u in anon_rows(&selective) {
            assert_certified_with_names(&selective, u, true);
            assert!(u.original_keys.may_depend_on(&[&w_orig]));
            assert!(u.projected_keys.may_depend_on(&[&w_sel_proj]));
        }
    });

    // Post-move parse of `acme::W`: all 4 AnonymousSubobject rows certify and
    // record the moved `acme::W` potential ABI spellings.
    let post_move = "\
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace acme { struct W { union { NT a; int x; }; }; int use(W *w) { return w->x; } }
namespace legacy { int i = 1; }
";
    parse(post_move, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let after = attributed_linkage_names(fe, None);
        let rows = anon_rows(&after);
        assert_eq!(rows.len(), 4);
        let mut recorded: Vec<&str> = Vec::new();
        for u in &rows {
            assert_certified_with_names(&after, u, false);
            assert!(!u.original_keys.may_depend_on(&[&legacy_key]));
            recorded.extend(u.original_names.as_deref().unwrap().iter().map(AsRef::as_ref));
        }
        for expected in ["_ZN4acme1WC1ERKS0_", "_ZN4acme1WD2Ev", "_ZN4acme1WUt_C1ERKS1_"] {
            assert!(recorded.contains(&expected), "missing {expected} in {recorded:?}");
        }
    });

    // 2. Moving a template argument `legacy::S` of `fixed::W<legacy::S>`.
    let move_targ = "\
namespace legacy { struct S { S(){} S(const S&){} ~S(){} int v; }; }
namespace fixed {
  template<class T> struct W { union { T a; int x; }; };
  int use(W<legacy::S> *w) { return w->x; }
}
";
    parse(move_targ, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let s = lookup(ast, legacy, "S");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let acme_key = decl_identity_key(ast, fe.sm, legacy, Some(MOVE)).unwrap();
        let s_orig = decl_identity_key(ast, fe.sm, s, None).unwrap();
        let s_proj = decl_identity_key(ast, fe.sm, s, Some(MOVE)).unwrap();

        let projected = attributed_linkage_names(fe, Some(MOVE));
        let rows = anon_rows(&projected);
        assert_eq!(rows.len(), 4);
        for u in &rows {
            assert_certified_with_names(&projected, u, true);
            assert!(u.original_keys.may_depend_on(&[&legacy_key]));
            assert!(u.original_keys.may_depend_on(&[&s_orig]));
            assert!(u.projected_keys.may_depend_on(&[&acme_key]));
            assert!(u.projected_keys.may_depend_on(&[&s_proj]));
        }
        let DependencyMatches::Partial { undetermined, .. } =
            projected.symbols_depending_on(&[&s_orig])
        else {
            panic!("moving legacy::S must keep fixed::W<legacy::S> dependent");
        };
        assert_eq!(undetermined.len(), 4);
    });
}

/// [variant.variant], [temp.spec]. Moving a template argument `legacy::S` of
/// `std::variant<int, legacy::S>` keeps `legacy` / `legacy::S` in
/// `original_keys` and `acme` / `acme::S` in `projected_keys`.
#[test]
fn moving_std_variant_template_member_type_keeps_bounds_dependent() {
    let move_variant_arg = "\
#include <variant>
namespace legacy { struct S { S(){} S(const S&){} ~S(){} int v; }; }
int f(std::variant<int, legacy::S> v) { return (int)v.index(); }
";
    parse(move_variant_arg, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let s = lookup(ast, legacy, "S");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let acme_key = decl_identity_key(ast, fe.sm, legacy, Some(MOVE)).unwrap();
        let s_orig = decl_identity_key(ast, fe.sm, s, None).unwrap();
        let s_proj = decl_identity_key(ast, fe.sm, s, Some(MOVE)).unwrap();

        let projected = attributed_linkage_names(fe, Some(MOVE));
        let variant_rows: Vec<_> = anon_rows(&projected)
            .into_iter()
            .filter(|u| {
                u.original_names.is_some()
                    && projected.entities[u.entity].qualified_name.contains('S')
            })
            .collect();
        assert!(!variant_rows.is_empty(), "expected certified std::variant<..., legacy::S> rows");
        for u in &variant_rows {
            assert_certified_with_names(&projected, u, true);
            assert!(u.original_keys.may_depend_on(&[&legacy_key]));
            assert!(u.original_keys.may_depend_on(&[&s_orig]));
            assert!(u.projected_keys.may_depend_on(&[&acme_key]));
            assert!(u.projected_keys.may_depend_on(&[&s_proj]));
        }
        let DependencyMatches::Partial { undetermined, .. } =
            projected.symbols_depending_on(&[&s_orig])
        else {
            panic!("moving legacy::S must keep std::variant<int, legacy::S> dependent");
        };
        assert!(undetermined.len() >= variant_rows.len());
    });
}

/// [class.union.anon], [expr.prim.lambda.closure]. Anonymous struct inside a
/// union, nested anonymous members, namespace-scope anonymous unions, and a
/// lambda closure inside an anonymous member all preserve certified bounds and
/// catch moved types referenced inside the closure signature.
#[test]
fn anonymous_struct_nested_members_namespace_union_and_closure_shapes() {
    let header = "struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };\n";
    let unrelated = "namespace legacy { int i = 1; }\n";

    // Anonymous struct inside a union, nested anonymous members, a
    // namespace-scope static anonymous union, and a lambda inside an
    // anonymous union member.
    for body in [
        "namespace fixed { struct W { union { struct { NT a; int y; }; int x; }; }; int use(W *w) { return w->x; } }",
        "namespace fixed { struct W { struct { union { struct { NT a; int y; }; int z; }; }; }; int use(W *w) { return w->z; } }",
        "namespace fixed { static union { int a; int x; }; struct W { union { NT b; int y; }; }; int use(W *w) { return w->y + x; } }",
        "namespace fixed { struct W { union { int x = []{ return 1; }(); NT a; }; }; int use(W *w) { return w->x; } }",
    ] {
        let src = format!("{header}{body}\n{unrelated}");
        parse(&src, true, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
            let acme_key = decl_identity_key(ast, fe.sm, legacy, Some(MOVE)).unwrap();
            let projected = attributed_linkage_names(fe, Some(MOVE));
            let rows = anon_rows(&projected);
            assert!(!rows.is_empty(), "expected AnonymousSubobject rows for:\n{body}");
            for u in &rows {
                assert_certified_with_names(&projected, u, true);
                assert!(!u.original_keys.may_depend_on(&[&legacy_key]), "{body}");
                assert!(!u.projected_keys.may_depend_on(&[&acme_key]), "{body}");
            }
            assert!(
                matches!(
                    projected.symbols_depending_on(&[&legacy_key]),
                    DependencyMatches::Complete(_)
                ),
                "{body}: {:?}",
                projected.symbols_depending_on(&[&legacy_key])
            );
            compare(&projected, &[&legacy_key]);
        });
    }

    // A closure inside an anonymous union whose signature names a moved type
    // `legacy::S` must keep `legacy` and `legacy::S` in the group's bounds.
    let closure_referencing_moved = "\
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace legacy { struct S { int v; }; }
namespace fixed {
  struct W {
    union {
      int x = [](legacy::S *p) { return p ? p->v : 0; }(nullptr);
      NT a;
    };
  };
  int use(W *w) { return w->x; }
}
";
    parse(closure_referencing_moved, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let s = lookup(ast, legacy, "S");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let acme_key = decl_identity_key(ast, fe.sm, legacy, Some(MOVE)).unwrap();
        let s_orig = decl_identity_key(ast, fe.sm, s, None).unwrap();
        let s_proj = decl_identity_key(ast, fe.sm, s, Some(MOVE)).unwrap();
        let projected = attributed_linkage_names(fe, Some(MOVE));
        let w_group = anon_rows(&projected)
            .into_iter()
            .find(|u| projected.entities[u.entity].qualified_name.as_ref() == "fixed::W")
            .expect("missing fixed::W group");
        assert_certified_with_names(&projected, w_group, true);
        assert!(w_group.original_keys.may_depend_on(&[&legacy_key]), "{w_group:?}");
        assert!(w_group.original_keys.may_depend_on(&[&s_orig]), "{w_group:?}");
        assert!(w_group.projected_keys.may_depend_on(&[&acme_key]), "{w_group:?}");
        assert!(w_group.projected_keys.may_depend_on(&[&s_proj]), "{w_group:?}");
        let DependencyMatches::Partial { undetermined, .. } =
            projected.symbols_depending_on(&[&s_orig])
        else {
            panic!("closure naming legacy::S inside anonymous union must depend on legacy::S");
        };
        assert!(undetermined.contains(&w_group));
    });
}

/// [dcl.typedef], [expr.prim.lambda.closure]. A typedef-named anonymous struct
/// containing an anonymous union keeps both the linkage typedef and its tag in
/// `original_keys`, while a direct closure on a wrapper keeps its own key.
#[test]
fn typedef_owner_and_direct_closure_retain_their_own_keys() {
    let typedef_and_direct_closure = "\
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace legacy {
  typedef struct { union { NT a; int x; }; } T;
  int use_t(T *p) { return p->x; }
}
namespace fixed {
  struct W {
    union { NT a; int x; };
    int k = []{ return 1; }();
  };
  int use_w(W *w) { return w->x + w->k; }
}
";
    parse(typedef_and_direct_closure, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let alias = lookup(ast, legacy, "T");
        let tag = ast.types.as_record(ast.decls.get(alias).ty().unwrap()).unwrap();
        let alias_key = decl_identity_key(ast, fe.sm, alias, None).unwrap();
        let tag_key = decl_identity_key(ast, fe.sm, tag, None).unwrap();
        let fixed = lookup(ast, ast.tu, "fixed");
        let w = lookup(ast, fixed, "W");
        let direct_closure = ast
            .decls
            .ids()
            .find(|&d| {
                ast.closure_lambda(d).is_some()
                    && ast
                        .closure_owner(d)
                        .and_then(|o| ast.semantic_parent(o))
                        .is_some_and(|p| ast.first(p) == ast.first(w))
            })
            .expect("missing direct closure on fixed::W");
        let closure_key = decl_identity_key(ast, fe.sm, direct_closure, None).unwrap();

        let projected = attributed_linkage_names(fe, Some(MOVE));
        let t_group = anon_rows(&projected)
            .into_iter()
            .find(|u| projected.entities[u.entity].qualified_name.as_ref() == "legacy::T")
            .expect("missing legacy::T group");
        assert_certified_with_names(&projected, t_group, true);
        assert!(t_group.original_keys.may_depend_on(&[&alias_key]), "{t_group:?}");
        assert!(t_group.original_keys.may_depend_on(&[&tag_key]), "{t_group:?}");

        let w_group = anon_rows(&projected)
            .into_iter()
            .find(|u| projected.entities[u.entity].qualified_name.as_ref() == "fixed::W")
            .expect("missing fixed::W group");
        assert_certified_with_names(&projected, w_group, true);
        assert!(w_group.original_keys.may_depend_on(&[&closure_key]), "{w_group:?}");
    });
}

/// [temp.constr.decl], [class.union.anon]. A genuinely unresolved `NameTrace`
/// keeps its exact potential spellings in `original_names` while staying
/// `Uncertified`, a resolved dependent-member qualifier keeps its qualifier
/// keys in the certified bound, and a mangling error within the same group
/// withholds both names and bounds (never storing a partial group).
#[test]
fn partial_failure_group_stays_uncertified_without_names() {
    // 1. Genuinely unresolved NameTrace inside an AnonymousSubobject operation:
    // an overloaded unqualified lookup (`probe(T{})`) in a requires-clause.
    // Mangling succeeds, so exact potential spellings stay in `original_names`,
    // while both dependency bounds stay Uncertified.
    let unresolved_trace = "\
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
template<class T> constexpr bool probe(T) { return true; }
template<class T> constexpr bool probe(T, int) { return true; }
namespace fixed {
  template<class T> struct Box {
    union { NT a; int x; };
    Box() requires (probe(T{})) = default;
  };
  int use(Box<int> *b) { return b->x; }
}
namespace legacy { int i = 1; }
";
    parse(unresolved_trace, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let projected = attributed_linkage_names(fe, Some(MOVE));
        let ctor = anon_rows(&projected)
            .into_iter()
            .find(|u| {
                let e = &projected.entities[u.entity];
                e.qualified_name.as_ref() == "fixed::Box<int>::Box"
                    && fe
                        .ast
                        .decls
                        .function(e.decl)
                        .is_some_and(|f| fe.ast.lists.len(f.params) == 0)
            })
            .expect("missing constrained default ctor");
        assert_eq!(ctor.original_keys, DependencyBound::Uncertified, "{ctor:?}");
        assert_eq!(ctor.projected_keys, DependencyBound::Uncertified, "{ctor:?}");
        assert!(
            ctor.original_names.as_ref().is_some_and(|names| !names.is_empty()),
            "clean mangling must preserve original_names even when trace is unresolved: {ctor:?}"
        );
        assert!(matches!(
            projected.symbols_depending_on(&[&legacy_key]),
            DependencyMatches::Partial { undetermined, .. } if undetermined.contains(&ctor)
        ));
    });

    // 2. A dependent member under a resolved qualifier (`legacy::Holder<T>::ok`)
    // in a primary class-template member constraint certifies while keeping the
    // qualifier's original and projected keys in the bound; a partial
    // specialization member keeps original_names while staying Uncertified.
    let bound_member_and_partial = "\
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace legacy { template<class T> struct Holder { static constexpr bool ok = true; }; }
namespace fixed {
  template<class T> struct Primary {
    union { NT a; int x; };
    Primary() requires (legacy::Holder<T>::ok) = default;
  };
  template<class T> struct Partial;
  template<class T> struct Partial<T*> {
    union { NT a; int x; };
    Partial() requires (legacy::Holder<T>::ok) = default;
  };
  int use(Primary<int> *p, Partial<int*> *q) { return p->x + q->x; }
}
";
    parse(bound_member_and_partial, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let holder = lookup(ast, legacy, "Holder");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let acme_key = decl_identity_key(ast, fe.sm, legacy, Some(MOVE)).unwrap();
        let holder_orig = decl_identity_key(ast, fe.sm, holder, None).unwrap();
        let holder_proj = decl_identity_key(ast, fe.sm, holder, Some(MOVE)).unwrap();
        let projected = attributed_linkage_names(fe, Some(MOVE));

        let primary_ctor = anon_rows(&projected)
            .into_iter()
            .find(|u| {
                let e = &projected.entities[u.entity];
                e.qualified_name.as_ref() == "fixed::Primary<int>::Primary"
                    && ast.decls.function(e.decl).is_some_and(|f| ast.lists.len(f.params) == 0)
            })
            .expect("missing Primary<int>::Primary");
        let primary_pattern =
            ast.instantiated_from(projected.entities[primary_ctor.entity].decl).unwrap();
        let primary_pattern_key = decl_identity_key(ast, fe.sm, primary_pattern, None).unwrap();
        assert_certified_with_names(&projected, primary_ctor, true);
        assert!(primary_ctor.original_keys.may_depend_on(&[&primary_pattern_key]));
        assert!(primary_ctor.original_keys.may_depend_on(&[&legacy_key]));
        assert!(primary_ctor.original_keys.may_depend_on(&[&holder_orig]));
        assert!(primary_ctor.projected_keys.may_depend_on(&[&acme_key]));
        assert!(primary_ctor.projected_keys.may_depend_on(&[&holder_proj]));

        let partial_ctor = anon_rows(&projected)
            .into_iter()
            .find(|u| {
                let e = &projected.entities[u.entity];
                e.qualified_name.as_ref() == "fixed::Partial<int *>::Partial"
                    && ast.decls.function(e.decl).is_some_and(|f| ast.lists.len(f.params) == 0)
            })
            .expect("missing Partial<int *>::Partial");
        assert_eq!(partial_ctor.original_keys, DependencyBound::Uncertified, "{partial_ctor:?}");
        assert_eq!(partial_ctor.projected_keys, DependencyBound::Uncertified, "{partial_ctor:?}");
        assert!(partial_ctor.original_names.as_ref().is_some_and(|n| !n.is_empty()));
    });
}

/// [class.union.anon], [temp.constr.decl]. A mangling failure within the same
/// group as an `AnonymousSubobject` child must withhold both names and bounds
/// (no partial group).
#[test]
fn mangling_failure_in_anonymous_group_withholds_all_evidence() {
    // A group containing both an AnonymousSubobject child (`Ut_`) and a
    // nested member whose mangling fails (unmangleable constraint/lambda).
    // The whole group must report Mangling with no partial names or bounds.
    let mangling_failure_in_group = "\
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace fixed {
  template<class T> constexpr int k(T) { return 1; }
  struct W {
    union { NT a; int x; };
    int bad = [](auto y) requires (k([](auto){ return 1; }) == 1) { return y; }(0);
  };
  int use(W *w) { return w->x + w->bad; }
}
namespace legacy { int i = 1; }
";
    parse(mangling_failure_in_group, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let projected = attributed_linkage_names(fe, Some(MOVE));
        let w_group = projected
            .undetermined()
            .iter()
            .find(|u| projected.entities[u.entity].qualified_name.as_ref() == "fixed::W")
            .expect("missing fixed::W group");
        assert_eq!(w_group.cause, AttributionUnknown::SymbolSet(LinkageUnknown::Mangling));
        assert_eq!(w_group.original_keys, DependencyBound::Uncertified, "{w_group:?}");
        assert_eq!(w_group.projected_keys, DependencyBound::Uncertified, "{w_group:?}");
        assert!(w_group.original_names.is_none(), "{w_group:?}");
        assert!(matches!(
            projected.symbols_depending_on(&[&legacy_key]),
            DependencyMatches::Partial { undetermined, .. } if undetermined.contains(&w_group)
        ));
    });
}

/// [class.union.anon], [expr.typeid]. Descriptor and non-anonymous emission
/// failures in the same group withhold all evidence, while a dynamic class
/// with an anonymous union records vtable and `Ut_` potential spellings cleanly.
#[test]
fn descriptor_other_emission_and_dynamic_wrapper_groups() {
    // Unsupported RTTI descriptor (`typeid(int W::*)`) fails with `Descriptor`
    // and withholds all group evidence (no partial group).
    let descriptor_failure_in_group = "\
#include <typeinfo>
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace fixed {
  struct W {
    union { NT a; int x; };
  };
  const std::type_info &probe(W *w) { (void)w->x; return typeid(int W::*); }
}
namespace legacy { int i = 1; }
";
    parse(descriptor_failure_in_group, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let projected = attributed_linkage_names(fe, Some(MOVE));
        let w_group = projected
            .undetermined()
            .iter()
            .find(|u| projected.entities[u.entity].qualified_name.as_ref() == "fixed::W")
            .expect("missing fixed::W group");
        assert_eq!(w_group.cause, AttributionUnknown::SymbolSet(LinkageUnknown::Descriptor));
        assert_eq!(w_group.original_keys, DependencyBound::Uncertified, "{w_group:?}");
        assert_eq!(w_group.projected_keys, DependencyBound::Uncertified, "{w_group:?}");
        assert!(w_group.original_names.is_none(), "{w_group:?}");
        assert!(matches!(
            projected.symbols_depending_on(&[&legacy_key]),
            DependencyMatches::Partial { undetermined, .. } if undetermined.contains(&w_group)
        ));
    });

    // 4. Another Emission::Unknown reason (Attribute) must still bail out
    // without recording conservative potential spellings or certified bounds.
    let other_emission_unknown = "\
namespace fixed {
  void impl() {}
  void aliased() __attribute__((alias(\"_ZN5fixed4implEv\")));
}
namespace legacy { int i = 1; }
";
    parse(other_emission_unknown, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let projected = attributed_linkage_names(fe, Some(MOVE));
        let aliased = projected
            .undetermined()
            .iter()
            .find(|u| projected.entities[u.entity].qualified_name.as_ref() == "fixed::aliased")
            .expect("missing fixed::aliased");
        assert_eq!(
            aliased.cause,
            AttributionUnknown::SymbolSet(LinkageUnknown::Emission(Unknown::Attribute))
        );
        assert_eq!(aliased.original_keys, DependencyBound::Uncertified, "{aliased:?}");
        assert_eq!(aliased.projected_keys, DependencyBound::Uncertified, "{aliased:?}");
        assert!(aliased.original_names.is_none(), "{aliased:?}");
        assert!(matches!(
            projected.symbols_depending_on(&[&legacy_key]),
            DependencyMatches::Partial { undetermined, .. } if undetermined.contains(&aliased)
        ));
    });

    // 5. Dynamic class with an anonymous union: vtable/typeinfo + `Ut_` all
    // mangle cleanly and enter the conservative potential spelling set.
    let dynamic_wrapper = "\
struct NT { NT(){} NT(const NT&){} ~NT(){} int v; };
namespace fixed {
  struct W {
    union { NT a; int x; };
    virtual ~W() {}
  };
  int use(W *w) { return w->x; }
}
namespace legacy { int i = 1; }
";
    parse(dynamic_wrapper, true, |fe| {
        let ast = fe.ast;
        let legacy = lookup(ast, ast.tu, "legacy");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let projected = attributed_linkage_names(fe, Some(MOVE));
        let w_group = projected
            .undetermined()
            .iter()
            .find(|u| projected.entities[u.entity].qualified_name.as_ref() == "fixed::W")
            .expect("missing fixed::W group");
        assert_certified_with_names(&projected, w_group, true);
        let names = w_group.original_names.as_deref().unwrap();
        assert!(names.iter().any(|n| n.as_ref() == "_ZTVN5fixed1WE"), "{names:?}");
        assert!(names.iter().any(|n| n.starts_with("_ZN5fixed1WUt_")), "{names:?}");
        assert!(matches!(
            projected.symbols_depending_on(&[&legacy_key]),
            DependencyMatches::Complete(_)
        ));
    });
}
