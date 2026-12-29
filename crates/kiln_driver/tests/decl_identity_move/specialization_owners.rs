//! WP-5390. [temp.expl.spec], [temp.spec.partial], [temp.spec.partial.match],
//! [temp.inst], [namespace.def], [temp.friend] and spec/ast.md §18.12.9.
//! Reporting every selected specialization whose placement owner stays behind,
//! paired with its canonical placement owner.

use std::fmt::Write as _;

use kiln_ast::decl::DeclKind;
use kiln_ast::templates::SpecKind;

use super::{
    Ast, DeclId, DeclIdentityMove, DeclIdentityMoveError, DeclName, NamespaceRename, RENAME,
    lookup, parse, scratch,
};

fn record_of_var(ast: &Ast, name: &str) -> DeclId {
    let var = lookup(ast, ast.tu, name);
    ast.types.as_record(ast.decls.get(var).ty().unwrap()).unwrap()
}

fn named_decls(ast: &Ast, name: &str) -> Vec<DeclId> {
    let sym = DeclName::ident(ast.symbols().get(name).unwrap());
    ast.decls.ids().filter(|&d| ast.decls.get(d).name() == sym).collect()
}

// [temp.expl.spec] Explicit specializations whose primaries stay behind,
// across both macro-written and plain namespace openings.
#[test]
fn reports_every_failing_specialization_across_macro_and_plain_openings() {
    let dir = scratch("identity-spec-owners-repro");
    let path = dir.join("test.cpp");
    let text = "
#define OPEN_LEGACY namespace legacy {
#define CLOSE_LEGACY }

OPEN_LEGACY
  template<class T> struct EnumBitmask {};
CLOSE_LEGACY

namespace legacy {
  struct Plain {};
  enum class Flags { Read = 1 };
  template<> struct EnumBitmask<Flags>;
  template<> struct EnumBitmask<Flags> {};
  template<class T> struct Traits {};
  template<> struct Traits<int> {};
  template<class T> struct Moving {};
  template<> struct Moving<int> {};
}

legacy::EnumBitmask<legacy::Flags> use_mask;
legacy::Traits<int> use_traits;
legacy::Moving<int> use_moving;
";
    for compat in [19, 22] {
        parse(&path, text, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let plain_decl = lookup(ast, legacy, "Plain");
            let bitmask_tmpl = ast.first(lookup(ast, legacy, "EnumBitmask"));
            let traits_tmpl = ast.first(lookup(ast, legacy, "Traits"));
            let moving_tmpl = ast.first(lookup(ast, legacy, "Moving"));

            let mask_spec = record_of_var(ast, "use_mask");
            let traits_spec = record_of_var(ast, "use_traits");
            let moving_spec = record_of_var(ast, "use_moving");

            let mask_redecls: Vec<DeclId> = ast.redecls_of(mask_spec).collect();
            assert!(mask_redecls.len() >= 2, "expected forward decl + definition");

            let mask_canon = ast.first(mask_spec);
            let traits_canon = ast.first(traits_spec);
            let mut expected = vec![(mask_canon, bitmask_tmpl), (traits_canon, traits_tmpl)];
            expected.sort_unstable();

            // DeclIdentityMove::new keeps its single-error contract for existing callers.
            assert_eq!(
                DeclIdentityMove::new(
                    ast,
                    fe.sm,
                    RENAME,
                    &[traits_spec, mask_spec, moving_tmpl, moving_spec, plain_decl],
                    &[],
                )
                .err(),
                Some(DeclIdentityMoveError::SpecializationWithoutTemplate(traits_canon)),
            );

            // The report names EVERY failing specialization with its staying owner,
            // deduplicates redeclarations, omits specializations whose template moves,
            // and is deterministic regardless of input order.
            let forward = DeclIdentityMove::specializations_without_template(
                ast,
                RENAME,
                &[
                    plain_decl,
                    mask_redecls[0],
                    mask_redecls[1],
                    traits_spec,
                    moving_tmpl,
                    moving_spec,
                ],
                &[],
            )
            .unwrap();
            let reversed = DeclIdentityMove::specializations_without_template(
                ast,
                RENAME,
                &[
                    moving_spec,
                    moving_tmpl,
                    traits_spec,
                    mask_redecls[1],
                    mask_redecls[0],
                    plain_decl,
                ],
                &[],
            )
            .unwrap();
            assert_eq!(forward, expected);
            assert_eq!(reversed, expected);

            // Closing the selection with the reported owners clears the report and lets
            // DeclIdentityMove::new succeed.
            let mut closed = vec![plain_decl, mask_spec, traits_spec, moving_tmpl, moving_spec];
            closed.extend(forward.iter().map(|&(_, owner)| owner));
            assert_eq!(
                DeclIdentityMove::specializations_without_template(ast, RENAME, &closed, &[])
                    .unwrap(),
                Vec::new(),
            );
            DeclIdentityMove::new(ast, fe.sm, RENAME, &closed, &[]).unwrap();
        });
    }
}

// [temp.spec.partial], [temp.spec.partial.match], [temp.inst] Partial
// specializations pair with their primary; instances of a partial pair
// with that canonical partial specialization rather than the primary.
#[test]
fn partial_specializations_and_instances_report_exact_placement_owner() {
    let dir = scratch("identity-spec-owners-partial");
    let path = dir.join("test.cpp");
    let text = "
namespace legacy {
  template<class T> struct Box {};
  template<class T> struct Box<T*>;
  template<class T> struct Box<T*> {};
  template<> struct Box<int> {};
}
legacy::Box<double> from_primary;
legacy::Box<int*> from_partial;
legacy::Box<int> explicit_spec;
";
    for compat in [19, 22] {
        parse(&path, text, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let primary = ast.first(lookup(ast, legacy, "Box"));
            let inst_primary = record_of_var(ast, "from_primary");
            let inst_partial = record_of_var(ast, "from_partial");
            let explicit = record_of_var(ast, "explicit_spec");

            let raw_partial = ast.spec_info(inst_partial).unwrap().1.from;
            assert!(ast.partial_spec_info(raw_partial).is_some());
            let partial = ast.first(raw_partial);
            assert_ne!(raw_partial, partial, "forward-declared partial tests canonicalization");

            // Specialization instantiated from a partial pairs with the canonical partial,
            // NOT the primary template.
            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[inst_partial],
                    &[],
                )
                .unwrap(),
                vec![(ast.first(inst_partial), partial)],
            );

            // Partial specialization pairs with its primary template.
            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[raw_partial],
                    &[],
                )
                .unwrap(),
                vec![(partial, primary)],
            );

            // Primary moves, partial is retained, instance of partial moves -> staying owner
            // is the retained partial specialization.
            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[primary, inst_partial],
                    &[raw_partial],
                )
                .unwrap(),
                vec![(ast.first(inst_partial), partial)],
            );
            assert_eq!(
                DeclIdentityMove::new(
                    ast,
                    fe.sm,
                    RENAME,
                    &[primary, inst_partial],
                    &[raw_partial],
                )
                .err(),
                Some(DeclIdentityMoveError::SpecializationWithoutTemplate(ast.first(inst_partial))),
            );

            // Moving both partial and its instance while primary stays: only the partial's
            // own owner (primary) stays, while explicit and primary-instantiated also pair
            // with primary.
            let mut expected = vec![
                (ast.first(inst_primary), primary),
                (partial, primary),
                (ast.first(explicit), primary),
            ];
            expected.sort_unstable();
            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[explicit, inst_partial, raw_partial, inst_primary],
                    &[],
                )
                .unwrap(),
                expected,
            );

            // Moving primary covers all of them.
            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[primary, raw_partial, inst_partial, explicit, inst_primary],
                    &[],
                )
                .unwrap(),
                Vec::new(),
            );
        });
    }
}

// [temp.expl.spec], [temp.spec.partial], [temp.inst] Function template
// overloads and variable template explicit/partial specializations.
#[test]
fn function_and_variable_template_specializations_report_exact_owners() {
    let dir = scratch("identity-spec-owners-fn-var");
    let path = dir.join("test.cpp");
    let text = "
namespace legacy {
  template<class T> int fn(T) { return 1; }
  template<class T> int fn(T*) { return 2; }
  template<> int fn<int>(int) { return 10; }
  template<> int fn<int>(int*) { return 20; }

  template<class T> int var = 0;
  template<class T> int var<T*> = 1;
  template<> int var<int> = 2;
}
int call_double = legacy::fn(1.0);
int read_ptr = legacy::var<int*>;
";
    for compat in [19, 22] {
        parse(&path, text, compat, |fe| {
            let ast = fe.ast;

            let fn_specs: Vec<DeclId> = named_decls(ast, "fn")
                .into_iter()
                .filter(|&d| ast.spec_info(d).is_some() && ast.first(d) == d)
                .collect();
            assert_eq!(fn_specs.len(), 3, "expected 2 explicit + 1 implicit fn specs");

            let fn_explicit: Vec<DeclId> = fn_specs
                .iter()
                .copied()
                .filter(|&d| ast.spec_info(d).unwrap().1.kind == SpecKind::ExplicitSpecialization)
                .collect();
            assert_eq!(fn_explicit.len(), 2);
            let fn_owner0 = ast.spec_info(fn_explicit[0]).unwrap().1.template;
            let fn_owner1 = ast.spec_info(fn_explicit[1]).unwrap().1.template;
            assert_ne!(fn_owner0, fn_owner1, "overloaded function templates must be distinct");

            let var_decls = named_decls(ast, "var");
            let var_primary = var_decls
                .iter()
                .copied()
                .find(|&d| ast.decls.get(d).kind() == DeclKind::VarTemplate && ast.first(d) == d)
                .unwrap();
            let var_partial = var_decls
                .iter()
                .copied()
                .find(|&d| ast.partial_spec_info(d).is_some() && ast.first(d) == d)
                .unwrap();
            let var_explicit = var_decls
                .iter()
                .copied()
                .find(|&d| {
                    ast.spec_info(d)
                        .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization)
                        && ast.first(d) == d
                })
                .unwrap();
            let var_from_partial = var_decls
                .iter()
                .copied()
                .find(|&d| {
                    ast.spec_info(d).is_some_and(|(_, s)| ast.partial_spec_info(s.from).is_some())
                        && ast.first(d) == d
                })
                .unwrap();

            // Check all function specs + variable explicit + variable from-partial together.
            let mut moved = fn_specs.clone();
            moved.extend([var_explicit, var_from_partial]);
            let mut expected: Vec<(DeclId, DeclId)> = fn_specs
                .iter()
                .map(|&s| (s, ast.spec_info(s).unwrap().1.template))
                .chain([(var_explicit, var_primary), (var_from_partial, var_partial)])
                .collect();
            expected.sort_unstable();
            assert_eq!(
                DeclIdentityMove::specializations_without_template(ast, RENAME, &moved, &[])
                    .unwrap(),
                expected,
            );

            // Variable partial specialization pairs with primary var template.
            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[var_partial],
                    &[],
                )
                .unwrap(),
                vec![(var_partial, var_primary)],
            );

            // Moving only the first function template overload removes only its specs.
            let mut with_one_fn = vec![fn_owner0];
            with_one_fn.extend_from_slice(&fn_explicit);
            assert_eq!(
                DeclIdentityMove::specializations_without_template(ast, RENAME, &with_one_fn, &[])
                    .unwrap(),
                vec![(fn_explicit[1], fn_owner1)],
            );
        });
    }
}

fn first_spec_named(ast: &Ast, name: &str) -> DeclId {
    named_decls(ast, name)
        .into_iter()
        .find(|&d| ast.spec_info(d).is_some() && ast.first(d) == d)
        .unwrap()
}

// [namespace.def], [temp.expl.spec] Explicit specializations declared in or
// enclosing an inline namespace, and in nested namespaces.
#[test]
fn inline_and_nested_namespaces_report_exact_owners() {
    let dir = scratch("identity-spec-owners-inline-ns");
    let path = dir.join("test.cpp");
    let text = "
namespace legacy {
  inline namespace v1 {
    template<class T> struct InlBox {};
    template<> struct InlBox<long> {};
    inline namespace v2 {
      template<class T> struct DeepInlBox {};
    }
  }
  template<> struct InlBox<int> {};
  template<> struct DeepInlBox<int> {};

  namespace inner {
    template<class T> struct InnerBox {};
    template<> struct InnerBox<int> {};
  }
}
legacy::InlBox<int> use_inl_outer;
legacy::InlBox<long> use_inl_inner;
legacy::DeepInlBox<int> use_deep_inl;
legacy::inner::InnerBox<int> use_nested;
";
    for compat in [19, 22] {
        parse(&path, text, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let v1 = lookup(ast, legacy, "v1");
            let v2 = lookup(ast, v1, "v2");
            let inner = lookup(ast, legacy, "inner");

            let inl_tmpl = ast.first(lookup(ast, v1, "InlBox"));
            let deep_inl_tmpl = ast.first(lookup(ast, v2, "DeepInlBox"));
            let inner_tmpl = ast.first(lookup(ast, inner, "InnerBox"));

            let inl_outer = ast.first(record_of_var(ast, "use_inl_outer"));
            let inl_inner = ast.first(record_of_var(ast, "use_inl_inner"));
            let deep_inl = ast.first(record_of_var(ast, "use_deep_inl"));
            let nested_spec = ast.first(record_of_var(ast, "use_nested"));

            let all_specs = [inl_outer, inl_inner, deep_inl, nested_spec];
            let mut expected = vec![
                (inl_outer, inl_tmpl),
                (inl_inner, inl_tmpl),
                (deep_inl, deep_inl_tmpl),
                (nested_spec, inner_tmpl),
            ];
            expected.sort_unstable();
            assert_eq!(
                DeclIdentityMove::specializations_without_template(ast, RENAME, &all_specs, &[])
                    .unwrap(),
                expected,
            );

            // Moving inline namespace v1 covers InlBox and nested inline v2::DeepInlBox.
            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[v1, inl_outer, inl_inner, deep_inl, nested_spec],
                    &[],
                )
                .unwrap(),
                vec![(nested_spec, inner_tmpl)],
            );

            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[v1, inner, inl_outer, inl_inner, deep_inl, nested_spec],
                    &[],
                )
                .unwrap(),
                Vec::new(),
            );
        });
    }
}

// [temp.friend], [temp.inst] Friend function template specializations follow
// their defining class (or instantiated class specialization) anchor.
#[test]
fn friend_template_specializations_follow_defining_class_owners() {
    let dir = scratch("identity-spec-owners-friend");
    let path = dir.join("test.cpp");
    let text = "
namespace legacy {
  struct FriendHost {
    template<class T> friend int plain_friend(FriendHost, T) { return 1; }
  };

  template<class T> struct FriendTmplHost {
    template<class U> friend int tmpl_friend(FriendTmplHost const&, U) { return 1; }
  };
}
int call_plain_friend = plain_friend(legacy::FriendHost{}, 1);
int call_tmpl_friend = tmpl_friend(legacy::FriendTmplHost<int>{}, 1);
";
    for compat in [19, 22] {
        parse(&path, text, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let friend_host = lookup(ast, legacy, "FriendHost");
            let friend_tmpl_host = ast.first(lookup(ast, legacy, "FriendTmplHost"));

            let plain_spec = first_spec_named(ast, "plain_friend");
            let plain_tmpl = ast.spec_info(plain_spec).unwrap().1.template;

            let tmpl_spec = first_spec_named(ast, "tmpl_friend");
            let tmpl_primary = ast.spec_info(tmpl_spec).unwrap().1.template;
            let instantiated =
                ast.redecls_of(tmpl_primary).find(|&d| ast.instantiated_from(d).is_some()).unwrap();
            let host_spec = ast.decls.lexical_ctx(instantiated).unwrap();

            let mut expected = vec![(plain_spec, plain_tmpl), (tmpl_spec, tmpl_primary)];
            expected.sort_unstable();
            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[plain_spec, tmpl_spec],
                    &[],
                )
                .unwrap(),
                expected,
            );

            // Moving FriendTmplHost covers tmpl_spec unless FriendTmplHost<int> is retained.
            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[friend_tmpl_host, tmpl_spec],
                    &[host_spec],
                )
                .unwrap(),
                vec![(tmpl_spec, tmpl_primary)],
            );

            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[friend_host, friend_tmpl_host, plain_spec, tmpl_spec],
                    &[],
                )
                .unwrap(),
                Vec::new(),
            );
        });
    }
}

const ORACLE_TU: &str = "
namespace legacy {
  template<class T> struct Outer {
    struct Inner {};
    int f() { return 1; }
    static int x;
    template<class U> struct InnerT {};
    template<class U> int mf(U) { return 4; }
  };
  template<class T> int Outer<T>::x = 0;

  template<> struct Outer<int>::Inner {};
  template<> int Outer<int>::f() { return 2; }
  template<> int Outer<int>::x = 3;
  template<> template<> struct Outer<int>::InnerT<double> {};
  template<> template<class U> struct Outer<int>::InnerT<U*> {};
  template<> template<> int Outer<int>::mf<double>(double) { return 5; }

  struct Host {
    template<class T> struct Nested {};
  };
  template<> struct Host::Nested<int> {};

  template<class T> struct Partial {};
  template<class T> struct Partial<T*> {};
  template<> struct Partial<int> {};

  inline namespace v1 {
    template<class T> struct Inl {};
  }
  template<> struct Inl<int> {};

  template<class T> int vt = 0;
  template<class T> int vt<T*> = 1;
  template<> int vt<int> = 2;

  template<class T> int ft(T) { return 1; }
  template<> int ft<int>(int) { return 2; }
}
legacy::Outer<int>::Inner use_member_class;
legacy::Outer<int>::InnerT<double> use_member_tmpl;
legacy::Outer<int>::InnerT<int*> use_member_partial;
legacy::Host::Nested<int> use_nested_tmpl;
legacy::Partial<int*> use_partial_inst;
legacy::Inl<int> use_inl;
int use_outer_f = legacy::Outer<int>{}.f();
int use_outer_mf = legacy::Outer<int>{}.mf(1.0);
int use_outer_x = legacy::Outer<int>::x;
int use_vt_ptr = legacy::vt<int*>;
";

fn assert_exhaustive_one_to_one(ast: &Ast, sm: &kiln_source::SourceManager) {
    let mut reported_specs = 0usize;
    for d in ast.decls.ids() {
        let new_res = DeclIdentityMove::new(ast, sm, RENAME, &[d], &[]);
        let query_res = DeclIdentityMove::specializations_without_template(ast, RENAME, &[d], &[]);
        match new_res {
            Err(
                DeclIdentityMoveError::InvalidStay(_)
                | DeclIdentityMoveError::StayInUnnamedNamespace(_)
                | DeclIdentityMoveError::StayIsSpecialization(_),
            ) => panic!("unexpected stay error without stays"),
            Err(DeclIdentityMoveError::FollowerWithoutOwner { follower, owner }) => {
                assert_eq!(follower, d);
                assert_ne!(owner, d);
                assert_eq!(query_res, Ok(Vec::new()), "{d:?}");
            }
            Err(DeclIdentityMoveError::SpecializationWithoutTemplate(id)) => {
                let pairs = query_res.unwrap_or_else(|e| {
                    panic!(
                        "new returned SpecializationWithoutTemplate({id:?}) for {d:?}, query returned {e:?}"
                    )
                });
                assert_eq!(pairs.len(), 1, "{d:?}: {pairs:?}");
                let (spec, owner) = pairs[0];
                assert_eq!(spec, id, "{d:?}");
                let placement_owner = DeclIdentityMove::owners_of(ast, id).unwrap()[0];
                assert_eq!(owner, ast.first(placement_owner), "{d:?}");
                reported_specs += 1;
            }
            Err(
                err @ (DeclIdentityMoveError::InvalidNamespacePath
                | DeclIdentityMoveError::InvalidSelection(_)
                | DeclIdentityMoveError::InvalidRetainedSpecialization(_)
                | DeclIdentityMoveError::ConflictingSelection(_)
                | DeclIdentityMoveError::Unkeyable(_)),
            ) => {
                assert_eq!(query_res, Err(err), "{d:?}");
            }
            Ok(_)
            | Err(
                DeclIdentityMoveError::DestinationCollision { .. }
                | DeclIdentityMoveError::DestinationAmbiguous { .. }
                | DeclIdentityMoveError::DestinationInlineMismatch { .. }
                | DeclIdentityMoveError::UndecidedQualifier { .. },
            ) => {
                assert_eq!(query_res, Ok(Vec::new()), "{d:?}");
            }
        }
    }
    // Must have exercised Outer<int>, Partial<T*>, Partial<int>, Partial<int*>,
    // Inl<int>, vt<T*>, vt<int>, vt<int*>, ft<int>.
    assert!(reported_specs >= 9, "expected >= 9 specialization decls, got {reported_specs}");
}

// [temp.expl.spec], [temp.spec.partial], [temp.inst], [namespace.def]
// Member and nested class template specializations and an exhaustive per-decl
// check across every declaration in the TU.
#[test]
fn member_specializations_nested_templates_and_exhaustive_one_to_one_agreement() {
    let dir = scratch("identity-spec-owners-members-oracle");
    let path = dir.join("test.cpp");
    for compat in [19, 22] {
        parse(&path, ORACLE_TU, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let outer = ast.first(lookup(ast, legacy, "Outer"));
            let host = ast.first(lookup(ast, legacy, "Host"));

            let member_class = record_of_var(ast, "use_member_class");
            let outer_int = ast.semantic_parent(member_class).unwrap();
            let member_f = lookup(ast, outer_int, "f");
            let member_x = lookup(ast, outer_int, "x");
            let member_tmpl_spec = record_of_var(ast, "use_member_tmpl");
            let member_tmpl = ast.spec_info(member_tmpl_spec).unwrap().1.template;
            let member_partial_inst = record_of_var(ast, "use_member_partial");
            let member_partial = ast.spec_info(member_partial_inst).unwrap().1.from;
            assert!(ast.partial_spec_info(member_partial).is_some());
            let member_fn_spec = first_spec_named(ast, "mf");
            let member_fn_tmpl = ast.spec_info(member_fn_spec).unwrap().1.template;
            let nested_tmpl_spec = record_of_var(ast, "use_nested_tmpl");
            let nested_tmpl = ast.spec_info(nested_tmpl_spec).unwrap().1.template;

            // Member and nested class template specializations are class-scoped, so
            // DeclIdentityMove::owners_of resolves their exact placement owner while
            // direct namespace-level selection rejects them identically in both APIs.
            assert_eq!(DeclIdentityMove::owners_of(ast, member_class).unwrap()[0], outer_int);
            assert_eq!(DeclIdentityMove::owners_of(ast, member_f).unwrap()[0], outer_int);
            assert_eq!(DeclIdentityMove::owners_of(ast, member_x).unwrap()[0], outer_int);
            assert_eq!(DeclIdentityMove::owners_of(ast, member_tmpl_spec).unwrap()[0], member_tmpl);
            assert_eq!(DeclIdentityMove::owners_of(ast, member_partial).unwrap()[0], member_tmpl);
            assert_eq!(
                DeclIdentityMove::owners_of(ast, member_partial_inst).unwrap()[0],
                member_partial,
            );
            assert_eq!(
                DeclIdentityMove::owners_of(ast, member_fn_spec).unwrap()[0],
                member_fn_tmpl,
            );
            assert_eq!(DeclIdentityMove::owners_of(ast, nested_tmpl_spec).unwrap()[0], nested_tmpl);
            assert_eq!(ast.semantic_parent(nested_tmpl), Some(host));

            for class_scoped in [
                member_class,
                member_f,
                member_x,
                member_tmpl_spec,
                member_partial,
                member_partial_inst,
                member_fn_spec,
                nested_tmpl_spec,
            ] {
                assert_eq!(
                    DeclIdentityMove::new(ast, fe.sm, RENAME, &[class_scoped], &[]).err(),
                    Some(DeclIdentityMoveError::InvalidSelection(class_scoped)),
                );
                assert_eq!(
                    DeclIdentityMove::specializations_without_template(
                        ast,
                        RENAME,
                        &[class_scoped],
                        &[],
                    ),
                    Err(DeclIdentityMoveError::InvalidSelection(class_scoped)),
                );
            }

            // Enclosing class template specialization Outer<int> IS namespace-level and
            // reports its staying primary template Outer.
            assert_eq!(
                DeclIdentityMove::specializations_without_template(ast, RENAME, &[outer_int], &[])
                    .unwrap(),
                vec![(ast.first(outer_int), outer)],
            );

            assert_exhaustive_one_to_one(ast, fe.sm);
        });
    }
}

#[test]
fn validation_errors_and_depth_exhaustion_match_decl_identity_move_new() {
    let dir = scratch("identity-spec-owners-errors");
    let path = dir.join("test.cpp");
    let basic = "
namespace legacy {
  struct Plain {};
  template<class T> struct Box {};
  template<> struct Box<int> {};
}
namespace other { struct Foreign {}; }
legacy::Box<int> use_box;
";
    let names: Vec<_> = (0..46).map(|i| format!("n{i}")).collect();
    let mut deep = String::from("namespace legacy {\n");
    for name in &names {
        writeln!(deep, "namespace {name} {{").unwrap();
    }
    deep.push_str("template<class T> struct D {};\ntemplate<> struct D<int> {};\n");
    deep.push_str(&"}\n".repeat(names.len() + 1));
    writeln!(deep, "::legacy::{}::D<int> inst;", names.join("::")).unwrap();

    for compat in [19, 22] {
        parse(&path, basic, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let plain_decl = lookup(ast, legacy, "Plain");
            let foreign = lookup(ast, lookup(ast, ast.tu, "other"), "Foreign");
            let spec = record_of_var(ast, "use_box");
            let bad_rename = NamespaceRename { from: &[], to: &["acme"] };

            // InvalidNamespacePath
            assert_eq!(
                DeclIdentityMove::specializations_without_template(ast, bad_rename, &[spec], &[]),
                Err(DeclIdentityMoveError::InvalidNamespacePath),
            );
            // InvalidSelection (outside source namespace)
            assert_eq!(
                DeclIdentityMove::specializations_without_template(ast, RENAME, &[foreign], &[]),
                Err(DeclIdentityMoveError::InvalidSelection(foreign)),
            );
            // InvalidSelection (out-of-range DeclId)
            let oob = DeclId::new(u32::try_from(ast.decls.len()).unwrap() + 10);
            assert_eq!(
                DeclIdentityMove::specializations_without_template(ast, RENAME, &[oob], &[]),
                Err(DeclIdentityMoveError::InvalidSelection(oob)),
            );
            // InvalidRetainedSpecialization (non-specialization)
            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[plain_decl],
                    &[plain_decl],
                ),
                Err(DeclIdentityMoveError::InvalidRetainedSpecialization(plain_decl)),
            );
            // ConflictingSelection (same specialization in both moved and retained)
            assert_eq!(
                DeclIdentityMove::specializations_without_template(ast, RENAME, &[spec], &[spec]),
                Err(DeclIdentityMoveError::ConflictingSelection(spec)),
            );
        });

        parse(&path, &deep, compat, |fe| {
            let ast = fe.ast;
            let spec = record_of_var(ast, "inst");
            assert_eq!(
                DeclIdentityMove::specializations_without_template(ast, RENAME, &[spec], &[]),
                Err(DeclIdentityMoveError::Unkeyable(ast.first(spec))),
            );
        });
    }
}

// [temp.expl.spec], [namespace.def] Because specializations_without_template
// checks every selected specialization in DeclId order regardless of input
// order, any depth-exhausted specialization yields Unkeyable even when
// DeclIdentityMove::new would fail earlier on SpecializationWithoutTemplate.
#[test]
fn unkeyable_takes_precedence_over_staying_owner_independent_of_input_order() {
    let dir = scratch("identity-spec-owners-unkeyable-precedence");
    let path = dir.join("test.cpp");
    let names: Vec<_> = (0..46).map(|i| format!("n{i}")).collect();
    let mut source = String::from(
        "namespace legacy {\n\
         template<class T> struct S {};\n\
         template<> struct S<int> {};\n",
    );
    for name in &names {
        writeln!(source, "namespace {name} {{").unwrap();
    }
    source.push_str("template<class T> struct D {};\ntemplate<> struct D<int> {};\n");
    source.push_str(&"}\n".repeat(names.len() + 1));
    writeln!(source, "::legacy::{}::D<int> inst;", names.join("::")).unwrap();
    source.push_str("legacy::S<int> s;\n");

    for compat in [19, 22] {
        parse(&path, &source, compat, |fe| {
            let ast = fe.ast;
            let s_spec = record_of_var(ast, "s");
            let d_spec = record_of_var(ast, "inst");
            let s_canon = ast.first(s_spec);
            let d_canon = ast.first(d_spec);
            assert!(s_canon < d_canon, "S<int> should precede D<int> in DeclId order");

            assert_eq!(
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[s_spec, d_spec], &[]).err(),
                Some(DeclIdentityMoveError::SpecializationWithoutTemplate(s_canon)),
            );
            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[s_spec, d_spec],
                    &[],
                ),
                Err(DeclIdentityMoveError::Unkeyable(d_canon)),
            );
            assert_eq!(
                DeclIdentityMove::specializations_without_template(
                    ast,
                    RENAME,
                    &[d_spec, s_spec],
                    &[],
                ),
                Err(DeclIdentityMoveError::Unkeyable(d_canon)),
            );
        });
    }
}
