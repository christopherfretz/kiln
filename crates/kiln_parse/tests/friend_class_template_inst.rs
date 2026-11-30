//! Instantiated unqualified friend class templates ([temp.friend]/1,
//! [temp.over.link]/6, [namespace.memdef]/3; WP-3781): when a class template
//! (or member class template, member class of a class template, or partial
//! specialization) is instantiated, each unqualified namespace-scope friend
//! class template declaration is instantiated as a redeclaration whose
//! template-head is substituted, whose lexical parent is the specialization,
//! and whose semantic parent is the innermost enclosing namespace.
#![forbid(unsafe_code)]

use std::sync::Arc;

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, FriendTarget};
use kiln_ast::dump::{AstNames, DumpOptions, dump};
use kiln_ast::friend_form::FriendFormAnswer;
use kiln_ast::ids::DeclId;
use kiln_ast::types::{PrintOptions, TypeNames};
use kiln_ast::{Ast, RawId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

struct Parsed {
    errors: Vec<String>,
    diags: Vec<String>,
}

fn parse_with<R>(
    src: &str,
    refs: bool,
    check: impl FnOnce(&Ast, &SourceManager) -> R,
) -> (Parsed, R) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { written_refs: refs, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let all = sink.take();
    let errors =
        all.iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    let diags = all.iter().map(|d| format!("{:?}: {}", d.level, d.message)).collect();
    let r = check(&tu.ast, &sm);
    (Parsed { errors, diags }, r)
}

fn decl_name(ast: &Ast, d: DeclId) -> String {
    let mut s = String::new();
    AstNames::new(ast).write_decl_name(d, false, &mut s);
    s
}

fn ty_str(ast: &Ast, ty: kiln_ast::QualType) -> String {
    let names = AstNames::new(ast);
    kiln_ast::types::print_type(&ast.types, &names, ty, PrintOptions::default())
}

fn find_ns(ast: &Ast, name: &str) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| ast.decls.get(d).kind() == DeclKind::Namespace && decl_name(ast, d) == name)
        .unwrap_or_else(|| panic!("namespace `{name}` not found"))
}

fn find_ns_class_template(ast: &Ast, ns: DeclId, name: &str) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::ClassTemplate
                && ast.decls.get(d).ctx() == Some(ns)
                && ast.decls.lexical_ctx(d) == Some(ns)
                && ast.decls.get(d).misc().friend() == FriendKind::None
                && decl_name(ast, d) == name
        })
        .unwrap_or_else(|| panic!("namespace class template `{name}` not found"))
}

/// Finds the `FriendDecl`s inside the single concrete specialization of
/// `spec_name` (or concrete member class named `spec_name` that has a parent
/// specialization).
fn spec_friends(ast: &Ast, spec_name: &str) -> Vec<(DeclId, DeclId)> {
    let mut out = Vec::new();
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() != DeclKind::Friend {
            continue;
        }
        let Some(ctx) = ast.decls.get(d).ctx() else { continue };
        let is_concrete_inst = ast.spec_info(ctx).is_some()
            || ast.instantiated_from(ctx).is_some()
                && !ast.decls.get(ctx).has(DeclFlags::DEPENDENT_CTX);
        if is_concrete_inst && decl_name(ast, ctx) == spec_name {
            out.push((ctx, d));
        }
    }
    out
}

/// Returns `(depth, Vec<param_type_str>)` for class template `t`.
fn nttp_head(ast: &Ast, t: DeclId) -> (u16, Vec<String>) {
    let info = ast.template_info(t).expect("template info");
    let list = ast.templates.param_list(info.params);
    let types = ast
        .lists
        .iter::<DeclId>(list.params)
        .map(|p| ty_str(ast, ast.decls.get(p).ty().expect("nttp type")))
        .collect();
    (list.depth, types)
}

/// Basic namespace-scope friend: `Y` declared after `S`, compared with the
/// qualified spelling `friend struct N::Y` in the same TU. Both normalize to
/// `N::Y` via `first()`, while the unqualified instantiation builds a
/// substituted redeclaration whose lexical parent is `S<int>` and semantic
/// parent is `N`, with head `'int'` at depth 0 and `prev == N::Y`.
#[test]
fn basic_namespace_friend_matches_qualified_first() {
    let src = "\
namespace N {
template<class V> struct S { template<V v> friend struct Y; };
template<int> struct Y {};
template<class V> struct Q { template<V v> friend struct N::Y; };
S<int> s;
Q<int> q;
}
";
    let (p, ()) = parse_with(src, true, |ast, sm| {
        let ns = find_ns(ast, "N");
        let ny = find_ns_class_template(ast, ns, "Y");
        assert_eq!(ast.prev(ny), None, "N::Y must not link to uninstantiated pattern friend");
        assert_eq!(ast.first(ny), ny);

        let s_friends = spec_friends(ast, "S");
        assert_eq!(s_friends.len(), 1);
        let (s_spec, s_friend) = s_friends[0];
        let FriendTarget::Decl(s_target) = ast.decls.friend_target(s_friend) else {
            panic!("expected Decl target for S<int>'s friend");
        };
        assert_eq!(ast.decls.get(s_target).kind(), DeclKind::ClassTemplate);
        assert_ne!(s_target, ny, "instantiated unqualified friend must be a new redeclaration");
        assert_eq!(ast.decls.lexical_ctx(s_target), Some(s_spec));
        assert_eq!(ast.decls.get(s_target).ctx(), Some(ns));
        assert_eq!(ast.prev(s_target), Some(ny));
        assert_eq!(ast.first(s_target), ny);
        assert_eq!(ast.decls.get(s_target).misc().friend(), FriendKind::Declared);
        assert_eq!(nttp_head(ast, s_target), (0, vec!["int".to_owned()]));

        // Pattern record of the redeclaration also links to N::Y's pattern.
        let s_target_pat = ast.template_info(s_target).unwrap().pattern.unwrap();
        let ny_pat = ast.template_info(ny).unwrap().pattern.unwrap();
        assert_eq!(ast.decls.lexical_ctx(s_target_pat), Some(s_spec));
        assert_eq!(ast.decls.get(s_target_pat).ctx(), Some(ns));
        assert_eq!(ast.prev(s_target_pat), Some(ny_pat));

        // Qualified spelling's instantiated friend normalizes to the same entity.
        let q_friends = spec_friends(ast, "Q");
        assert_eq!(q_friends.len(), 1);
        let (_, q_friend) = q_friends[0];
        let FriendTarget::Decl(q_target) = ast.decls.friend_target(q_friend) else {
            panic!("expected Decl target for Q<int>'s friend");
        };
        assert_eq!(ast.first(s_target), ast.first(q_target));

        // FriendForm consistency: unqualified namespace friend has no row
        // (its target declaration is its whole written form); qualified
        // pattern friend Q and its instantiation Q<int> both keep a Class row
        // (spec/ast.md §23.1, WP-3782).
        assert!(matches!(ast.friend_form(s_friend), FriendFormAnswer::None));
        let q_rows: Vec<_> = ast.decls.friend_forms().collect();
        assert_eq!(
            q_rows.len(),
            2,
            "qualified pattern Q and instantiated Q<int> each have a FriendForm row"
        );
        for &(q_fd, _) in &q_rows {
            let FriendFormAnswer::Row(v) = ast.friend_form(q_fd) else { panic!() };
            assert_eq!(v.entity().map(|e| ast.first(e)), Some(ny));
        }

        // Written references: qualified friend's name points at N::Y's pattern.
        let elab_refs: Vec<_> = ast
            .written_refs
            .iter()
            .map(|(_, r)| r)
            .filter(|r| r.role == kiln_ast::written_refs::RefRole::Elaborated)
            .collect();
        assert!(
            elab_refs.iter().any(|r| r.entity == Some(ny_pat)),
            "qualified friend written_ref should point at N::Y's pattern"
        );

        // -fdump-ast with IDs shows parent, prev, and depth-0 int parameter.
        let opts = DumpOptions { ids: true, sources: Some(sm), ..DumpOptions::default() };
        let mut buf = Vec::new();
        dump(ast, &opts, &mut buf).unwrap();
        let d = String::from_utf8(buf).unwrap();
        let want_ct = format!(
            "ClassTemplateDecl #d{} parent=#d{} prev=#d{} Y",
            s_target.raw(),
            ns.raw(),
            ny.raw()
        );
        assert!(d.contains(&want_ct), "missing `{want_ct}` in:\n{d}");
        assert!(d.contains("NonTypeTemplateParmDecl"), "{d}");
        assert!(d.contains("'int' depth 0 index 0 v"), "{d}");
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
}

/// Prior declaration (`Y` before `S`) and reopened namespace `N` both link
/// cleanly, and pattern `S`'s friend stays unlinked from `N::Y`.
#[test]
fn prior_declaration_and_reopened_namespace() {
    let src = "\
namespace N {
template<int> struct Y {};
template<class V> struct S { template<V v> friend struct Y; };
}
namespace N {
S<int> s;
}
";
    let (p, ()) = parse_with(src, false, |ast, _| {
        let ns = find_ns(ast, "N");
        let ny = find_ns_class_template(ast, ns, "Y");
        let friends = spec_friends(ast, "S");
        assert_eq!(friends.len(), 1);
        let (s_spec, friend_decl) = friends[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(friend_decl) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t), Some(s_spec));
        assert_eq!(ast.decls.get(t).ctx(), Some(ns));
        assert_eq!(ast.prev(t), Some(ny));
        assert_eq!(ast.first(t), ny);
        assert_eq!(nttp_head(ast, t), (0, vec!["int".to_owned()]));
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
}

/// Nested in a member class template (`Outer<T>::Inner<U>`) and in a
/// non-template member class of a class template (`Outer2<T>::Inner2`).
#[test]
fn member_class_template_and_member_class() {
    let src = "\
namespace N {
template<class T> struct Outer {
  template<class U> struct Inner {
    template<T t, U u> friend struct Z;
  };
};
template<int, long> struct Z {};
Outer<int>::Inner<long> x;

template<class T> struct Outer2 {
  struct Inner2 {
    template<T t> friend struct Z2;
  };
};
template<short> struct Z2 {};
Outer2<short>::Inner2 x2;
}
";
    let (p, ()) = parse_with(src, false, |ast, _| {
        let ns = find_ns(ast, "N");
        let nz = find_ns_class_template(ast, ns, "Z");
        let tmpl_friends = spec_friends(ast, "Inner");
        assert_eq!(tmpl_friends.len(), 1);
        let (inner_spec, inner_decl) = tmpl_friends[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(inner_decl) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t), Some(inner_spec));
        assert_eq!(ast.decls.get(t).ctx(), Some(ns));
        assert_eq!(ast.prev(t), Some(nz));
        assert_eq!(ast.first(t), nz);
        assert_eq!(nttp_head(ast, t), (0, vec!["int".to_owned(), "long".to_owned()]));

        let nz2 = find_ns_class_template(ast, ns, "Z2");
        let class_friends = spec_friends(ast, "Inner2");
        assert_eq!(class_friends.len(), 1);
        let (member_inst, member_decl) = class_friends[0];
        let FriendTarget::Decl(t2) = ast.decls.friend_target(member_decl) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t2), Some(member_inst));
        assert_eq!(ast.decls.get(t2).ctx(), Some(ns));
        assert_eq!(ast.prev(t2), Some(nz2));
        assert_eq!(ast.first(t2), nz2);
        assert_eq!(nttp_head(ast, t2), (0, vec!["short".to_owned()]));
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
}

/// Partial specialization containing an unqualified friend class template.
#[test]
fn partial_specialization_friend() {
    let src = "\
namespace N {
template<class T> struct P;
template<class T> struct P<T*> {
  template<T v> friend struct W;
};
template<int> struct W {};
P<int*> p;
}
";
    let (p, ()) = parse_with(src, false, |ast, _| {
        let ns = find_ns(ast, "N");
        let nw = find_ns_class_template(ast, ns, "W");
        let friends = spec_friends(ast, "P");
        assert_eq!(friends.len(), 1);
        let (p_spec, friend_decl) = friends[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(friend_decl) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t), Some(p_spec));
        assert_eq!(ast.decls.get(t).ctx(), Some(ns));
        assert_eq!(ast.prev(t), Some(nw));
        assert_eq!(ast.first(t), nw);
        assert_eq!(nttp_head(ast, t), (0, vec!["int".to_owned()]));
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
}

/// Defaulted and constrained parameters: `template<V v = V{}> requires C<V>`,
/// type-constrained `template<Same<V> U>`, and default inherited from `Y`.
#[test]
fn defaulted_and_constrained_parameters() {
    let src = "\
namespace N {
template<class T> concept C = sizeof(T) > 0;
template<class T, class U> concept Same = __is_same(T, U);

template<class V> struct S {
  template<V v = V{}> requires C<V> friend struct Y;
};
template<int v> requires C<int> struct Y {};
S<int> s;
Y<> y_defaulted;

template<class V> struct S2 {
  template<Same<V> U> friend struct Y2;
};
template<Same<int> U> struct Y2 {};
S2<int> s2;

template<int v = 7> struct Y3 {};
template<class V> struct S3 {
  template<V v> friend struct Y3;
};
S3<int> s3;
}
";
    let (p, ()) = parse_with(src, false, |ast, _| {
        let ns = find_ns(ast, "N");
        let ny = find_ns_class_template(ast, ns, "Y");
        let (s_spec, s_fd) = spec_friends(ast, "S")[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(s_fd) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t), Some(s_spec));
        assert_eq!(ast.decls.get(t).ctx(), Some(ns));
        assert_eq!(ast.prev(t), Some(ny));
        assert_eq!(ast.first(t), ny);
        assert_eq!(nttp_head(ast, t), (0, vec!["int".to_owned()]));
        let info = ast.template_info(t).unwrap();
        let list = ast.templates.param_list(info.params);
        assert!(list.requires.is_some(), "substituted requires-clause must be present");
        let p0 = ast.lists.iter::<DeclId>(list.params).next().unwrap();
        assert!(
            ast.templates.defaults.get(p0).is_some(),
            "substituted default V{{}} -> int{{}} must be on instantiated parameter"
        );

        let ny2 = find_ns_class_template(ast, ns, "Y2");
        let (con_spec, con_decl) = spec_friends(ast, "S2")[0];
        let FriendTarget::Decl(t2) = ast.decls.friend_target(con_decl) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t2), Some(con_spec));
        assert_eq!(ast.prev(t2), Some(ny2));
        assert_eq!(ast.first(t2), ny2);
        let l2 = ast.templates.param_list(ast.template_info(t2).unwrap().params);
        assert_eq!(l2.depth, 0);
        let u_param = ast.lists.iter::<DeclId>(l2.params).next().unwrap();
        assert!(ast.template_parm(u_param).unwrap().constraint.is_some());

        let ny3 = find_ns_class_template(ast, ns, "Y3");
        let (inh_spec, inh_decl) = spec_friends(ast, "S3")[0];
        let FriendTarget::Decl(t3) = ast.decls.friend_target(inh_decl) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t3), Some(inh_spec));
        assert_eq!(ast.prev(t3), Some(ny3));
        assert_eq!(ast.first(t3), ny3);
        let l3 = ast.templates.param_list(ast.template_info(t3).unwrap().params);
        let p3 = ast.lists.iter::<DeclId>(l3.params).next().unwrap();
        assert!(
            ast.templates.inherited_defaults.get(p3).is_some(),
            "instantiated friend should inherit default from prior N::Y3"
        );
    });
    assert!(p.errors.is_empty(), "{:?}", p.errors);
}

/// No prior declaration: instantiating `S<int>` declares a hidden `Y` in `N`,
/// invisible to ordinary lookup until declared outside; a later declaration of
/// `Y` links `prev` to `S<int>`'s instantiated friend and gains access.
#[test]
fn no_prior_decl_hidden_until_declared_outside() {
    let hidden_lookup = "\
namespace N {
template<class V> struct S { template<V v> friend struct Y; };
S<int> s;
Y<0> y;
}
";
    let (p, ()) = parse_with(hidden_lookup, false, |ast, _| {
        let ns = find_ns(ast, "N");
        let (s_spec, s_fd) = spec_friends(ast, "S")[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(s_fd) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t), Some(s_spec));
        assert_eq!(ast.decls.get(t).ctx(), Some(ns));
        assert_eq!(ast.prev(t), None);
        assert_eq!(ast.decls.get(t).misc().friend(), FriendKind::Undeclared);
        assert_eq!(nttp_head(ast, t), (0, vec!["int".to_owned()]));
    });
    assert!(
        p.errors.iter().any(|e| e.contains("no template named 'Y'")),
        "hidden friend must not be visible to ordinary lookup: {:?}",
        p.errors
    );

    let declared_after = "\
namespace N {
template<class V> class S {
  int secret = 42;
  template<V v> friend struct Y;
};
S<int> s;
template<int> struct Y {
  static int get(const S<int>& x) { return x.secret; }
};
int v = Y<0>::get(s);
}
";
    let (p2, ()) = parse_with(declared_after, false, |ast, _| {
        let ns = find_ns(ast, "N");
        let ny = find_ns_class_template(ast, ns, "Y");
        let (s_spec, s_fd) = spec_friends(ast, "S")[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(s_fd) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t), Some(s_spec));
        assert_eq!(ast.decls.get(t).ctx(), Some(ns));
        assert_eq!(ast.prev(t), None);
        assert_eq!(ast.prev(ny), Some(t), "later N::Y must link prev to S<int>'s friend");
        assert_eq!(ast.first(ny), t);
        assert_eq!(ast.first(t), t);
        assert_eq!(nttp_head(ast, t), (0, vec!["int".to_owned()]));
    });
    assert!(p2.errors.is_empty(), "{:?}", p2.errors);
}

/// Mismatch case: `template<V v> friend struct Y;` with `template<long> struct Y {}`
/// instantiated as `S<int>` diagnoses the parameter type mismatch (matching
/// clang 19 and 22) and grants no friendship.
#[test]
fn mismatch_diagnoses_and_denies_access() {
    let src = "\
namespace N {
template<class V> class S {
  int secret = 42;
  template<V v> friend struct Y;
};
template<long> struct Y {
  static int get(const S<int>& x) { return x.secret; }
};
S<int> s;
int v = Y<0>::get(s);
}
";
    let (p, ()) = parse_with(src, false, |ast, _| {
        let ns = find_ns(ast, "N");
        let ny = find_ns_class_template(ast, ns, "Y");
        assert_eq!(ast.prev(ny), None);
        // N::Y must not be polluted with a mismatched redeclaration.
        assert_eq!(ast.latest(ny), ny);
    });
    assert!(
        p.errors.iter().any(|e| {
            e.contains(
                "template non-type parameter has a different type 'int' in template redeclaration",
            )
        }),
        "{:?}",
        p.diags
    );
    assert!(
        p.errors.iter().any(|e| e.contains("'secret' is a private member")),
        "mismatched friend must not grant access: {:?}",
        p.diags
    );
}

/// Instantiation-time lookup uses `ns` and its inline namespaces (plus
/// definition-time unnamed/using target captured on the pattern), NEVER the
/// point-of-instantiation scope (WP-3781):
/// - (a) `using namespace N::M;` at global POI -> accepted, friend in `N`;
/// - (b) `using namespace M;` in function POI -> accepted, friend in `N`;
/// - (d) unnamed namespace declared AFTER pattern -> accepted, friend in `N`;
/// - (`c_ok`) inline namespace declared AFTER pattern with matching head ->
///   accepted, friend redeclares `N::M::Y`.
#[test]
fn point_of_instantiation_scope_does_not_leak() {
    let case_a = "\
namespace N {
template<class V> struct S { template<V v> friend struct Y; };
namespace M { template<long> struct Y {}; }
}
using namespace N::M;
N::S<int> s;
";
    let (pa, ()) = parse_with(case_a, false, |ast, _| {
        let ns = find_ns(ast, "N");
        let (s_spec, s_fd) = spec_friends(ast, "S")[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(s_fd) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t), Some(s_spec));
        assert_eq!(ast.decls.get(t).ctx(), Some(ns), "case a: friend must be in N");
        assert_eq!(ast.prev(t), None, "case a: must not link to N::M::Y");
    });
    assert!(pa.errors.is_empty(), "case a unexpected errors: {:?}", pa.errors);

    let case_b = "\
namespace N {
template<class V> struct S { template<V v> friend struct Y; };
namespace M { template<long> struct Y {}; }
void g() { using namespace M; S<int> s; }
}
";
    let (pb, ()) = parse_with(case_b, false, |ast, _| {
        let ns = find_ns(ast, "N");
        let (s_spec, s_fd) = spec_friends(ast, "S")[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(s_fd) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t), Some(s_spec));
        assert_eq!(ast.decls.get(t).ctx(), Some(ns), "case b: friend must be in N");
        assert_eq!(ast.prev(t), None, "case b: must not link to N::M::Y");
    });
    assert!(pb.errors.is_empty(), "case b unexpected errors: {:?}", pb.errors);

    let case_d = "\
namespace N {
template<class V> struct S { template<V v> friend struct Y; };
namespace { template<long> struct Y {}; }
S<int> s;
}
";
    let (pd, ()) = parse_with(case_d, false, |ast, _| {
        let ns = find_ns(ast, "N");
        let (s_spec, s_fd) = spec_friends(ast, "S")[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(s_fd) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t), Some(s_spec));
        assert_eq!(ast.decls.get(t).ctx(), Some(ns), "case d: friend must be in N");
        assert_eq!(ast.prev(t), None, "case d: must not link to later unnamed-ns Y");
    });
    assert!(pd.errors.is_empty(), "case d unexpected errors: {:?}", pd.errors);

    let case_c_ok = "\
namespace N {
template<class V> struct S { template<V v> friend struct Y; };
inline namespace M { template<int> struct Y {}; }
S<int> s;
}
";
    let (pc, ()) = parse_with(case_c_ok, false, |ast, _| {
        let m = find_ns(ast, "M");
        let my = find_ns_class_template(ast, m, "Y");
        let (s_spec, s_fd) = spec_friends(ast, "S")[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(s_fd) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t), Some(s_spec));
        assert_eq!(ast.decls.get(t).ctx(), Some(m), "case c_ok: semantic ctx must be inline M");
        assert_eq!(ast.prev(t), Some(my), "case c_ok: friend must link to inline N::M::Y");
        assert_eq!(ast.first(t), my);
    });
    assert!(pc.errors.is_empty(), "case c_ok unexpected errors: {:?}", pc.errors);
}

/// Qualified friend class template: matching `S<int>` is accepted; mismatched
/// `S<long>` diagnoses with clang 19's wording; redefined default diagnoses.
#[test]
fn qualified_friend_class_template_head_checked_at_instantiation() {
    let qual_ok = "\
namespace N {
template<int v> struct Y;
template<class V> struct S { template<V v> friend struct N::Y; };
S<int> s;
}
";
    let (pq_ok, ()) = parse_with(qual_ok, false, |_, _| {});
    assert!(pq_ok.errors.is_empty(), "qualified S<int> unexpected errors: {:?}", pq_ok.errors);

    let qual_bad = "\
namespace N {
template<int v> struct Y;
template<class V> struct S { template<V v> friend struct N::Y; };
S<long> s;
}
";
    let (pq_bad, ()) = parse_with(qual_bad, false, |_, _| {});
    assert!(
        pq_bad.errors.iter().any(|e| {
            e.contains(
                "template non-type parameter has a different type 'long' in template redeclaration",
            )
        }),
        "qualified S<long> expected mismatch diag: {:?}",
        pq_bad.diags
    );

    let qual_def = "\
namespace N {
template<int v = 0> struct Y;
template<class V> struct S { template<V v = V{}> friend struct N::Y; };
S<int> s;
}
";
    let (pq_def, ()) = parse_with(qual_def, false, |_, _| {});
    assert!(
        pq_def.errors.iter().any(|e| e.contains("template parameter redefines default argument")),
        "qualified default redef expected diag: {:?}",
        pq_def.diags
    );
}

/// Using-declaration interactions at instantiation vs definition (WP-3781):
/// - `using Q::X;` (sibling namespace) AFTER `S` -> accepted, links to `Q::X`,
///   grants access (`clang++-19` matches).
/// - `using Q::X;` BEFORE `S` -> rejected at definition time ("declaration
///   conflicts with target of using declaration already in scope").
/// - Enclosed `using M::X;` BOTH before and after `S` -> accepted, links to
///   `N::M::X`, grants access.
#[test]
fn using_decl_friend_orders() {
    let q_after = "\
namespace Q { template<class> struct X; }
namespace N {
template<class T> class S { template<class> friend struct X; static constexpr int s = 5; };
using Q::X;
}
namespace Q { template<class U> struct X { static constexpr int v = N::S<U>::s; }; }
N::S<int> si;
static_assert(Q::X<int>::v == 5);
";
    let (sib_after, ()) = parse_with(q_after, false, |ast, _| {
        let q = find_ns(ast, "Q");
        let qx = find_ns_class_template(ast, q, "X");
        let (s_spec, s_fd) = spec_friends(ast, "S")[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(s_fd) else { panic!() };
        assert_eq!(ast.decls.lexical_ctx(t), Some(s_spec));
        assert_eq!(ast.decls.get(t).ctx(), Some(q));
        assert_eq!(ast.first(t), qx);
    });
    assert!(sib_after.errors.is_empty(), "q_after unexpected errors: {:?}", sib_after.errors);

    let q_before = "\
namespace Q { template<class> struct X; }
namespace N {
using Q::X;
template<class T> class S { template<class> friend struct X; static constexpr int s = 5; };
}
";
    let (sib_before, ()) = parse_with(q_before, false, |_, _| {});
    assert!(
        sib_before.errors.iter().any(|e| e
            .contains("declaration conflicts with target of using declaration already in scope")),
        "q_before expected using conflict diag: {:?}",
        sib_before.diags
    );

    let m_before = "\
namespace N {
namespace M { template<class> struct X; }
using M::X;
template<class T> class S { template<class> friend struct X; static constexpr int s = 5; };
namespace M { template<class U> struct X { static constexpr int v = N::S<U>::s; }; }
}
N::S<int> si;
static_assert(N::M::X<int>::v == 5);
";
    let (enc_before, ()) = parse_with(m_before, false, |ast, _| {
        let m = find_ns(ast, "M");
        let mx = find_ns_class_template(ast, m, "X");
        let (_, s_fd) = spec_friends(ast, "S")[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(s_fd) else { panic!() };
        assert_eq!(ast.decls.get(t).ctx(), Some(m));
        assert_eq!(ast.first(t), mx);
    });
    assert!(enc_before.errors.is_empty(), "m_before unexpected errors: {:?}", enc_before.errors);

    let m_after = "\
namespace N {
namespace M { template<class> struct X; }
template<class T> class S { template<class> friend struct X; static constexpr int s = 5; };
using M::X;
namespace M { template<class U> struct X { static constexpr int v = N::S<U>::s; }; }
}
N::S<int> si;
static_assert(N::M::X<int>::v == 5);
";
    let (enc_after, ()) = parse_with(m_after, false, |ast, _| {
        let m = find_ns(ast, "M");
        let mx = find_ns_class_template(ast, m, "X");
        let (_, s_fd) = spec_friends(ast, "S")[0];
        let FriendTarget::Decl(t) = ast.decls.friend_target(s_fd) else { panic!() };
        assert_eq!(ast.decls.get(t).ctx(), Some(m));
        assert_eq!(ast.first(t), mx);
    });
    assert!(enc_after.errors.is_empty(), "m_after unexpected errors: {:?}", enc_after.errors);
}
