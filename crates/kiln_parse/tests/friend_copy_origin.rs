//! Copy-origin accounting for expressions rebuilt during friend instantiation
//! (spec/ast.md §5.1, §18.9.4, §23.4.2; WP-5216).
//!
//! Covers:
//! - Reduced `streambuf_iterator` friend function template shape (no system
//!   headers), with 0/1/2 instantiations, unqualified and qualified (`n::`,
//!   `::n::`) names;
//! - Friend function template head and trailing `requires`-clauses (`A | B`,
//!   `requires(U a, U b) { a + b; }`), verifying they are not materialized
//!   during friend instantiation or redeclaration matching;
//! - Friend class template head constraints (`requires (A | B)`,
//!   `requires requires(U a, U b) { a + b; }`), verifying materialized copies
//!   carry `copy_origin` pointing to the pattern friend's head;
//! - Parameter-type, NTTP-type, `noexcept(expr)`, and non-template friend
//!   dependent expressions;
//! - 2-level nested class template friends (no transitive `copy_origin`
//!   chains);
//! - Both `-fclang-compat=19` and `-fclang-compat=22`, with `written_refs`
//!   both off and on, asserting zero unreachable expressions and unchanged
//!   entity rows.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, FriendTarget};
use kiln_ast::expr::ExprKind;
use kiln_ast::names::{DeclName, DeclNameKind};
use kiln_ast::{Ast, DeclId, ExprId, QualType, RawId, ReachableExpr};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse_ast(src: &str, clang_compat: u32, written_refs: bool) -> (Ast, SourceManager) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let opts = ParseOptions {
        std: Std::Cxx20,
        clang_compat,
        written_refs,
        written_ref_keys: written_refs,
        ..ParseOptions::default()
    };
    let dopts = DiagOptions { clang_compat, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    drop(engine);
    let errors: Vec<String> = sink
        .take()
        .into_iter()
        .filter(|d| matches!(d.level, Level::Error | Level::Fatal))
        .map(|d| d.message)
        .collect();
    assert!(
        errors.is_empty(),
        "unexpected errors at compat={clang_compat} written_refs={written_refs}:\n{errors:?}\nsource:\n{src}"
    );
    (tu.ast, sm)
}

fn decl_name(ast: &Ast, d: DeclId) -> String {
    ast.decls
        .get(d)
        .name()
        .as_ident()
        .map_or_else(String::new, |s| ast.symbols().as_str(s).to_owned())
}

fn is_implicit_wrapper(k: ExprKind) -> bool {
    matches!(
        k,
        ExprKind::ImplicitCastExpr
            | ExprKind::ConstantExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
    )
}

fn is_resolved_name_expr(k: ExprKind) -> bool {
    matches!(k, ExprKind::DeclRefExpr | ExprKind::MemberExpr)
}

fn dependent_name_of(ast: &Ast, e: ExprId) -> Option<DeclName> {
    match ast.exprs.get(e).kind() {
        ExprKind::UnresolvedLookupExpr => Some(ast.unresolved_name(e)),
        ExprKind::DependentScopeDeclRefExpr => Some(ast.dependent_scope_ref_name(e)),
        ExprKind::CXXDependentScopeMemberExpr => Some(ast.dependent_member_name(e)),
        _ => None,
    }
}

fn names_compatible(a: DeclName, b: DeclName) -> bool {
    a == b
        || (a.kind() == DeclNameKind::Conversion && b.kind() == DeclNameKind::Conversion)
        || (a.kind() == DeclNameKind::Destructor && b.kind() == DeclNameKind::Destructor)
}

fn name_origin_compatible(ast: &Ast, copy: ExprId, pat: ExprId) -> bool {
    let ck = ast.exprs.get(copy).kind();
    let pk = ast.exprs.get(pat).kind();
    let c_resolved = is_resolved_name_expr(ck);
    let p_resolved = is_resolved_name_expr(pk);
    if c_resolved && p_resolved {
        let dc = ast.exprs.decl(copy);
        let dp = ast.exprs.decl(pat);
        if ast.exprs.get(pat).ty() == QualType::OVERLOAD
            || ast.exprs.get(copy).ty() == QualType::OVERLOAD
        {
            return names_compatible(ast.decls.get(dc).name(), ast.decls.get(dp).name());
        }
        return same_or_instantiated_from(ast, dc, dp);
    }
    if c_resolved {
        if let Some(pname) = dependent_name_of(ast, pat) {
            return names_compatible(ast.decls.get(ast.exprs.decl(copy)).name(), pname);
        }
        return pk != ExprKind::UnresolvedMemberExpr;
    }
    if p_resolved && let Some(cname) = dependent_name_of(ast, copy) {
        return names_compatible(cname, ast.decls.get(ast.exprs.decl(pat)).name());
    }
    if let (Some(cname), Some(pname)) = (dependent_name_of(ast, copy), dependent_name_of(ast, pat))
    {
        return names_compatible(cname, pname);
    }
    true
}

/// Independent friend-ownership check for function template specializations:
/// inspects the pattern definition that actually produced the specialization's
/// body (checking whether it is lexically a written `DeclKind::Friend`
/// definition in `pat_friend_fn_decls`), rather than mirroring Sema's
/// `is_friend_function_template`.
fn is_friend_owned_spec(
    ast: &Ast,
    spec_decl: DeclId,
    tmpl: DeclId,
    pat_friend_fn_decls: &BTreeSet<DeclId>,
) -> bool {
    if ast.decls.function(spec_decl).is_some_and(|f| f.body.is_some()) {
        let pdef = ast.instantiated_from(spec_decl).map(|p| ast.definition(p).unwrap_or(p));
        return pdef.is_some_and(|p| pat_friend_fn_decls.contains(&p));
    }
    let Some(pat) = ast.template_info(tmpl).and_then(|ti| ti.pattern) else {
        return false;
    };
    if let Some(def) = ast.definition(pat) {
        return pat_friend_fn_decls.contains(&def);
    }
    ast.redecls_of(pat).all(|r| ast.decls.get(r).misc().friend() != FriendKind::None)
}

/// Checks every global reach, per-friend reach, and written-ref invariant on
/// `ast`:
/// - zero orphaned friend-copy entries over the entire AST;
/// - `ReachableExpr::{is_copy, copy_origin}` agrees with `Ast::is_friend_copy`
///   and `Ast::copy_origin`;
/// - no transitive `copy_origin` chains and no self-edges exposed by
///   `Ast::copy_origin`;
/// - every expression reached from an instantiated friend (or friend function
///   template specialization) is either shared directly from a written friend
///   (`!is_copy`), a copy with `copy_origin == Some(orig)` inside a written
///   friend (never inside an out-of-line namespace declaration, entity-compatible
///   for `DeclRefExpr`, and precise with respect to same-kind pattern nodes at
///   the same source location), or a synthesized copy without a pattern
///   original (`is_copy && copy_origin.is_none()`);
/// - `WrittenRefs::pattern_node_entries` flags agree with `Ast::is_friend_copy`
///   and `Ast::copy_origin`.
#[track_caller]
fn verify_pattern_node_entries(ast: &Ast, ctx_label: &str) {
    for p in ast.written_refs.pattern_node_entries(ast) {
        let orig = ast.written_refs.pattern_node_copy_origin(ast, p.node);
        assert_eq!(p.copy_origin, orig, "{ctx_label}: pattern_node_copy_origin mismatch");
        assert_eq!(
            p.is_copy,
            ast.written_refs.pattern_node_is_copy(ast, p.node),
            "{ctx_label}: pattern_node_is_copy method mismatch"
        );
        if let Some(e) = p.node.expr() {
            assert_eq!(
                p.copy_origin,
                ast.copy_origin(e),
                "{ctx_label}: pattern_node expr mismatch"
            );
            assert_eq!(
                p.is_copy,
                ast.is_friend_copy(e),
                "{ctx_label}: pattern_node is_friend_copy mismatch"
            );
        }
        if let Some(o) = p.copy_origin {
            assert!(p.is_copy, "{ctx_label}: pattern_node copy_origin requires is_copy");
            assert!(!ast.is_friend_copy(o), "{ctx_label}: transitive pattern_node copy_origin");
        }
    }
}

#[track_caller]
#[allow(clippy::too_many_lines)]
fn verify_friend_accounting(
    ast: &Ast,
    sm: &SourceManager,
    ctx_label: &str,
    allow_eval_only_orphans: bool,
) -> (Vec<DeclId>, Vec<DeclId>) {
    let orphans = ast.unreachable_exprs();
    if allow_eval_only_orphans {
        for &e in &orphans {
            let loc = sm
                .line_col(ast.exprs.get(e).loc())
                .map_or_else(|| "-".to_owned(), |lc| format!("{}:{}", lc.line, lc.col));
            assert!(
                !ast.is_friend_copy(e),
                "{ctx_label}: orphaned friend copy e{} ({:?} @{loc}) -> {:?}",
                e.raw(),
                ast.exprs.get(e).kind(),
                ast.copy_origin(e)
            );
        }
    } else {
        assert!(
            orphans.is_empty(),
            "{ctx_label}: expected zero unreachable exprs, found {orphans:?}"
        );
    }

    // Global reach map.
    let global = ast.reachable_expr_entries();
    let global_map: BTreeMap<ExprId, ReachableExpr> =
        global.iter().copied().map(|e| (e.expr, e)).collect();
    for entry in &global {
        let orig = ast.copy_origin(entry.expr);
        assert_eq!(entry.copy_origin, orig, "{ctx_label}: global copy_origin mismatch");
        assert_eq!(
            entry.is_copy,
            ast.is_friend_copy(entry.expr),
            "{ctx_label}: global is_copy mismatch"
        );
        if let Some(o) = orig {
            assert!(entry.is_copy, "{ctx_label}: copy_origin requires is_copy");
            assert_ne!(o, entry.expr, "{ctx_label}: self copy_origin on e{}", entry.expr.raw());
            assert!(
                !ast.is_friend_copy(o),
                "{ctx_label}: transitive copy_origin e{} -> e{} -> {:?}",
                entry.expr.raw(),
                o.raw(),
                ast.copy_origin(o)
            );
        }
    }

    let mut pat_friends = Vec::new();
    let mut pat_friend_fn_decls = BTreeSet::new();
    let mut inst_friends = Vec::new();
    let mut fn_specs = Vec::new();
    let mut out_of_line_exprs = BTreeSet::new();

    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if n.kind() == DeclKind::Friend {
            let Some(c) = n.ctx() else { continue };
            let is_pat = ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX)
                || (ast.spec_info(c).is_none() && ast.instantiated_from(c).is_none());
            if is_pat {
                pat_friends.push(d);
                if let FriendTarget::Decl(t) = ast.decls.friend_target(d) {
                    if ast.decls.get(t).kind().is_function() {
                        pat_friend_fn_decls.insert(t);
                    } else if let Some(p) = ast.template_info(t).and_then(|ti| ti.pattern) {
                        pat_friend_fn_decls.insert(p);
                    }
                }
            } else {
                inst_friends.push(d);
            }
            continue;
        }
        if n.kind() == DeclKind::Function
            && let Some((_, info)) = ast.spec_info(d)
        {
            fn_specs.push((d, info.template));
            continue;
        }
        // Out-of-line namespace/TU declarations (not friend-owned).
        let in_ns_or_tu = n.ctx().is_some_and(|c| {
            matches!(ast.decls.get(c).kind(), DeclKind::TranslationUnit | DeclKind::Namespace)
        });
        if in_ns_or_tu
            && n.misc().friend() == FriendKind::None
            && matches!(
                n.kind(),
                DeclKind::FunctionTemplate | DeclKind::ClassTemplate | DeclKind::Function
            )
        {
            for r in ast.decl_reachable_exprs(d) {
                out_of_line_exprs.insert(r.expr);
            }
        }
    }
    for (spec_d, tmpl) in fn_specs {
        if is_friend_owned_spec(ast, spec_d, tmpl, &pat_friend_fn_decls) {
            inst_friends.push(spec_d);
        }
    }

    let mut all_pat_friend_exprs = BTreeSet::new();
    let mut pat_by_key: BTreeMap<(u32, u32), Vec<ExprId>> = BTreeMap::new();
    for &fd in &pat_friends {
        for r in ast.decl_reachable_exprs(fd) {
            if !r.is_copy && all_pat_friend_exprs.insert(r.expr) {
                let n = ast.exprs.get(r.expr);
                if n.loc().is_valid() {
                    pat_by_key.entry((n.loc().to_raw(), n.kind() as u32)).or_default().push(r.expr);
                }
            }
        }
    }

    let mut inst_friend_exprs = BTreeSet::new();
    for &fd in &inst_friends {
        for r in ast.decl_reachable_exprs(fd) {
            inst_friend_exprs.insert(r.expr);
            assert_eq!(
                r.copy_origin,
                ast.copy_origin(r.expr),
                "{ctx_label}: decl_reachable_exprs copy_origin mismatch on e{}",
                r.expr.raw()
            );
            assert_eq!(
                r.is_copy,
                ast.is_friend_copy(r.expr),
                "{ctx_label}: decl_reachable_exprs is_copy mismatch on e{}",
                r.expr.raw()
            );
            assert_eq!(
                global_map.get(&r.expr).copied(),
                Some(r),
                "{ctx_label}: decl_reachable_exprs e{} must agree with global reach",
                r.expr.raw()
            );
            if let Some(orig) = r.copy_origin {
                assert!(r.is_copy, "{ctx_label}: copy_origin requires is_copy");
                assert!(
                    all_pat_friend_exprs.contains(&orig),
                    "{ctx_label}: copy e{} ({:?}) points to e{} ({:?}) which is not in any pattern friend",
                    r.expr.raw(),
                    ast.exprs.get(r.expr).kind(),
                    orig.raw(),
                    ast.exprs.get(orig).kind()
                );
                assert!(
                    !out_of_line_exprs.contains(&orig),
                    "{ctx_label}: copy e{} points to out-of-line decl expr e{}",
                    r.expr.raw(),
                    orig.raw()
                );
                assert!(
                    !ast.is_friend_copy(orig),
                    "{ctx_label}: copy e{} points transitively to e{}",
                    r.expr.raw(),
                    orig.raw()
                );
                assert!(
                    name_origin_compatible(ast, r.expr, orig),
                    "{ctx_label}: name-expr copy e{} ({:?}) points to incompatible name expr e{} ({:?})",
                    r.expr.raw(),
                    ast.exprs.get(r.expr).kind(),
                    orig.raw(),
                    ast.exprs.get(orig).kind()
                );
                let n = ast.exprs.get(r.expr);
                if !is_implicit_wrapper(n.kind())
                    && n.loc().is_valid()
                    && let Some(cands) = pat_by_key.get(&(n.loc().to_raw(), n.kind() as u32))
                {
                    let ok: Vec<ExprId> = cands
                        .iter()
                        .copied()
                        .filter(|&p| name_origin_compatible(ast, r.expr, p))
                        .collect();
                    assert!(
                        ok.is_empty() || ok.contains(&orig),
                        "{ctx_label}: imprecise origin on e{} ({:?} @{:?}) -> e{} ({:?}); same-kind candidates at loc: {ok:?}",
                        r.expr.raw(),
                        n.kind(),
                        sm.line_col(n.loc()),
                        orig.raw(),
                        ast.exprs.get(orig).kind()
                    );
                }
            } else if r.is_copy {
                let n = ast.exprs.get(r.expr);
                if !is_implicit_wrapper(n.kind())
                    && n.loc().is_valid()
                    && let Some(cands) = pat_by_key.get(&(n.loc().to_raw(), n.kind() as u32))
                {
                    let ok: Vec<ExprId> = cands
                        .iter()
                        .copied()
                        .filter(|&p| name_origin_compatible(ast, r.expr, p))
                        .collect();
                    assert!(
                        ok.is_empty(),
                        "{ctx_label}: synthesized copy e{} ({:?} @{:?}) has compatible same-kind pattern candidates at loc: {ok:?}",
                        r.expr.raw(),
                        n.kind(),
                        sm.line_col(n.loc())
                    );
                }
            } else {
                assert!(
                    all_pat_friend_exprs.contains(&r.expr),
                    "{ctx_label}: unaccounted non-copy expr e{} ({:?}) reached from instantiated friend d{}",
                    r.expr.raw(),
                    ast.exprs.get(r.expr).kind(),
                    fd.raw()
                );
            }
        }
    }

    // Global ownership check: no expression outside instantiated friend-owned
    // declarations may carry `is_friend_copy`.
    for entry in &global {
        if entry.is_copy {
            assert!(
                inst_friend_exprs.contains(&entry.expr),
                "{ctx_label}: non-friend expression e{} ({:?} @{:?}) is marked is_friend_copy -> {:?}",
                entry.expr.raw(),
                ast.exprs.get(entry.expr).kind(),
                sm.line_col(ast.exprs.get(entry.expr).loc()),
                entry.copy_origin
            );
        }
    }

    verify_pattern_node_entries(ast, ctx_label);

    (pat_friends, inst_friends)
}

const STREAMBUF_BASE: &str = r"
template <bool, class T> struct EnableIf {};
template <class T> struct EnableIf<true, T> { using type = T; };
template <class T> struct IsChar { static constexpr bool value = false; };
template <> struct IsChar<char> { static constexpr bool value = true; };

template <class C> struct Iter;
template <class C>
typename EnableIf<IsChar<C>::value, int>::type find_it(Iter<C>);

template <class C> struct Iter {
  template <class C2>
  friend typename EnableIf<IsChar<C2>::value, int>::type find_it(Iter<C2>);
};

namespace n {
template <class C> struct QIter;
template <class C>
typename EnableIf<IsChar<C>::value, int>::type qfind(QIter<C>);
template <class C>
auto qfind_g(QIter<C>) -> typename EnableIf<IsChar<C>::value, int>::type;

template <class C> struct QIter {
  template <class C2>
  friend typename EnableIf<IsChar<C2>::value, int>::type n::qfind(QIter<C2>);
  template <class C2>
  friend auto ::n::qfind_g(QIter<C2>) -> typename EnableIf<IsChar<C2>::value, int>::type;
};
}
";

#[test]
fn streambuf_iterator_return_type_dependent_expr_0_1_2_instantiations() {
    let cases = [
        ("0_inst", String::from(STREAMBUF_BASE), 0usize),
        ("1_inst", format!("{STREAMBUF_BASE}\nIter<char> ic;\nn::QIter<char> qic;\n"), 3usize),
        (
            "2_inst",
            format!(
                "{STREAMBUF_BASE}\nIter<char> ic;\nIter<int> ii;\nn::QIter<char> qic;\nn::QIter<int> qii;\n"
            ),
            6usize,
        ),
    ];

    for compat in [19, 22] {
        for written_refs in [false, true] {
            for (tag, src, expected_inst_friends) in &cases {
                let label = format!("streambuf/{tag}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast(src, compat, written_refs);
                // Only the evaluation-only `true` NTTP in `EnableIf<true, T>`
                // (spec/ast.md §5.1 category 3); friend instantiations add
                // zero unreachable expressions across 0/1/2 instantiations.
                assert_eq!(
                    ast.unreachable_exprs().len(),
                    1,
                    "{label}: friend instantiation must not add unreachable exprs"
                );
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 3, "{label}: 3 pattern friends");
                assert_eq!(inst_friends.len(), *expected_inst_friends, "{label}: inst friends");

                // Pattern friends themselves must have zero copies.
                for &fd in &pat_friends {
                    let reach = ast.decl_reachable_exprs(fd);
                    assert!(
                        reach.iter().any(|r| {
                            ast.exprs.get(r.expr).kind() == ExprKind::DependentScopeDeclRefExpr
                        }),
                        "{label}: pattern friend d{} must reach DependentScopeDeclRefExpr",
                        fd.raw()
                    );
                    assert!(
                        reach.iter().all(|r| !r.is_copy),
                        "{label}: pattern friend d{} must have no copies",
                        fd.raw()
                    );
                }

                // Every instantiated friend must copy IsChar<C2>::value and
                // point directly to its own pattern friend's original (never
                // the out-of-line namespace declaration's operand).
                let mut total_dep_copies = 0usize;
                for &fd in &inst_friends {
                    let reach = ast.decl_reachable_exprs(fd);
                    let dep_copies: Vec<ReachableExpr> = reach
                        .into_iter()
                        .filter(|r| {
                            ast.exprs.get(r.expr).kind() == ExprKind::DependentScopeDeclRefExpr
                        })
                        .collect();
                    assert_eq!(
                        dep_copies.len(),
                        1,
                        "{label}: inst friend d{} must reach exactly 1 DependentScopeDeclRefExpr",
                        fd.raw()
                    );
                    assert!(dep_copies[0].is_copy, "{label}: inst friend operand must be a copy");
                    let orig = dep_copies[0].copy_origin.expect("copy_origin");
                    assert_eq!(
                        ast.exprs.get(orig).kind(),
                        ExprKind::DependentScopeDeclRefExpr,
                        "{label}: copy_origin must be the pattern DependentScopeDeclRefExpr"
                    );
                    total_dep_copies += 1;

                    // Entity rows unchanged: the instantiated friend links to
                    // the out-of-line namespace declaration's first decl.
                    let FriendTarget::Decl(ft) = ast.decls.friend_target(fd) else {
                        panic!("{label}: expected FriendTarget::Decl");
                    };
                    let first = ast.first(ft);
                    assert_ne!(first, ft, "{label}: inst friend must link to out-of-line first");
                    assert_eq!(
                        ast.entity_key(ft),
                        ast.entity_key(first),
                        "{label}: entity_key must match out-of-line declaration"
                    );
                }
                assert_eq!(total_dep_copies, *expected_inst_friends, "{label}");

                if *expected_inst_friends == 0 {
                    assert!(
                        ast.reachable_expr_entries().iter().all(|r| !r.is_copy),
                        "{label}: 0 instantiations must produce zero copy_origin rows"
                    );
                }
            }
        }
    }
}

const FN_CONSTRAINT_BASE: &str = r"
template <class T> struct Traits {
  static constexpr bool a = true;
  static constexpr bool b = false;
};

template <class U>
  requires (Traits<U>::a | Traits<U>::b)
void fn_or(U);

template <class U>
  requires requires(U a, U b) { a + b; }
void fn_req(U);

template <class T> struct Host {
  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend void fn_or(U);

  template <class U>
    requires requires(U a, U b) { a + b; }
  friend void fn_req(U);
};

namespace n {
template <class U>
  requires (Traits<U>::a | Traits<U>::b)
void qfn(U);

template <class T> struct QHost {
  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend void n::qfn(U);
  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend void ::n::qfn(U);
};
}

template <class U>
  requires (Traits<U>::a | Traits<U>::b)
void fn_or(U) {}

template <class U>
  requires requires(U a, U b) { a + b; }
void fn_req(U) {}
";

#[test]
fn friend_function_template_head_constraints_are_not_materialized() {
    let cases = [
        ("0_inst", String::from(FN_CONSTRAINT_BASE), 0usize),
        ("1_inst", format!("{FN_CONSTRAINT_BASE}\nHost<int> h1;\nn::QHost<int> qh1;\n"), 4usize),
        (
            "2_inst",
            format!(
                "{FN_CONSTRAINT_BASE}\nHost<int> h1;\nHost<long> h2;\nn::QHost<int> qh1;\nn::QHost<long> qh2;\n"
            ),
            8usize,
        ),
    ];

    for compat in [19, 22] {
        for written_refs in [false, true] {
            for (tag, src, expected_inst_friends) in &cases {
                let label = format!("fn_constraints/{tag}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast(src, compat, written_refs);
                let (pat_friends, inst_friends) =
                    verify_friend_accounting(&ast, &sm, &label, false);
                assert_eq!(pat_friends.len(), 4, "{label}");
                assert_eq!(inst_friends.len(), *expected_inst_friends, "{label}");

                // For friend function templates, head requires-clauses are
                // shared by ExprId (not materialized) and redeclaration
                // matching compares them read-only via DepthShift +
                // ProfileRemap. Every BinaryOperator (`|`, `+`) reached from
                // each instantiated friend is therefore the pattern's own
                // original (`!is_copy`).
                for &fd in &inst_friends {
                    let reach = ast.decl_reachable_exprs(fd);
                    assert!(
                        reach
                            .iter()
                            .any(|r| ast.exprs.get(r.expr).kind() == ExprKind::BinaryOperator),
                        "{label}: inst friend d{} must reach BinaryOperator constraint",
                        fd.raw()
                    );
                    assert!(
                        reach.iter().all(|r| !r.is_copy),
                        "{label}: friend function template head constraints must not materialize copies: {reach:?}"
                    );
                }
            }
        }
    }
}

const CLASS_CONSTRAINT_BASE: &str = r"
template <class T> struct Traits {
  static constexpr bool a = true;
  static constexpr bool b = false;
};

template <class U>
  requires (Traits<U>::a | Traits<U>::b)
struct Box {};

namespace n {
template <class U>
  requires requires(U a, U b) { a + b; }
struct QBox {};
}

template <class T> struct Host {
  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend struct Box;

  template <class U>
    requires requires(U a, U b) { a + b; }
  friend struct n::QBox;

  template <class U>
    requires requires(U a, U b) { a + b; }
  friend struct ::n::QBox;

  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend struct FreshBox;
};
";

#[test]
fn friend_class_template_head_constraints_are_marked_as_copies() {
    let cases = [
        ("0_inst", String::from(CLASS_CONSTRAINT_BASE), 0usize),
        ("1_inst", format!("{CLASS_CONSTRAINT_BASE}\nHost<int> h1;\n"), 4usize),
        ("2_inst", format!("{CLASS_CONSTRAINT_BASE}\nHost<int> h1;\nHost<long> h2;\n"), 8usize),
    ];

    for compat in [19, 22] {
        for written_refs in [false, true] {
            for (tag, src, expected_inst_friends) in &cases {
                let label = format!("class_constraints/{tag}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast(src, compat, written_refs);
                let (pat_friends, inst_friends) =
                    verify_friend_accounting(&ast, &sm, &label, false);
                assert_eq!(pat_friends.len(), 4, "{label}");
                assert_eq!(inst_friends.len(), *expected_inst_friends, "{label}");

                for &fd in &inst_friends {
                    let reach = ast.decl_reachable_exprs(fd);
                    let binops: Vec<ReachableExpr> = reach
                        .iter()
                        .copied()
                        .filter(|r| ast.exprs.get(r.expr).kind() == ExprKind::BinaryOperator)
                        .collect();
                    assert_eq!(
                        binops.len(),
                        1,
                        "{label}: inst friend class d{} must reach its BinaryOperator",
                        fd.raw()
                    );
                    assert!(
                        binops[0].is_copy,
                        "{label}: friend class head BinaryOperator must be marked as a copy"
                    );
                    let orig = binops[0].copy_origin.expect("copy_origin");
                    assert_eq!(
                        ast.exprs.get(orig).kind(),
                        ExprKind::BinaryOperator,
                        "{label}: BinaryOperator copy_origin must be pattern BinaryOperator"
                    );
                }
            }
        }
    }
}

const PARAM_NTTP_NOEXCEPT_TRAILING: &str = r"
template <unsigned N> struct Sized { using type = int; };
template <class T> struct Flag {
  static constexpr bool nothrow = true;
  static constexpr bool a = true;
  static constexpr bool b = false;
};

template <class U>
void trailing_fn(U) requires (Flag<U>::a | Flag<U>::b);

template <class T> struct Pack {
  template <class U>
  friend void with_param(Pack<T>, Sized<sizeof(U) + sizeof(T)>);

  template <class U, Sized<sizeof(U) + sizeof(T)>* P>
  friend void with_nttp(Pack<T>, U);

  template <class U>
  friend void with_noexcept(Pack<T>, U) noexcept(Flag<T>::nothrow && Flag<U>::nothrow);

  template <class U>
  friend void with_noexcept_shared(U) noexcept(Flag<U>::nothrow);

  template <class U>
  friend void trailing_fn(U) requires (Flag<U>::a | Flag<U>::b);

  friend Sized<sizeof(T)> make_one(Pack<T>) noexcept(Flag<T>::nothrow);
};

Pack<int> p1;
Pack<double> p2;
bool nx1 = noexcept(make_one(p1));
bool nx2 = noexcept(make_one(p2));
";

#[test]
fn friend_param_nttp_noexcept_and_trailing_requires() {
    for compat in [19, 22] {
        for written_refs in [false, true] {
            let label = format!("param_nttp_noexcept/compat={compat}/refs={written_refs}");
            let (ast, sm) = parse_ast(PARAM_NTTP_NOEXCEPT_TRAILING, compat, written_refs);
            let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
            assert_eq!(pat_friends.len(), 6, "{label}");
            assert_eq!(inst_friends.len(), 12, "{label}");

            let mut saw_param_copy = false;
            let mut saw_nttp_copy = false;
            let mut saw_noexcept_copy = false;
            let mut saw_nontemplate_copy = false;
            let mut saw_trailing_unmaterialized = false;

            for &fd in &inst_friends {
                let target_name = match ast.decls.friend_target(fd) {
                    FriendTarget::Decl(d) => decl_name(&ast, d),
                    FriendTarget::Type { .. } => String::new(),
                };
                let reach = ast.decl_reachable_exprs(fd);
                match target_name.as_str() {
                    "with_param" => {
                        saw_param_copy |= reach.iter().any(|r| {
                            r.is_copy && ast.exprs.get(r.expr).kind() == ExprKind::BinaryOperator
                        });
                    }
                    "with_nttp" => {
                        saw_nttp_copy |= reach.iter().any(|r| {
                            r.is_copy && ast.exprs.get(r.expr).kind() == ExprKind::BinaryOperator
                        });
                    }
                    "with_noexcept" | "with_noexcept_shared" => {
                        saw_noexcept_copy |= reach.iter().any(|r| r.is_copy);
                    }
                    "trailing_fn" => {
                        assert!(
                            reach.iter().all(|r| !r.is_copy),
                            "{label}: trailing requires-clause on friend function template must not materialize copies"
                        );
                        saw_trailing_unmaterialized |= reach
                            .iter()
                            .any(|r| ast.exprs.get(r.expr).kind() == ExprKind::BinaryOperator);
                    }
                    "make_one" => {
                        saw_nontemplate_copy |= reach.iter().any(|r| r.is_copy);
                    }
                    other => panic!("{label}: unexpected friend target {other}"),
                }
            }
            assert!(saw_param_copy, "{label}: missing param-type copy");
            assert!(saw_nttp_copy, "{label}: missing NTTP-type copy");
            assert!(saw_noexcept_copy, "{label}: missing noexcept copy");
            assert!(saw_nontemplate_copy, "{label}: missing non-template friend copy");
            assert!(saw_trailing_unmaterialized, "{label}: missing trailing requires check");
        }
    }
}

const NESTED_CLASS_TEMPLATE_FRIEND: &str = r"
template <bool, class T> struct EnableIf {};
template <class T> struct EnableIf<true, T> { using type = T; };
template <class T> struct IsChar { static constexpr bool value = false; };
template <> struct IsChar<char> { static constexpr bool value = true; };

template <class A> struct Outer {
  template <class B> struct Inner {
    template <class C>
    friend typename EnableIf<IsChar<C>::value, A>::type nested_fn(Inner<B>, C);
  };
};

Outer<int>::Inner<char> o1;
Outer<long>::Inner<double> o2;
";

#[test]
fn nested_class_template_friend_collapses_copy_origin_to_outermost_pattern() {
    for compat in [19, 22] {
        for written_refs in [false, true] {
            let label = format!("nested/compat={compat}/refs={written_refs}");
            let (ast, sm) = parse_ast(NESTED_CLASS_TEMPLATE_FRIEND, compat, written_refs);
            let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
            // Outer's Inner pattern is instantiated directly into
            // Outer<int>::Inner<char> and Outer<long>::Inner<double>.
            assert_eq!(pat_friends.len(), 1, "{label}");
            assert_eq!(inst_friends.len(), 2, "{label}");

            // Find the outermost pattern friend's DependentScopeDeclRefExpr
            // (the one with no copy_origin).
            let root_exprs: Vec<ExprId> = pat_friends
                .iter()
                .flat_map(|&fd| ast.decl_reachable_exprs(fd))
                .filter(|r| {
                    !r.is_copy
                        && ast.exprs.get(r.expr).kind() == ExprKind::DependentScopeDeclRefExpr
                })
                .map(|r| r.expr)
                .collect();
            assert_eq!(root_exprs.len(), 1, "{label}: exactly one outermost pattern root expr");
            let root_e = root_exprs[0];

            let mut copy_count = 0usize;
            for &fd in &inst_friends {
                for r in ast.decl_reachable_exprs(fd) {
                    if ast.exprs.get(r.expr).kind() == ExprKind::DependentScopeDeclRefExpr {
                        assert!(r.is_copy, "{label}: e{} must be marked copy", r.expr.raw());
                        assert_eq!(
                            r.copy_origin,
                            Some(root_e),
                            "{label}: e{} must point directly to outermost root e{}",
                            r.expr.raw(),
                            root_e.raw()
                        );
                        assert!(
                            ast.copy_origin(root_e).is_none(),
                            "{label}: root e{} must not itself be a copy",
                            root_e.raw()
                        );
                        copy_count += 1;
                    }
                }
            }
            assert_eq!(copy_count, 2, "{label}: 2 instantiated nested friend copies");
        }
    }
}

const CROSS_DECL_LEAK_REPRO: &str = r"
template <class T> struct Ctx;
template <class O, class C> O vfmt(O, const C*, const int* = nullptr);
template <class T> struct Ctx {
  template <class O, class C> friend O vfmt(O, const C*, const int*);
};
Ctx<int> c;

template <class T> T&& dv(int);
template <class T> auto declv() noexcept -> decltype(dv<T>(0));
template <class T> struct R {
  friend void im(R) noexcept(noexcept(declv<T&>())) {}
};
R<int> r;
int main() { im(r); }
";

const REDUCED_REVERSE_ITERATOR_ITER_MOVE: &str = r"
template <class T> T&& dv_impl(int);
template <class T> auto declval_fn() noexcept -> decltype(dv_impl<T>(0));
template <class T> struct IsNothrowCopy { static constexpr bool value = true; };
template <class It> struct IterMoveOp {
  template <class T>
  static auto call(T&& x) noexcept(noexcept(*x)) -> decltype(*x);
};

template <class O, class C> O format_out(O, const C*, const int* = nullptr);

template <class It> struct RevIter {
  It current;
  template <class O, class C>
  friend O format_out(O, const C*, const int*);

  friend constexpr auto iter_move(const RevIter& x)
    noexcept(IsNothrowCopy<It>::value && noexcept(IterMoveOp<It>::call(declval_fn<It&>())))
    -> decltype(IterMoveOp<It>::call(declval_fn<It&>()))
  {
    auto tmp = x.current;
    return IterMoveOp<It>::call(tmp);
  }
};

RevIter<int*> ri{nullptr};
bool nx = noexcept(iter_move(ri));
";

#[test]
fn decl_reachable_exprs_does_not_leak_inherited_defaults_or_callee_types() {
    for compat in [19, 22] {
        for written_refs in [false, true] {
            for (tag, src) in [
                ("leak_repro", CROSS_DECL_LEAK_REPRO),
                ("reduced_iter_move", REDUCED_REVERSE_ITERATOR_ITER_MOVE),
            ] {
                let label = format!("{tag}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast(src, compat, written_refs);
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 2, "{label}: 2 pattern friends");
                assert_eq!(inst_friends.len(), 2, "{label}: 2 instantiated friends");

                // The inherited `= nullptr` parameter default belongs to the
                // out-of-line declaration (`vfmt` / `format_out`), never to
                // the pattern or instantiated friend.
                for &fd in pat_friends.iter().chain(&inst_friends) {
                    for r in ast.decl_reachable_exprs(fd) {
                        assert_ne!(
                            ast.exprs.get(r.expr).kind(),
                            ExprKind::CXXNullPtrLiteralExpr,
                            "{label}: inherited nullptr default leaked into friend d{}",
                            fd.raw()
                        );
                    }
                }

                // In `im` / `iter_move`, the resolved callee `DeclRefExpr` for
                // `declv` / `declval_fn` must point to the pattern callee
                // `UnresolvedLookupExpr` at the exact same source location
                // (never the enclosing `CallExpr`).
                let mut saw_callee_copy = false;
                for &fd in &inst_friends {
                    for r in ast.decl_reachable_exprs(fd) {
                        if r.is_copy && ast.exprs.get(r.expr).kind() == ExprKind::DeclRefExpr {
                            let orig = r.copy_origin.expect("copy_origin");
                            if ast.exprs.get(orig).kind() == ExprKind::UnresolvedLookupExpr {
                                let c_lc = sm.line_col(ast.exprs.get(r.expr).loc());
                                let o_lc = sm.line_col(ast.exprs.get(orig).loc());
                                assert_eq!(
                                    c_lc,
                                    o_lc,
                                    "{label}: callee copy e{} and origin e{} must share loc",
                                    r.expr.raw(),
                                    orig.raw()
                                );
                                saw_callee_copy = true;
                            }
                        }
                    }
                }
                assert!(
                    saw_callee_copy,
                    "{label}: expected resolved callee copy pointing to pattern UnresolvedLookupExpr"
                );
            }
        }
    }
}

const NODE_CORRESPONDENCE_REPRO: &str = "\
template <int M> struct Y { static constexpr int v = M; };
template <class T, int N = sizeof(T)> struct Z {
  template <class U> friend auto zg(Z, U) -> decltype(Y<N>::v + U{}) { return 0; }
};
Z<int> zi;

template <class T> T&& dv2(int);
template <class T> auto declv2() noexcept -> decltype(dv2<T>(0));
template <class T> int take_pair(T, int);

template <class T> struct CallHost {
  template <class U>
  friend auto call_fn(CallHost, U) -> decltype(take_pair(declv2<T&>(), U{}));
};
CallHost<int> ch;
";

#[test]
fn copy_origin_matches_exact_child_counterpart_for_init_lists_and_callees() {
    for compat in [19, 22] {
        for written_refs in [false, true] {
            let label = format!("node_corresp/compat={compat}/refs={written_refs}");
            let (ast, sm) = parse_ast(NODE_CORRESPONDENCE_REPRO, compat, written_refs);
            let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
            assert_eq!(pat_friends.len(), 2, "{label}");
            assert_eq!(inst_friends.len(), 2, "{label}");

            let mut saw_init_list = 0usize;
            let mut saw_unresolved_construct = 0usize;
            let mut saw_resolved_callee = 0usize;
            let mut saw_unresolved_callee = 0usize;

            for &fd in &inst_friends {
                for r in ast.decl_reachable_exprs(fd) {
                    let Some(orig) = r.copy_origin else { continue };
                    let ck = ast.exprs.get(r.expr).kind();
                    let ok = ast.exprs.get(orig).kind();
                    let c_lc = sm.line_col(ast.exprs.get(r.expr).loc());
                    let o_lc = sm.line_col(ast.exprs.get(orig).loc());
                    match ck {
                        ExprKind::InitListExpr => {
                            assert_eq!(
                                ok,
                                ExprKind::InitListExpr,
                                "{label}: InitListExpr copy e{} @{c_lc:?} must point to pattern InitListExpr, not {ok:?} @{o_lc:?}",
                                r.expr.raw()
                            );
                            assert_eq!(
                                c_lc, o_lc,
                                "{label}: InitListExpr copy and origin must match location"
                            );
                            saw_init_list += 1;
                        }
                        ExprKind::CXXUnresolvedConstructExpr => {
                            assert_eq!(
                                ok,
                                ExprKind::CXXUnresolvedConstructExpr,
                                "{label}: CXXUnresolvedConstructExpr copy must point to pattern CXXUnresolvedConstructExpr"
                            );
                            assert_eq!(c_lc, o_lc, "{label}: construct copy loc mismatch");
                            saw_unresolved_construct += 1;
                        }
                        ExprKind::DeclRefExpr if ok == ExprKind::UnresolvedLookupExpr => {
                            assert_eq!(
                                c_lc,
                                o_lc,
                                "{label}: resolved callee DeclRefExpr copy e{} @{c_lc:?} must match pattern UnresolvedLookupExpr @{o_lc:?}",
                                r.expr.raw()
                            );
                            saw_resolved_callee += 1;
                        }
                        ExprKind::UnresolvedLookupExpr => {
                            assert_eq!(
                                ok,
                                ExprKind::UnresolvedLookupExpr,
                                "{label}: dependent callee UnresolvedLookupExpr copy must point to pattern UnresolvedLookupExpr, not {ok:?}"
                            );
                            assert_eq!(c_lc, o_lc, "{label}: unresolved callee loc mismatch");
                            saw_unresolved_callee += 1;
                        }
                        _ => {}
                    }
                }
            }

            assert_eq!(saw_init_list, 2, "{label}: both U{{}} InitListExprs must match");
            assert_eq!(
                saw_unresolved_construct, 2,
                "{label}: both U{{}} CXXUnresolvedConstructExprs must match"
            );
            assert!(
                saw_resolved_callee >= 1,
                "{label}: expected resolved declv2<int&> callee copy"
            );
            assert!(
                saw_unresolved_callee >= 1,
                "{label}: expected dependent take_pair callee copy"
            );
        }
    }
}

const HIDDEN_FRIEND_BODY_REPRO: &str = "\
template <class T> struct HiddenEq {
  T val;
  constexpr T get() const { return val; }
  friend constexpr bool operator==(const HiddenEq& a, const HiddenEq& b) {
    if constexpr (sizeof(T) == sizeof(int)) {
      return a.get() == b.get();
    } else {
      return a.val == b.val;
    }
  }
};
bool check_hidden_eq(HiddenEq<int> a, HiddenEq<int> b, HiddenEq<long> c, HiddenEq<long> d) {
  return (a == b) && (c == d);
}
";

#[test]
fn instantiated_hidden_friend_body_marks_all_copies() {
    for compat in [19, 22] {
        for written_refs in [false, true] {
            let label = format!("hidden_friend_body/compat={compat}/refs={written_refs}");
            let (ast, sm) = parse_ast(HIDDEN_FRIEND_BODY_REPRO, compat, written_refs);
            let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
            assert_eq!(pat_friends.len(), 1, "{label}");
            assert_eq!(inst_friends.len(), 2, "{label}");

            for &fd in &inst_friends {
                let reach = ast.decl_reachable_exprs(fd);
                let copy_count = reach.iter().filter(|r| r.is_copy).count();
                assert!(
                    copy_count >= 5,
                    "{label}: instantiated hidden friend body d{} should record body copies, got {copy_count}",
                    fd.raw()
                );
            }
        }
    }
}

fn param_index_in(ast: &Ast, fn_decl: DeclId, parm: DeclId) -> Option<usize> {
    let f = ast.decls.function(fn_decl)?;
    ast.lists.iter::<DeclId>(f.params).position(|p| p == parm)
}

fn same_or_instantiated_from(ast: &Ast, d_r: DeclId, d_p: DeclId) -> bool {
    let nr = ast.decls.get(d_r);
    let np = ast.decls.get(d_p);
    if nr.kind() == np.kind() && nr.name() == np.name() && nr.loc() == np.loc() {
        return true;
    }
    if nr.kind() == DeclKind::ParmVar
        && np.kind() == DeclKind::ParmVar
        && let (Some(fn_r), Some(fn_p)) = (nr.ctx(), np.ctx())
        && ast.decls.get(fn_r).kind().is_function()
        && ast.decls.get(fn_p).kind().is_function()
        && let (Some(ir), Some(ip)) =
            (param_index_in(ast, fn_r, d_r), param_index_in(ast, fn_p, d_p))
        && ir == ip
        && same_or_instantiated_from(ast, fn_r, fn_p)
    {
        return true;
    }
    let target = ast.first(d_p);
    let target_pat = ast.template_info(target).and_then(|ti| ti.pattern).map(|p| ast.first(p));
    let mut cur = d_r;
    for _ in 0..32 {
        let cf = ast.first(cur);
        if cf == target || target_pat == Some(cf) {
            return true;
        }
        if let Some(p) = ast.instantiated_from(cur) {
            cur = p;
            continue;
        }
        if cf != cur
            && let Some(p) = ast.instantiated_from(cf)
        {
            cur = p;
            continue;
        }
        if let Some((_, info)) = ast.spec_info(cf) {
            let mut tmpl_cur = info.template;
            for _ in 0..16 {
                let tmpl_f = ast.first(tmpl_cur);
                if tmpl_f == target || target_pat == Some(tmpl_f) {
                    return true;
                }
                if let Some(ti) = ast.template_info(tmpl_f)
                    && ti.pattern.is_some_and(|p| ast.first(p) == target)
                {
                    return true;
                }
                if let Some(next_t) = ast.instantiated_from(tmpl_cur).or_else(|| {
                    (tmpl_f != tmpl_cur).then(|| ast.instantiated_from(tmpl_f)).flatten()
                }) && next_t != tmpl_cur
                {
                    tmpl_cur = next_t;
                    continue;
                }
                break;
            }
            let tf = ast.first(info.from);
            if tf == target || target_pat == Some(tf) {
                return true;
            }
            if let Some(ti) = ast.template_info(tf)
                && ti.pattern.is_some_and(|p| ast.first(p) == target)
            {
                return true;
            }
            if tf != cf {
                cur = tf;
                continue;
            }
        }
        break;
    }
    false
}

fn parse_ast_std(
    src: &str,
    std: Std,
    clang_compat: u32,
    written_refs: bool,
) -> (Ast, SourceManager) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let opts = ParseOptions {
        std,
        clang_compat,
        written_refs,
        written_ref_keys: written_refs,
        ..ParseOptions::default()
    };
    let dopts = DiagOptions { clang_compat, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    drop(engine);
    let errors: Vec<String> = sink
        .take()
        .into_iter()
        .filter(|d| matches!(d.level, Level::Error | Level::Fatal))
        .map(|d| d.message)
        .collect();
    assert!(
        errors.is_empty(),
        "expected no parse/sema errors (std={std:?}, compat={clang_compat}, refs={written_refs}), got: {errors:?}"
    );
    (tu.ast, sm)
}

const PAREN_HEAD_REPRO: &str = "\
struct Agg { int a; int b; };
template <class T> struct H {
  template <class U> friend auto f7(H, U) -> decltype(Agg(sizeof(U), sizeof(T))) { return {}; }
};
H<int> hi;
";

#[test]
fn paren_list_aggregate_init_in_friend_head_marks_conversion_wrappers() {
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label =
                    format!("paren_head/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast_std(PAREN_HEAD_REPRO, std_ver, compat, written_refs);
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 1, "{label}");
                assert_eq!(inst_friends.len(), 1, "{label}");

                let reach = ast.decl_reachable_exprs(inst_friends[0]);
                let paren_copies = reach
                    .iter()
                    .filter(|r| {
                        r.is_copy && ast.exprs.get(r.expr).kind() == ExprKind::CXXParenListInitExpr
                    })
                    .count();
                let cast_copies = reach
                    .iter()
                    .filter(|r| {
                        r.is_copy && ast.exprs.get(r.expr).kind() == ExprKind::ImplicitCastExpr
                    })
                    .count();
                assert_eq!(paren_copies, 1, "{label}: expected CXXParenListInitExpr copy");
                assert!(
                    cast_copies >= 2,
                    "{label}: expected ImplicitCastExpr conversion copies inside paren list, got {cast_copies}"
                );
            }
        }
    }
}

const BODY_LOCAL_REPRO: &str = "\
template <class T> int g1(T) { return 1; }
struct Pt { int x, y; };
template <class T> struct H {
  T v;
  friend int fn(const H& h) { T t{h.v}; Pt p(1, 2); return g1(t) + p.x; }
};
H<int> hi;
int use() { return fn(hi); }
";

#[test]
fn hidden_friend_body_local_var_initializers_are_marked_as_copies() {
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label =
                    format!("body_local/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast_std(BODY_LOCAL_REPRO, std_ver, compat, written_refs);
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 1, "{label}");
                assert_eq!(inst_friends.len(), 1, "{label}");

                let reach = ast.decl_reachable_exprs(inst_friends[0]);
                let saw_init_list = reach
                    .iter()
                    .any(|r| r.is_copy && ast.exprs.get(r.expr).kind() == ExprKind::InitListExpr);
                let saw_paren_list = reach.iter().any(|r| {
                    r.is_copy && ast.exprs.get(r.expr).kind() == ExprKind::CXXParenListInitExpr
                });
                assert!(saw_init_list, "{label}: expected InitListExpr local initializer copy");
                assert!(
                    saw_paren_list,
                    "{label}: expected CXXParenListInitExpr local initializer copy"
                );
            }
        }
    }
}

const CPO_CALL_REPRO: &str = "\
namespace rg {
  struct IM { template <class T> int operator()(T&& t) const noexcept { return 0; } };
  inline constexpr IM im{};
}
template <class T> struct DepCpo { inline static constexpr rg::IM im{}; };
template <class T> T&& dv(int);
template <class T> auto declv() noexcept -> decltype(dv<T>(0));
template <class It> struct RI {
  friend int itm(const RI&) noexcept(noexcept(rg::im(--declv<It&>()))) { return 0; }
  friend int itm_dep(const RI&) noexcept(noexcept(DepCpo<It>::im(--declv<It&>()))) { return 0; }
};
RI<int*> ri;
bool b1 = noexcept(itm(ri));
bool b2 = noexcept(itm_dep(ri));
";

#[test]
fn cpo_operator_call_callee_does_not_map_onto_object_decl_ref() {
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label = format!("cpo/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast_std(CPO_CALL_REPRO, std_ver, compat, written_refs);
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 2, "{label}");
                assert_eq!(inst_friends.len(), 2, "{label}");

                let mut saw_synth_op_call_callee = 0usize;
                for &fd in &inst_friends {
                    for r in ast.decl_reachable_exprs(fd) {
                        if ast.exprs.get(r.expr).kind() != ExprKind::CXXOperatorCallExpr {
                            continue;
                        }
                        let mut callee = ast.exprs.callee(r.expr);
                        while ast.exprs.get(callee).kind() == ExprKind::ImplicitCastExpr {
                            callee = ast.exprs.operand(callee);
                        }
                        if ast.exprs.get(callee).kind() == ExprKind::DeclRefExpr {
                            let orig = ast
                                .copy_origin(callee)
                                .expect("synthesized operator() callee copy_origin");
                            assert_eq!(
                                ast.exprs.get(orig).kind(),
                                ExprKind::CallExpr,
                                "{label}: synthesized operator() callee e{} must fall back to enclosing CallExpr, not {:?}",
                                callee.raw(),
                                ast.exprs.get(orig).kind()
                            );
                            saw_synth_op_call_callee += 1;
                        }
                    }
                }
                assert_eq!(
                    saw_synth_op_call_callee, 2,
                    "{label}: expected both CPO operator() callees checked"
                );
            }
        }
    }
}

const OVERLOADED_MEMBER_CALL_HIDDEN_FRIEND: &str = "\
template <class It> struct UtfIter {
  It cur;
  int buf_idx;
  constexpr It& curr() { return cur; }
  constexpr const It& curr() const { return cur; }
  friend constexpr bool operator==(UtfIter lhs, UtfIter rhs) {
    if constexpr (sizeof(It) >= sizeof(int))
      return lhs.curr() == rhs.curr() && lhs.buf_idx == rhs.buf_idx;
    else if (lhs.curr() != rhs.curr())
      return false;
    else
      return lhs.buf_idx == rhs.buf_idx;
  }
};
bool check_utf(UtfIter<const char*> a, UtfIter<const char*> b) {
  return (a == b) || (a != b);
}
";

#[test]
fn overloaded_member_call_in_hidden_friend_leaves_zero_orphan_copies() {
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label =
                    format!("utf_hidden_eq/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast_std(
                    OVERLOADED_MEMBER_CALL_HIDDEN_FRIEND,
                    std_ver,
                    compat,
                    written_refs,
                );
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 1, "{label}");
                assert_eq!(inst_friends.len(), 1, "{label}");

                let orphan_copies: Vec<ExprId> = ast
                    .unreachable_exprs()
                    .into_iter()
                    .filter(|&e| ast.is_friend_copy(e))
                    .collect();
                assert!(
                    orphan_copies.is_empty(),
                    "{label}: expected 0 unreachable exprs marked as friend copies, found {orphan_copies:?}"
                );
            }
        }
    }
}

const MINIMAL_INIT_LIST_STUB: &str = "\
namespace std {
template <class E>
class initializer_list {
  const E* _begin;
  decltype(sizeof(0)) _len;
  constexpr initializer_list(const E* b, decltype(sizeof(0)) l) noexcept : _begin(b), _len(l) {}
public:
  using value_type = E;
  using size_type = decltype(sizeof(0));
  using const_iterator = const E*;
  constexpr initializer_list() noexcept : _begin(nullptr), _len(0) {}
  constexpr size_type size() const noexcept { return _len; }
  constexpr const E* begin() const noexcept { return _begin; }
  constexpr const E* end() const noexcept { return _begin + _len; }
};
}
";

const MINIMAL_STRONG_ORDERING_STUB: &str = "\
namespace std {
struct strong_ordering {
  signed char value;
  constexpr operator int() const noexcept { return value; }
  static const strong_ordering less;
  static const strong_ordering equal;
  static const strong_ordering equivalent;
  static const strong_ordering greater;
};
inline constexpr strong_ordering strong_ordering::less{-1};
inline constexpr strong_ordering strong_ordering::equal{0};
inline constexpr strong_ordering strong_ordering::equivalent{0};
inline constexpr strong_ordering strong_ordering::greater{1};
}
";

const CONDITION_VARS_AND_RANGE_FOR: &str = "\
template <class T> struct H {
  T v;
  friend int fb(const H& h) {
    int s = 0;
    T arr[2] = {h.v, 1};
    for (auto e : arr) s += e;
    while (T w = 0) s += w;
    switch (T sw = h.v) { default: s += sw; }
    return s;
  }
};
H<int> hi;
int use() { return fb(hi); }
";

#[test]
fn condition_vars_and_range_for_synthesized_copies() {
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label =
                    format!("cond_range_for/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) =
                    parse_ast_std(CONDITION_VARS_AND_RANGE_FOR, std_ver, compat, written_refs);
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 1, "{label}");
                assert_eq!(inst_friends.len(), 1, "{label}");

                let synth: Vec<ExprId> = ast
                    .decl_reachable_exprs(inst_friends[0])
                    .into_iter()
                    .filter(|r| r.is_copy && r.copy_origin.is_none())
                    .map(|r| r.expr)
                    .collect();
                assert!(
                    !synth.is_empty(),
                    "{label}: expected synthesized copies for condition-variable / range-for nodes"
                );
            }
        }
    }
}

const DISCARDED_OVERLOAD_AND_INIT_LIST_BODY: &str = "\
template <class T> int g1(T) { return 1; }
int gl(std::initializer_list<int>) { return 0; }
template <class T> struct H {
  T v;
  friend int fo(const H& h) { int (*p)(T) = &g1<T>; auto& r = g1<T>; return gl({h.v, 2}) + p(h.v) + r(h.v); }
};
H<int> hi;
int use() { return fo(hi); }
";

#[test]
fn discarded_overload_and_init_list_leaves_zero_orphan_copies() {
    let src = format!("{MINIMAL_INIT_LIST_STUB}{DISCARDED_OVERLOAD_AND_INIT_LIST_BODY}");
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label =
                    format!("discard_init/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast_std(&src, std_ver, compat, written_refs);
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 1, "{label}");
                assert_eq!(inst_friends.len(), 1, "{label}");
            }
        }
    }
}

const SURROGATE_AND_LAMBDA_CALL: &str = "\
int ff(int);
struct S { using F = int(*)(int); operator F() const { return ff; } };
template <class T> struct H {
  T v;
  friend int sur(H h, T s) { return s(1) + h.v(2); }
  friend int lam(H h) { return [h](int y) { return y; }(1); }
};
H<S> hs;
int u = sur(hs, S{}) + lam(hs);
";

#[test]
fn surrogate_calls_and_lambda_in_friend_are_precise() {
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label =
                    format!("surrogate_lam/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) =
                    parse_ast_std(SURROGATE_AND_LAMBDA_CALL, std_ver, compat, written_refs);
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 2, "{label}");
                assert_eq!(inst_friends.len(), 2, "{label}");

                // Synthesized conversion `MemberExpr`s (`S::operator F` in
                // `s(1)` and `h.v(2)`) must never map onto `DeclRefExpr s` or
                // `MemberExpr v`; they fall back to the enclosing `CallExpr`
                // (or synthesized `None`).
                let mut conv_member_exprs = 0usize;
                for &fd in &inst_friends {
                    for r in ast.decl_reachable_exprs(fd) {
                        if ast.exprs.get(r.expr).kind() != ExprKind::MemberExpr {
                            continue;
                        }
                        let d = ast.exprs.decl(r.expr);
                        if ast.decls.get(d).name().kind() == DeclNameKind::Conversion {
                            conv_member_exprs += 1;
                            assert!(r.is_copy, "{label}: conversion MemberExpr must be a copy");
                            if let Some(orig) = r.copy_origin {
                                let ok = ast.exprs.get(orig).kind();
                                assert!(
                                    !is_resolved_name_expr(ok),
                                    "{label}: conversion MemberExpr e{} must not map onto name expr e{} ({ok:?})",
                                    r.expr.raw(),
                                    orig.raw()
                                );
                                assert_eq!(
                                    ok,
                                    ExprKind::CallExpr,
                                    "{label}: conversion MemberExpr e{} expected enclosing CallExpr, got {ok:?}",
                                    r.expr.raw()
                                );
                            }
                        }
                    }
                }
                assert_eq!(
                    conv_member_exprs, 2,
                    "{label}: expected both surrogate conversion MemberExprs checked"
                );
            }
        }
    }
}

const MACRO_EXPANDED_FRIENDS: &str = "\
#define SQ(x) ((x) * (x))
#define TWICE(e) e + e
#define ID(x) x
#define FRIENDS(n1, n2) \\
  friend int n1(const H& h) { return SQ(h.v) + TWICE(h.v); } \\
  friend int n2(const H& h) { return SQ(h.v + 1) - TWICE(ID(h.v)); }
#define CAT(a, b) a##b
template <class T> struct H {
  T v;
  T CAT(v, 2);
  FRIENDS(ma, mb)
  friend auto mh(const H& h) -> decltype(SQ(h.v) + SQ(h.v2)) { return SQ(h.v) + SQ(h.CAT(v, 2)); }
  friend int mc(const H& h) { return SQ(SQ(h.v)) + ID(ID(h.v)) + TWICE(TWICE(h.v2)); }
};
H<int> hi;
int use() { return ma(hi) + mb(hi) + mh(hi) + mc(hi); }
";

#[test]
fn macro_expanded_friends_disambiguate_origins() {
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label =
                    format!("macro_friends/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) =
                    parse_ast_std(MACRO_EXPANDED_FRIENDS, std_ver, compat, written_refs);
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 4, "{label}");
                assert_eq!(inst_friends.len(), 4, "{label}");
            }
        }
    }
}

const BROAD_CPP20_CONSTRUCTS_BODY: &str = "\
struct Cmp { int x; bool operator==(const Cmp&) const = default; auto operator<=>(const Cmp&) const = default; };
struct Fn { template <class A> int operator()(A a) const { return a; } };
inline constexpr Fn cpo{};
int garr[3];
struct Pair { int a; long b; };
template <class U> int dflt(U u, U k = U(7)) { return u + k; }
template <class... Ts> int sum(Ts... ts) { return (0 + ... + ts); }
template <class T> concept Addable = requires(T a) { a + a; };
template <class T> struct H {
  T v;
  friend int m1(const H& h) {
    auto l1 = [h, w = h.v + 1](auto y) { return y + w + h.v; };
    auto l2 = [&](T z) { return z + h.v; };
    int s = l1(1) + l2(2);
    for (auto e : garr) s += e;
    for (T e : {h.v, h.v}) s += e;
    auto [a, b] = Pair{h.v, 2};
    Cmp c1{h.v}, c2{2};
    s += (c1 != c2) + (c1 < c2) + (c1 == c2);
    s += cpo(h.v) + dflt(h.v) + sum(h.v, 1, 2L);
    T* p = new T(h.v); s += *p; delete p;
    T* q = new T[2]{h.v, 3}; delete[] q;
    s += h.v ? a : b;
    if constexpr (sizeof(T) > 2) s += sizeof(T); else s -= 1;
    Pair d{.a = h.v, .b = 4};
    s += static_cast<long>(h.v) + T(h.v) + T{h.v} + (T)h.v;
    return s + d.a;
  }
  template <class... Us> friend int m2(const H& h, Us... us) requires Addable<T> { return sum(h.v, us...) + sizeof...(Us); }
  friend constexpr bool operator==(const H& a, const H& b) noexcept(noexcept(a.v == b.v)) { return a.v == b.v; }
  friend constexpr auto operator<=>(const H& a, const H& b) { return a.v <=> b.v; }
  template <class U> struct In {
    U w;
    friend int m3(const In& i, const H& h) { return i.w + h.v + sum(i.w, h.v); }
    template <class X> friend auto m4(In i, X x) -> decltype(i.w + x + T()) { return i.w + x; }
  };
};
H<int> hi;
H<int>::In<long> in;
int use() { return m1(hi) + m2(hi, 1, 2) + (hi == hi) + (hi != hi) + (hi < hi) + m3(in, hi) + m4(in, 1); }
";

#[test]
fn broad_cpp20_constructs_in_friends() {
    let src = format!(
        "{MINIMAL_INIT_LIST_STUB}{MINIMAL_STRONG_ORDERING_STUB}{BROAD_CPP20_CONSTRUCTS_BODY}"
    );
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label =
                    format!("broad_cpp20/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast_std(&src, std_ver, compat, written_refs);
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 6, "{label}");
                // 6 instantiated friend decls + 2 friend function template
                // specializations (`m2<int, int>` and `m4<int>`).
                assert_eq!(inst_friends.len(), 8, "{label}");
            }
        }
    }
}

const NESTED_OTHER_TEMPLATES: &str = "\
template <class U> struct Other {
  U m = U(sizeof(U) + 1);
  using arr = U[sizeof(U) + 2];
  friend bool operator==(const Other& a, const Other& b) { return a.m + 0 == b.m + 0; }
  template <class V> friend auto mix(Other o, V v) -> decltype(o.m + v) { return o.m + v; }
  static constexpr int K = sizeof(U) * 2;
};
template <class U> int deflt(U u, int k = sizeof(U) + 3, Other<U> o = Other<U>()) { return u + k + o.m; }
template <class U> constexpr U twice(U u) { return u + u; }
template <class U> struct Agg { U a = twice(U(2)); U b{sizeof(U)}; };
template <class T> struct H {
  T v;
  friend int nf(const H& h) {
    Other<T> o1, o2;
    typename Other<T>::arr a = {};
    Agg<T> g{};
    int k[Other<T>::K + twice(1)];
    return (o1 == o2) + deflt(h.v) + deflt<long>(1) + mix(o1, 2L) + a[0] + g.a + (int)sizeof(k);
  }
  friend auto nh(const H& h, Other<T> o = Other<T>()) -> decltype(mix(o, h.v)) { return mix(o, h.v); }
};
H<int> hi;
int use() { return nf(hi) + nh(hi); }
";

#[test]
fn nested_other_template_instantiations_do_not_leak() {
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label =
                    format!("nested_other/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) =
                    parse_ast_std(NESTED_OTHER_TEMPLATES, std_ver, compat, written_refs);
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 4, "{label}");
                // 6 instantiated friend decls (`Other<int>`, `Other<long>`,
                // `H<int>`) + `mix<long>` + `mix<int>` specializations.
                assert_eq!(inst_friends.len(), 8, "{label}");
            }
        }
    }
}

const SYNTHESIZED_WITHOUT_PATTERN_EXPR: &str = "\
struct Str { Str(); Str(const Str&); ~Str(); int n; };
Str sarr[3];
template <class T> struct H {
  T v;
  friend void z1(H) { T t; }
  friend void z2(H h) { T t; T u = t; T w(h.v); T x{}; }
  friend int z3(H) { int s = 0; for (T e : sarr) s += e.n; return s; }
  friend T z4(H h) { return h.v; }
  friend void z5(H h, T d = T()) { }
};
H<Str> hs;
void use() { z1(hs); z2(hs); z3(hs); z4(hs); z5(hs); }
";

#[test]
fn synthesized_expressions_without_pattern_counterpart() {
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label =
                    format!("synth_noexpr/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) =
                    parse_ast_std(SYNTHESIZED_WITHOUT_PATTERN_EXPR, std_ver, compat, written_refs);
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 5, "{label}");
                assert_eq!(inst_friends.len(), 5, "{label}");

                let synth_count = inst_friends
                    .iter()
                    .flat_map(|&fd| ast.decl_reachable_exprs(fd))
                    .filter(|r| r.is_copy && r.copy_origin.is_none())
                    .count();
                assert!(
                    synth_count >= 2,
                    "{label}: expected synthesized default-constructor/range-for copies, got {synth_count}"
                );
            }
        }
    }
}

const FRIEND_REDECL_SPEC_AND_NONTEMPLATE_CLASS: &str = "\
template <class T> struct H;
int nf(const H<int>&) noexcept(sizeof(int) > 2);
template <class T> struct H {
  T v;
  friend int nf(const H&) noexcept(sizeof(T) > 2);
  template <class U> friend int tf(const H& h, U u) { T t = u; U w{}; return t + h.v + w; }
  friend int da(const H& h, T d = T(3)) noexcept(noexcept(T(h.v))) { return d + h.v; }
};
H<int> hi;
int nf(const H<int>& h) noexcept(sizeof(int) > 2) { return h.v; }

struct NonTmpl {
  int v;
  template <class U> friend int nt_tf(const NonTmpl& n, U u) { U w{}; return n.v + static_cast<int>(u + w); }
};

int use() {
  NonTmpl n{1};
  return nf(hi) + tf(hi, 2L) + da(hi) + nt_tf(n, 3L);
}
";

#[test]
fn friend_redecl_template_spec_and_nontemplate_class_friend_template() {
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label =
                    format!("redecl_spec/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) = parse_ast_std(
                    FRIEND_REDECL_SPEC_AND_NONTEMPLATE_CLASS,
                    std_ver,
                    compat,
                    written_refs,
                );
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                // 3 pattern friends in H + 1 written friend function template in NonTmpl.
                assert_eq!(pat_friends.len(), 4, "{label}");
                // 3 instantiated friend decls in H<int> + `tf<long>` + `nt_tf<long>`.
                assert_eq!(inst_friends.len(), 5, "{label}");

                // Both `tf<long>` (class-template friend function template) and
                // `nt_tf<long>` (non-template-class friend function template)
                // must resolve their written expressions to non-None pattern
                // counterparts rather than falling through to synthesized.
                let mut spec_roots = 0usize;
                for &fd in &inst_friends {
                    if ast.decls.get(fd).kind() != DeclKind::Function {
                        continue;
                    }
                    spec_roots += 1;
                    let reach = ast.decl_reachable_exprs(fd);
                    let with_origin = reach.iter().filter(|r| r.copy_origin.is_some()).count();
                    let synth =
                        reach.iter().filter(|r| r.is_copy && r.copy_origin.is_none()).count();
                    assert!(
                        with_origin >= 8,
                        "{label}: friend template spec d{} should resolve written body exprs to pattern originals, got with_origin={with_origin} synth={synth}",
                        fd.raw()
                    );
                    assert_eq!(
                        synth,
                        0,
                        "{label}: friend template spec d{} should have 0 synthesized exprs, got {synth}",
                        fd.raw()
                    );
                }
                assert_eq!(spec_roots, 2, "{label}: expected tf<long> and nt_tf<long>");
            }
        }
    }
}

const OUT_OF_LINE_NON_FRIEND_DEF_OF_FRIEND_TEMPLATE: &str = "\
struct L {
  template <class F> friend int tu(const L&) noexcept;
  int k = 1;
};
template <class F> int tu(const L& l) noexcept { return l.k + static_cast<int>(sizeof(F)); }
int use() { L l; return tu<int>(l) + tu<long>(l); }
";

const DEFERRED_OUT_OF_LINE_NON_FRIEND_DEF_OF_FRIEND_TEMPLATE: &str = "\
struct L2 {
  template <class F> friend int tu2(const L2&) noexcept;
  int k = 2;
};
int call_early(L2 l) { return tu2<int>(l); }
template <class F> int tu2(const L2& l) noexcept { return l.k + static_cast<int>(sizeof(F)); }
int call_late(L2 l) { return tu2<long>(l); }
";

#[test]
fn out_of_line_non_friend_definition_of_friend_template_has_zero_friend_copies() {
    for (tag, src) in [
        ("defined_before_use", OUT_OF_LINE_NON_FRIEND_DEF_OF_FRIEND_TEMPLATE),
        ("defined_after_use", DEFERRED_OUT_OF_LINE_NON_FRIEND_DEF_OF_FRIEND_TEMPLATE),
    ] {
        for std_ver in [Std::Cxx20, Std::Cxx26] {
            for compat in [19, 22] {
                for written_refs in [false, true] {
                    let label = format!(
                        "ool_non_friend/{tag}/std={std_ver:?}/compat={compat}/refs={written_refs}"
                    );
                    let (ast, sm) = parse_ast_std(src, std_ver, compat, written_refs);
                    let (pat_friends, inst_friends) =
                        verify_friend_accounting(&ast, &sm, &label, true);
                    assert_eq!(pat_friends.len(), 1, "{label}");
                    assert_eq!(
                        inst_friends.len(),
                        0,
                        "{label}: non-friend specs are not friend roots"
                    );
                    let any_copy: Vec<ExprId> = ast
                        .reachable_expr_entries()
                        .into_iter()
                        .filter(|e| e.is_copy)
                        .map(|e| e.expr)
                        .collect();
                    assert!(
                        any_copy.is_empty(),
                        "{label}: non-friend out-of-line definition specializations must have 0 is_friend_copy nodes, got {any_copy:?}"
                    );
                }
            }
        }
    }
}

const CLASS_TEMPLATE_FRIEND_FN_TEMPLATE: &str = "\
template <class T> struct H {
  T v;
  template <class U> friend int ft(const H& h, U u) { U w{u}; return h.v + w; }
};
H<int> hi;
int use() { return ft(hi, 1) + ft(hi, 2L); }
";

#[test]
fn class_template_friend_function_template_resolves_to_written_body() {
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label =
                    format!("class_tmpl_ft/std={std_ver:?}/compat={compat}/refs={written_refs}");
                let (ast, sm) =
                    parse_ast_std(CLASS_TEMPLATE_FRIEND_FN_TEMPLATE, std_ver, compat, written_refs);
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 1, "{label}");
                // 1 instantiated friend decl in H<int> + `ft<int>` + `ft<long>`.
                assert_eq!(inst_friends.len(), 3, "{label}");

                let pat_body_exprs: BTreeSet<ExprId> =
                    ast.decl_reachable_exprs(pat_friends[0]).into_iter().map(|r| r.expr).collect();

                let mut checked_specs = 0usize;
                for &fd in &inst_friends {
                    if ast.decls.get(fd).kind() != DeclKind::Function {
                        continue;
                    }
                    checked_specs += 1;
                    let reach = ast.decl_reachable_exprs(fd);
                    let mut saw_init_list = false;
                    let mut saw_member = false;
                    let mut saw_binop = false;
                    let mut with_origin = 0usize;
                    let mut synth = 0usize;
                    for r in &reach {
                        if let Some(orig) = r.copy_origin {
                            with_origin += 1;
                            assert!(
                                pat_body_exprs.contains(&orig),
                                "{label}: spec d{} expr e{} origin e{} must live in H<T>::ft",
                                fd.raw(),
                                r.expr.raw(),
                                orig.raw()
                            );
                            match ast.exprs.get(r.expr).kind() {
                                ExprKind::InitListExpr => {
                                    assert_eq!(
                                        ast.exprs.get(orig).kind(),
                                        ExprKind::InitListExpr,
                                        "{label}: InitListExpr must match pattern InitListExpr"
                                    );
                                    saw_init_list = true;
                                }
                                ExprKind::MemberExpr => {
                                    assert_eq!(
                                        ast.exprs.get(orig).kind(),
                                        ExprKind::MemberExpr,
                                        "{label}: MemberExpr must match pattern MemberExpr"
                                    );
                                    saw_member = true;
                                }
                                ExprKind::BinaryOperator => {
                                    assert_eq!(
                                        ast.exprs.get(orig).kind(),
                                        ExprKind::BinaryOperator,
                                        "{label}: BinaryOperator must match pattern BinaryOperator"
                                    );
                                    saw_binop = true;
                                }
                                _ => {}
                            }
                        } else if r.is_copy {
                            synth += 1;
                        }
                    }
                    assert!(
                        with_origin >= 8,
                        "{label}: expected all written body expressions resolved with copy_origin, got {with_origin}"
                    );
                    assert_eq!(
                        synth,
                        0,
                        "{label}: class-template friend function template spec d{} must not fall through to synthesized, got {synth}",
                        fd.raw()
                    );
                    assert!(saw_init_list, "{label}: missing InitListExpr counterpart");
                    assert!(saw_member, "{label}: missing MemberExpr counterpart");
                    assert!(saw_binop, "{label}: missing BinaryOperator counterpart");
                }
                assert_eq!(checked_specs, 2, "{label}: expected ft<int> and ft<long>");
            }
        }
    }
}

const CLASS_TEMPLATE_FRIEND_DECL_OOL_DEF_BEFORE_USE: &str = "\
template <class T> struct H {
  T v;
  template <class U> friend int g(const H<T>&, U);
};
template <class U> int g(const H<int>& h, U u) { return h.v + static_cast<int>(u); }
H<int> hi;
int use() { return g(hi, 1) + g(hi, 2L); }
";

const CLASS_TEMPLATE_FRIEND_DECL_OOL_DEF_AFTER_USE: &str = "\
template <class T> struct H3 {
  T v;
  template <class U> friend int g3(const H3<T>&, U);
};
H3<int> hi3;
int use_early() { return g3(hi3, 1); }
template <class U> int g3(const H3<int>& h, U u) { return h.v + static_cast<int>(u); }
int use_late() { return g3(hi3, 2L); }
";

#[test]
fn class_template_friend_decl_defined_out_of_line_has_zero_spec_copies() {
    for (tag, src) in [
        ("defined_before_use", CLASS_TEMPLATE_FRIEND_DECL_OOL_DEF_BEFORE_USE),
        ("defined_after_use", CLASS_TEMPLATE_FRIEND_DECL_OOL_DEF_AFTER_USE),
    ] {
        for std_ver in [Std::Cxx20, Std::Cxx26] {
            for compat in [19, 22] {
                for written_refs in [false, true] {
                    let label = format!(
                        "class_tmpl_ool_def/{tag}/std={std_ver:?}/compat={compat}/refs={written_refs}"
                    );
                    let (ast, sm) = parse_ast_std(src, std_ver, compat, written_refs);
                    let (pat_friends, inst_friends) =
                        verify_friend_accounting(&ast, &sm, &label, true);
                    assert_eq!(pat_friends.len(), 1, "{label}");
                    // Only the instantiated `DeclKind::Friend` inside `H<int>`,
                    // NEVER the specializations `g<int>` / `g<long>` whose
                    // template is defined out of line at namespace scope.
                    assert_eq!(
                        inst_friends.len(),
                        1,
                        "{label}: out-of-line non-friend specs must not be friend roots"
                    );
                    assert_eq!(
                        ast.decls.get(inst_friends[0]).kind(),
                        DeclKind::Friend,
                        "{label}: sole friend root must be DeclKind::Friend"
                    );

                    // Explicitly verify every specialization of `g` / `g3` has
                    // ZERO `is_friend_copy` expressions.
                    let mut spec_count = 0usize;
                    for d in ast.decls.ids() {
                        if ast.decls.get(d).kind() == DeclKind::Function
                            && ast.spec_info(d).is_some()
                        {
                            spec_count += 1;
                            for r in ast.decl_reachable_exprs(d) {
                                assert!(
                                    !r.is_copy,
                                    "{label}: out-of-line spec d{} expr e{} ({:?}) must not be is_friend_copy",
                                    d.raw(),
                                    r.expr.raw(),
                                    ast.exprs.get(r.expr).kind()
                                );
                            }
                        }
                    }
                    assert_eq!(spec_count, 2, "{label}: expected 2 function template specs");
                }
            }
        }
    }
}

const FRIEND_DEF_REDECLARED_AT_NAMESPACE_SCOPE: &str = "\
struct L {
  template <class F> friend int tu(const L& l) { return l.k + static_cast<int>(sizeof(F)); }
  int k = 1;
};
template <class F> int tu(const L& l);
int use() { L l; return tu<int>(l); }
";

#[test]
fn friend_template_def_redeclared_at_namespace_scope_matches_parm_decl_ref() {
    for std_ver in [Std::Cxx20, Std::Cxx26] {
        for compat in [19, 22] {
            for written_refs in [false, true] {
                let label = format!(
                    "friend_def_ns_redecl/std={std_ver:?}/compat={compat}/refs={written_refs}"
                );
                let (ast, sm) = parse_ast_std(
                    FRIEND_DEF_REDECLARED_AT_NAMESPACE_SCOPE,
                    std_ver,
                    compat,
                    written_refs,
                );
                let (pat_friends, inst_friends) = verify_friend_accounting(&ast, &sm, &label, true);
                assert_eq!(pat_friends.len(), 1, "{label}");
                assert_eq!(inst_friends.len(), 1, "{label}: expected tu<int> as friend root");

                let reach = ast.decl_reachable_exprs(inst_friends[0]);
                let mut saw_parm_dre = false;
                for r in &reach {
                    if ast.exprs.get(r.expr).kind() == ExprKind::DeclRefExpr {
                        let d = ast.exprs.decl(r.expr);
                        if ast.decls.get(d).kind() == DeclKind::ParmVar {
                            let orig = r.copy_origin.expect("ParmVar DeclRefExpr copy_origin");
                            assert_eq!(
                                ast.exprs.get(orig).kind(),
                                ExprKind::DeclRefExpr,
                                "{label}: ParmVar DeclRefExpr e{} must map to pattern DeclRefExpr, not {:?}",
                                r.expr.raw(),
                                ast.exprs.get(orig).kind()
                            );
                            assert_eq!(
                                sm.line_col(ast.exprs.get(r.expr).loc()),
                                sm.line_col(ast.exprs.get(orig).loc()),
                                "{label}: ParmVar DeclRefExpr copy and origin must share location"
                            );
                            saw_parm_dre = true;
                        }
                    }
                }
                assert!(saw_parm_dre, "{label}: expected ParmVar DeclRefExpr `l` checked");
            }
        }
    }
}

const CROSS_CLASS_FRIEND_DECL_AND_DEF: &str = "\
struct A {
  int k = 1;
  template <class U> friend int g(const A&, U);
};
struct K {
  template <class U> friend int g(const A& a, U u) { return a.k + static_cast<int>(u); }
};
int use() { A a; return g(a, 1) + g(a, 2L); }
";

const CLASS_TMPL_DECL_CROSS_CLASS_FRIEND_DEF: &str = "\
template <class T> struct H {
  T v;
  template <class U> friend int g(const H<T>&, U);
};
H<int> hi;
struct K {
  template <class U> friend int g(const H<int>& h, U u) { return h.v + static_cast<int>(u); }
};
int use() { return g(hi, 1) + g(hi, 2L); }
";

#[test]
#[allow(clippy::too_many_lines)]
fn cross_class_friend_template_decl_and_def_resolves_to_defining_friend() {
    for (tag, src, expected_pat, expected_inst) in [
        ("non_template_decl_and_def", CROSS_CLASS_FRIEND_DECL_AND_DEF, 2usize, 2usize),
        (
            "class_template_decl_nontemplate_def",
            CLASS_TMPL_DECL_CROSS_CLASS_FRIEND_DEF,
            2usize,
            3usize,
        ),
    ] {
        for std_ver in [Std::Cxx20, Std::Cxx26] {
            for compat in [19, 22] {
                for written_refs in [false, true] {
                    let label = format!(
                        "cross_class_friend/{tag}/std={std_ver:?}/compat={compat}/refs={written_refs}"
                    );
                    let (ast, sm) = parse_ast_std(src, std_ver, compat, written_refs);
                    let (pat_friends, inst_friends) =
                        verify_friend_accounting(&ast, &sm, &label, true);
                    assert_eq!(pat_friends.len(), expected_pat, "{label}");
                    assert_eq!(inst_friends.len(), expected_inst, "{label}");

                    // Collect expressions owned by the defining friend in `K`.
                    let def_friend = pat_friends
                        .iter()
                        .copied()
                        .find(|&fd| {
                            if let FriendTarget::Decl(t) = ast.decls.friend_target(fd) {
                                let f = ast.template_info(t).and_then(|ti| ti.pattern).unwrap_or(t);
                                ast.decls.function(f).is_some_and(|x| x.body.is_some())
                            } else {
                                false
                            }
                        })
                        .expect("defining friend in K");
                    let def_exprs: BTreeSet<ExprId> =
                        ast.decl_reachable_exprs(def_friend).into_iter().map(|r| r.expr).collect();

                    let mut spec_count = 0usize;
                    for &fd in &inst_friends {
                        if ast.decls.get(fd).kind() != DeclKind::Function {
                            continue;
                        }
                        spec_count += 1;
                        let reach = ast.decl_reachable_exprs(fd);
                        let mut with_origin = 0usize;
                        let mut synth = 0usize;
                        let mut saw_member = false;
                        let mut saw_cast = false;
                        let mut saw_binop = false;
                        for r in &reach {
                            if let Some(orig) = r.copy_origin {
                                with_origin += 1;
                                assert!(
                                    def_exprs.contains(&orig),
                                    "{label}: spec d{} copy e{} ({:?}) origin e{} must point into K's defining friend",
                                    fd.raw(),
                                    r.expr.raw(),
                                    ast.exprs.get(r.expr).kind(),
                                    orig.raw()
                                );
                                match ast.exprs.get(r.expr).kind() {
                                    ExprKind::MemberExpr => {
                                        assert_eq!(
                                            ast.exprs.get(orig).kind(),
                                            ExprKind::MemberExpr,
                                            "{label}: MemberExpr must match K's MemberExpr"
                                        );
                                        saw_member = true;
                                    }
                                    ExprKind::CXXStaticCastExpr => {
                                        assert_eq!(
                                            ast.exprs.get(orig).kind(),
                                            ExprKind::CXXStaticCastExpr,
                                            "{label}: CXXStaticCastExpr must match K's CXXStaticCastExpr"
                                        );
                                        saw_cast = true;
                                    }
                                    ExprKind::BinaryOperator => {
                                        assert_eq!(
                                            ast.exprs.get(orig).kind(),
                                            ExprKind::BinaryOperator,
                                            "{label}: BinaryOperator must match K's BinaryOperator"
                                        );
                                        saw_binop = true;
                                    }
                                    _ => {}
                                }
                            } else if r.is_copy {
                                synth += 1;
                            }
                        }
                        assert_eq!(
                            synth,
                            0,
                            "{label}: spec d{} must have 0 synthesized exprs, got {synth}",
                            fd.raw()
                        );
                        assert!(
                            with_origin >= 7 && with_origin == reach.len(),
                            "{label}: spec d{} expected all >= 7 exprs resolved to K's defining friend, got with_origin={with_origin} len={}",
                            fd.raw(),
                            reach.len()
                        );
                        assert!(saw_member, "{label}: missing MemberExpr counterpart");
                        assert!(saw_cast, "{label}: missing CXXStaticCastExpr counterpart");
                        assert!(saw_binop, "{label}: missing BinaryOperator counterpart");
                    }
                    assert_eq!(spec_count, 2, "{label}: expected g<int> and g<long>");
                }
            }
        }
    }
}
