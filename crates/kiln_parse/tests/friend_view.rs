//! View-aware friend binding under a counterfactual namespace view
//! (spec/ast.md §23.8, WP-4001 stage 1a):
//! - Differential harness `assert_friend_view_matches_move` at both extreme
//!   paste placements (start of first opening, end of last opening), including
//!   `as_if` declarator-id rewriting;
//! - Stage 1a gadgets and live negative twins for every accept and refuse arm;
//! - Fixed-seed generator with per-arm coverage gate and refusal histogram
//!   (separating `-C:K-bases` from `-C:K`);
//! - Must-answer R1(b) and stage 1a refusals for R1(a) and the Q repro;
//! - `NsCounterfactual::NONE` self-check against `Ast::friend_binding` over
//!   `tests/conformance/{class.friend,temp.friend,written_refs}/`;
//! - Linear `view_steps` scaling test (500 vs 2,000 friends × 2 queries).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kiln_ast::decl::{DeclKind, FriendTarget};
use kiln_ast::friend_form::{FriendBindingRule, FriendFormAnswer};
use kiln_ast::friend_view::{
    AsIf, BeforeFriend, FRIEND_ARMS_1A, FriendAnswer, FriendRefusal, FriendView,
};
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{
    NewNs, NsCounterfactual, NsRef, NsViewError, lookup_in_namespace, ns_closure, resolve_ns_path,
    view_steps, view_tally,
};
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

struct Unit {
    ast: Ast,
    i: Arc<Interner>,
    sm: SourceManager,
    src: String,
    /// `(byte_offset, message)` for every `Level::Error` diagnostic.
    errors: Vec<(Option<usize>, String)>,
}

fn parse_raw(src: &str, written: bool) -> Unit {
    let i = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions { written_refs: written, decl_extents: written, ..Default::default() };
    let ast = parse_file(&sm, &i, file, &engine, target, &opts);
    let errors: Vec<(Option<usize>, String)> = sink
        .take()
        .iter()
        .filter(|d| d.level == Level::Error)
        .map(|d| (sm.offset_of(d.span.lo).map(|(_, o)| o as usize), d.message.clone()))
        .collect();
    drop(engine);
    Unit { ast, i, sm, src: src.to_owned(), errors }
}

fn parse(src: &str) -> Unit {
    let u = parse_raw(src, true);
    assert!(u.errors.is_empty(), "unexpected errors in unit:\n{src}\n{:?}", u.errors);
    u
}

fn parse_with_std(src: &str, std_ver: Std) -> Unit {
    let i = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let opts =
        ParseOptions { std: std_ver, written_refs: true, decl_extents: true, ..Default::default() };
    let ast = parse_file(&sm, &i, file, &engine, target, &opts);
    let errors: Vec<(Option<usize>, String)> = sink
        .take()
        .iter()
        .filter(|d| d.level == Level::Error)
        .map(|d| (sm.offset_of(d.span.lo).map(|(_, o)| o as usize), d.message.clone()))
        .collect();
    drop(engine);
    Unit { ast, i, sm, src: src.to_owned(), errors }
}

impl Unit {
    fn id(&self, s: &str) -> DeclName {
        DeclName::ident(self.i.intern(s))
    }

    fn ns(&self, p: &str) -> DeclId {
        let mut cur = self.ast.tu;
        if p.is_empty() {
            return cur;
        }
        for c in p.split("::") {
            cur = self
                .ast
                .lookup_local(cur, self.id(c))
                .iter()
                .find(|&d| self.ast.decls.get(d).kind() == DeclKind::Namespace)
                .unwrap_or_else(|| panic!("namespace {c} in {p}\nsrc:\n{}", self.src));
        }
        self.ast.first(cur)
    }

    fn decl(&self, p: &str, n: &str) -> DeclId {
        let r = self.ast.lookup_local(self.ns(p), self.id(n));
        r.single().unwrap_or_else(|| panic!("one {n} in {p}: {:?}", r.to_vec()))
    }

    fn friends(&self) -> Vec<DeclId> {
        self.ast.decls.ids().filter(|&d| self.ast.decls.get(d).kind() == DeclKind::Friend).collect()
    }

    fn ns_path(&self, d: DeclId) -> String {
        let mut cur = Some(d);
        let mut parts = Vec::new();
        for _ in 0..256 {
            let Some(c) = cur else { break };
            match self.ast.decls.get(c).kind() {
                DeclKind::TranslationUnit => break,
                DeclKind::Namespace => {
                    let s = self
                        .ast
                        .names
                        .simple_spelling(self.ast.decls.get(c).name(), &self.i)
                        .unwrap_or_default();
                    parts.push(s);
                }
                _ => {}
            }
            cur = self.ast.decls.get(c).ctx();
        }
        parts.reverse();
        parts.join("::")
    }

    fn ns_ref_path(&self, r: NsRef) -> Option<String> {
        match r {
            NsRef::Real(d) => Some(self.ns_path(d)),
            NsRef::New(_) => None,
        }
    }

    fn decl_text(&self, d: DeclId) -> Option<String> {
        let e = self.ast.decl_extent(d)?;
        if !e.full.is_valid() {
            return None;
        }
        let s = self.sm.span_text(e.full)?;
        Some(normalize_ws(s))
    }

    fn anchor(&self, x: DeclId) -> DeclId {
        let mut a = x;
        for _ in 0..256 {
            match self.ast.decls.lexical_ctx(a) {
                Some(c)
                    if !matches!(
                        self.ast.decls.get(c).kind(),
                        DeclKind::Namespace
                            | DeclKind::TranslationUnit
                            | DeclKind::LinkageSpec
                            | DeclKind::Export
                    ) =>
                {
                    a = c;
                }
                _ => break,
            }
        }
        a
    }

    fn expected_entity_ns(&self, entity: DeclId, cf: &NsCounterfactual<'_>) -> Option<String> {
        let anchor = self.anchor(entity);
        for &(at, a) in cf.add {
            if a == anchor {
                return self.ns_ref_path(at);
            }
        }
        Some(self.ns_path(enclosing_ns(&self.ast, entity)))
    }

    /// Renders `bound`'s redeclaration chain minus `exclude_target` (for a
    /// specialization: its primary template's chain) as sorted `(ns_path, text)`
    /// entries.
    fn chain_entries(
        &self,
        bound: DeclId,
        exclude_target: Option<DeclId>,
    ) -> Vec<(String, String)> {
        let base = match self.ast.spec_info(bound) {
            Some((_, spec)) => self.ast.first(spec.template),
            None => self.ast.first(bound),
        };
        let mut out: Vec<(String, String)> = Vec::new();
        for r in self.ast.redecls_of(base) {
            if Some(r) == exclude_target {
                continue;
            }
            if let Some(t) = self.decl_text(r) {
                let ns = self.ns_path(enclosing_ns(&self.ast, r));
                out.push((ns, t));
            }
        }
        out.sort();
        out.dedup();
        out
    }

    fn friend_token(&self, friend: DeclId) -> Option<String> {
        let e = self.ast.decl_extent(friend)?;
        if !e.full.is_valid() {
            return None;
        }
        let text = self.sm.span_text(e.full)?;
        extract_comment_token(text)
    }

    fn as_if_syms(&self, global: bool, path: &[&str]) -> (bool, Vec<kiln_source::symbol::Symbol>) {
        (global, path.iter().map(|s| self.i.intern(s)).collect())
    }
}

fn enclosing_ns(ast: &Ast, d: DeclId) -> DeclId {
    let mut cur = Some(d);
    for _ in 0..256 {
        let Some(c) = cur else { return ast.tu };
        if matches!(ast.decls.get(c).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            return ast.primary_context(c);
        }
        cur = ast.decls.get(c).ctx();
    }
    ast.tu
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_comment_token(s: &str) -> Option<String> {
    let start = s.find("/*f")?;
    let rest = &s[start..];
    let end = rest.find("*/")?;
    Some(rest[..end + 2].to_owned())
}

fn format_as_if(u: &Unit, as_if: AsIf<'_>) -> String {
    let mut s = String::new();
    if as_if.global {
        s.push_str("::");
    }
    for &sym in as_if.path {
        s.push_str(u.i.as_str(sym));
        s.push_str("::");
    }
    s
}

/// Computes the byte range `[lo, hi)` of the friend declarator's qualifier
/// (or empty insertion point `[name_lo, name_lo)` if unqualified) in `u.src`.
fn friend_qual_edit_span(u: &Unit, friend: DeclId) -> Option<(usize, usize)> {
    let off = |l: kiln_source::Loc| u.sm.offset_of(l).map(|(_, o)| o as usize);
    if let FriendFormAnswer::Row(row) = u.ast.friend_form(friend) {
        let nlo = off(row.name_loc())?;
        if row.qualifier().is_some() && row.qualifier_loc().is_valid() {
            let qlo = off(row.qualifier_loc())?;
            if qlo <= nlo {
                return Some((qlo, nlo));
            }
        }
        return Some((nlo, nlo));
    }
    let FriendTarget::Decl(fd) = u.ast.decls.friend_target(friend) else {
        return None;
    };
    let nlo = off(u.ast.decls.get(fd).loc())?;
    Some((nlo, nlo))
}

fn spelled(u: &Unit, d: DeclId) -> Result<Option<DeclId>, ()> {
    let ast = &u.ast;
    let d = match ast.decls.get(d).kind() {
        DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => ast.shadow_using(d).ok_or(())?,
        _ => d,
    };
    match ast.decls.lexical_ctx(d).map(|c| ast.decls.get(c).kind()) {
        Some(DeclKind::Namespace | DeclKind::TranslationUnit) => Ok(Some(d)),
        Some(DeclKind::LinkageSpec | DeclKind::Export) | None => Err(()),
        Some(_) => Ok(None),
    }
}

/// Builds the two extreme paste programs (start of first opening, end of last
/// opening), optionally rewriting `friend`'s declarator-id qualifier per
/// `as_if`.
fn moved_sources_for_friend(
    u: &Unit,
    cf: &NsCounterfactual<'_>,
    friend: DeclId,
    as_if: Option<AsIf<'_>>,
) -> Option<[String; 2]> {
    let ast = &u.ast;
    if !cf.new_ns.is_empty() || !cf.rehome_ns.is_empty() {
        return None;
    }
    let off = |l: kiln_source::Loc| u.sm.offset_of(l).map(|(_, o)| o as usize);
    let as_if_edit: Option<(usize, usize, String)> = match as_if {
        Some(spec) => {
            let (lo, hi) = friend_qual_edit_span(u, friend)?;
            Some((lo, hi, format_as_if(u, spec)))
        }
        None => None,
    };
    let friend_anchor = u.anchor(friend);

    let mut cuts: Vec<(usize, usize)> = Vec::new();
    for &(_, r) in cf.remove {
        let Some(r) = spelled(u, r).ok()? else { continue };
        let e = ast.decl_extent(r).filter(|e| e.full.is_valid())?;
        let cut = (off(e.full.lo)?, off(e.full.hi)?);
        if !cuts.contains(&cut) {
            cuts.push(cut);
        }
    }
    cuts.sort_unstable();
    if cuts.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }

    let mut adds: Vec<(NsRef, DeclId)> = Vec::new();
    for &(at, a) in cf.add {
        let Some(a) = spelled(u, a).ok()? else { continue };
        adds.push((at, a));
    }
    adds.sort_by_key(|&(_, a)| a.index());
    let mut pastes: Vec<(DeclId, String)> = Vec::new();
    let mut seen: Vec<DeclId> = Vec::new();
    let mut friend_rewritten_in_paste = false;
    for (at, a) in adds {
        if seen.contains(&a) {
            continue;
        }
        seen.push(a);
        let e = ast.decl_extent(a).filter(|e| e.full.is_valid())?;
        let a_lo = off(e.full.lo)?;
        let a_hi = off(e.full.hi)?;
        let mut text = u.src[a_lo..a_hi].to_owned();
        if a == friend_anchor
            && let Some((qlo, qhi, ref repl)) = as_if_edit
        {
            if qlo < a_lo || qhi > a_hi {
                return None;
            }
            text.replace_range((qlo - a_lo)..(qhi - a_lo), repl);
            friend_rewritten_in_paste = true;
        }
        let NsRef::Real(at) = at else { return None };
        let at = ast.first(at);
        match pastes.iter_mut().find(|(n, _)| *n == at) {
            Some((_, t)) => {
                t.push_str(&text);
                t.push_str("\n;\n");
            }
            None => pastes.push((at, format!("\n{text}\n;\n"))),
        }
    }

    let mut out = [String::new(), String::new()];
    for (at_end, moved) in [false, true].into_iter().zip(&mut out) {
        let mut edits: Vec<(usize, usize, &str)> =
            cuts.iter().map(|&(lo, hi)| (lo, hi, "")).collect();
        if !friend_rewritten_in_paste && let Some((qlo, qhi, ref repl)) = as_if_edit {
            if cuts.iter().any(|&(lo, hi)| qlo < hi && qhi > lo) {
                return None;
            }
            edits.push((qlo, qhi, repl.as_str()));
        }
        for (n, text) in &pastes {
            let pos = if *n == ast.tu {
                if at_end { u.src.len() } else { 0 }
            } else {
                let openings = ast.redecls_of(*n);
                let pick = if at_end { openings.max() } else { openings.min() };
                let body = pick.and_then(|o| ast.decl_extent(o)).map(|e| e.body)?;
                if !body.is_valid() {
                    return None;
                }
                if at_end { off(body.hi)? - 1 } else { off(body.lo)? + 1 }
            };
            if cuts.iter().any(|&(lo, hi)| lo < pos && pos < hi) {
                return None;
            }
            edits.push((pos, pos, text.as_str()));
        }
        edits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        moved.clone_from(&u.src);
        for (lo, hi, t) in edits {
            moved.replace_range(lo..hi, t);
        }
    }
    Some(out)
}

#[derive(Clone, Copy, Debug, Default)]
struct FriendHarnessStats {
    matched: u32,
    refused: u32,
    ill_formed: u32,
    unspellable: u32,
    qf_depends_bound: u32,
    qf_depends_unbound: u32,
    elab_base_gadget: u32,
}

type Tally = BTreeMap<&'static str, u64>;

/// Locates the byte range `[lo, hi]` of the friend statement containing `tok`
/// in `src` (from the `friend` or `template` keyword preceding `tok` to the
/// closing `;` or `}`).
fn friend_stmt_span_in_src(src: &str, tok: &str) -> Option<(usize, usize)> {
    let at = src.find(tok)?;
    let prefix = &src[..at];
    // Scan back to the nearest `;`, `{`, or `}` delimiting the previous member.
    let lo = prefix.rfind([';', '{', '}']).map_or(0, |i| i + 1);
    // Scan forward to `;` (or `{ ... }` for an inline friend definition).
    let rest = &src[at..];
    let semi = rest.find(';');
    let brace = rest.find('{');
    let hi = match (semi, brace) {
        (Some(s), Some(b)) if b < s => {
            let mut depth = 0usize;
            let mut end = None;
            for (idx, ch) in rest[b..].char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(at + b + idx + 1);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            end?
        }
        (Some(s), _) => at + s + 1,
        _ => return None,
    };
    Some((lo, hi))
}

/// Differential check (spec/ast.md §23.8, design §6): compares
/// `FriendView::binding(friend, as_if)` against a plain parse of both extreme
/// paste placements of `cf`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn assert_friend_view_matches_move(
    u: &Unit,
    cf: &NsCounterfactual<'_>,
    friend: DeclId,
    as_if: Option<AsIf<'_>>,
    stats: &mut FriendHarnessStats,
    arms: &mut Tally,
    refusals: &mut Tally,
) {
    let fv = FriendView::new(&u.ast, cf).expect("valid counterfactual");
    view_tally();
    let ans = fv.binding(friend, as_if);
    let used = view_tally();
    let ans = match ans {
        Ok(a) => a,
        Err(FriendRefusal { why, .. }) => {
            stats.refused += 1;
            *refusals.entry(why).or_default() += 1;
            return;
        }
    };
    let (Some(tok), Some(sources)) =
        (u.friend_token(friend), moved_sources_for_friend(u, cf, friend, as_if))
    else {
        stats.unspellable += 1;
        return;
    };

    let mut matched_any = false;
    for (at_end, moved_src) in [false, true].into_iter().zip(sources) {
        let placement = if at_end { "pasted at end" } else { "pasted at start" };
        let Some((flo, fhi)) = friend_stmt_span_in_src(&moved_src, &tok) else {
            stats.unspellable += 1;
            continue;
        };
        let m = parse_raw(&moved_src, true);
        // Any error outside the queried friend's own statement skips the paste.
        if m.errors.iter().any(|(off, _)| off.is_none_or(|o| o < flo || o > fhi)) {
            stats.ill_formed += 1;
            continue;
        }
        let m_friend = m.friends().into_iter().find(|&f| {
            m.ast.decl_extent(f).is_some_and(|e| {
                e.full.is_valid() && m.sm.span_text(e.full).is_some_and(|t| t.contains(&tok))
            })
        });
        let m_binding = m_friend.map(|f| m.ast.friend_binding(f));
        let m_target = m_friend.and_then(|f| match m.ast.decls.friend_target(f) {
            FriendTarget::Decl(d) => Some(d),
            FriendTarget::Type { .. } => None,
        });
        let unbound = m_binding.is_none_or(|b| b.bound.is_none()) || !m.errors.is_empty();

        match &ans {
            FriendAnswer::NotFound => {
                assert!(
                    unbound,
                    "expected NotFound ({placement}), but moved program bound {:?}\norig:\n{}\nmoved:\n{moved_src}",
                    m_binding, u.src
                );
            }
            FriendAnswer::Introduces { rule, ns } => {
                let fb = m_binding.unwrap_or_else(|| {
                    panic!(
                        "expected Introduces ({placement}), got no friend (errors: {:?})\nmoved:\n{moved_src}",
                        m.errors
                    )
                });
                assert!(
                    m.errors.is_empty(),
                    "expected Introduces ({placement}), got errors {:?}\nmoved:\n{moved_src}",
                    m.errors
                );
                assert_eq!(fb.rule, *rule, "rule mismatch ({placement})\nmoved:\n{moved_src}");
                assert!(
                    fb.introduces,
                    "expected introduces=true ({placement})\nmoved:\n{moved_src}"
                );
                let bound = fb.bound.expect("Introduces must have bound decl");
                let chain = m.chain_entries(bound, m_target);
                assert!(
                    chain.is_empty(),
                    "expected Introduces (empty chain minus self, {placement}), got {chain:?}\nmoved:\n{moved_src}"
                );
                if let Some(expect_ns) = u.ns_ref_path(*ns) {
                    assert_eq!(
                        m.ns_path(enclosing_ns(&m.ast, bound)),
                        expect_ns,
                        "namespace mismatch ({placement})\nmoved:\n{moved_src}"
                    );
                }
            }
            FriendAnswer::Bound { rule, entity, specialization, declared_before, ns } => {
                let expect_ns = u.ns_ref_path(*ns);
                let entity_key = u.expected_entity_ns(*entity, cf).zip(u.decl_text(*entity));
                let is_introducing_form =
                    *rule == FriendBindingRule::InnermostNamespace && as_if.is_none();

                if *declared_before == BeforeFriend::Depends && !is_introducing_form && unbound {
                    stats.qf_depends_unbound += 1;
                    stats.matched += 1;
                    matched_any = true;
                    continue;
                }
                if *declared_before == BeforeFriend::Depends && !is_introducing_form {
                    stats.qf_depends_bound += 1;
                }

                let fb = m_binding.unwrap_or_else(|| {
                    panic!(
                        "expected Bound ({placement}, {ans:?}), got no friend (errors: {:?})\norig:\n{}\nmoved:\n{moved_src}",
                        m.errors, u.src
                    )
                });
                assert!(
                    m.errors.is_empty(),
                    "expected Bound ({placement}, {ans:?}), got errors {:?}\norig:\n{}\nmoved:\n{moved_src}",
                    m.errors,
                    u.src
                );
                let bound = fb.bound.unwrap_or_else(|| {
                    panic!(
                        "expected Bound ({placement}, {ans:?}), got bound=None\norig:\n{}\nmoved:\n{moved_src}",
                        u.src
                    )
                });
                assert_eq!(fb.rule, *rule, "rule mismatch ({placement})\nmoved:\n{moved_src}");
                assert_eq!(
                    m.ast.spec_info(bound).is_some(),
                    *specialization,
                    "specialization mismatch ({placement})\nmoved:\n{moved_src}"
                );
                if *declared_before == BeforeFriend::Yes {
                    assert!(
                        !fb.introduces,
                        "declared_before=Yes must have introduces=false ({placement})\nmoved:\n{moved_src}"
                    );
                }
                let chain = m.chain_entries(bound, m_target);
                assert!(
                    !chain.is_empty(),
                    "expected Bound (non-empty chain minus self, {placement}), got empty\nmoved:\n{moved_src}"
                );
                if let Some(ref ek) = entity_key {
                    assert!(
                        chain.contains(ek),
                        "bound chain {chain:?} does not contain expected entity {ek:?} ({placement})\norig:\n{}\nmoved:\n{moved_src}",
                        u.src
                    );
                }
                if let Some(ref en) = expect_ns {
                    assert_eq!(
                        m.ns_path(enclosing_ns(&m.ast, bound)),
                        *en,
                        "namespace mismatch ({placement})\nmoved:\n{moved_src}"
                    );
                }
            }
            FriendAnswer::Found { .. } | FriendAnswer::Ambiguous(_) => {
                unreachable!("stage 1a does not produce Found or Ambiguous");
            }
        }
        stats.matched += 1;
        matched_any = true;
    }

    if matched_any {
        for (name, count) in used {
            if name.starts_with("+F:") || name == "+C:K-bases" {
                *arms.entry(name).or_default() += count;
            }
        }
    }
}

fn show_tally(t: &Tally) -> String {
    t.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", ")
}

// =========================================================================
// Must-answer tests: R1(b) (stage 1a) and R1(a) / Q repro (stage 1a refusals)
// =========================================================================

#[test]
fn must_answer_r1b_and_stage1a_refusals_for_r1a_and_q() {
    // R1(b): unqualified friend function template with no same-name template
    // in its innermost namespace -> Introduces { InnermostNamespace }.
    let r1b_src =
        include_str!("../../../tests/conformance/class.friend/binding-innermost-template-run.cpp");
    let u = parse_with_std(r1b_src, Std::Cxx20);
    assert!(u.errors.is_empty(), "{:?}", u.errors);
    let friend = u.friends()[0];
    let legacy = u.ns("legacy");
    let acme = u.ns("acme");

    // Plain view (NsCounterfactual::NONE): R1(b) has introduces=true, so F0
    // does not take it; arm UT0 answers.
    view_tally();
    let fv = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
    let ans = fv.binding(friend, None).expect("R1(b) must answer");
    let used = view_tally();
    assert_eq!(
        ans,
        FriendAnswer::Introduces {
            rule: FriendBindingRule::InnermostNamespace,
            ns: NsRef::Real(legacy),
        }
    );
    assert!(used.iter().any(|&(k, _)| k == "+F:UT0"), "expected +F:UT0, got {used:?}");

    // Moving C to a new destination with no `h` template: still UT0!
    let r1b_move = r"
        namespace acme { template <class U> constexpr int h(U u) { return 3; } }
        namespace legacy { struct C { template <class U> friend /*f1*/ constexpr int h(U); private: int p = 1; }; }
        namespace dest { void h(int); }
    ";
    let u2 = parse_with_std(r1b_move, Std::Cxx20);
    assert!(u2.errors.is_empty(), "{:?}", u2.errors);
    let c_decl = u2.decl("legacy", "C");
    let cf = NsCounterfactual {
        add: &[(NsRef::Real(u2.ns("dest")), c_decl)],
        remove: &[(NsRef::Real(u2.ns("legacy")), c_decl)],
        ..Default::default()
    };
    let mut stats = FriendHarnessStats::default();
    let (mut arms, mut refusals) = (Tally::new(), Tally::new());
    let f2 = u2.friends()[0];
    let fv2 = FriendView::new(&u2.ast, &cf).unwrap();
    assert_eq!(
        fv2.binding(f2, None).unwrap(),
        FriendAnswer::Introduces {
            rule: FriendBindingRule::InnermostNamespace,
            ns: NsRef::Real(u2.ns("dest")),
        }
    );
    assert_friend_view_matches_move(&u2, &cf, f2, None, &mut stats, &mut arms, &mut refusals);
    assert_eq!(stats.matched, 2);

    // Moving C into `acme` (which DOES have `template<class U> h`): refuses!
    let cf_into_acme = NsCounterfactual {
        add: &[(NsRef::Real(acme), u.decl("legacy", "C"))],
        remove: &[(NsRef::Real(legacy), u.decl("legacy", "C"))],
        ..Default::default()
    };
    let fv_acme = FriendView::new(&u.ast, &cf_into_acme).unwrap();
    let err = fv_acme.binding(friend, None).unwrap_err();
    assert_eq!(err.why, "-F:template-candidate");

    // R1(a): template-id friend -> refused in stage 1a when after edit front.
    let template_id_src = include_str!(
        "../../../tests/conformance/class.friend/binding-ordinary-template-id-run.cpp"
    );
    let u_a = parse_with_std(template_id_src, Std::Cxx20);
    assert!(u_a.errors.is_empty(), "{:?}", u_a.errors);
    let cls_a = u_a.decl("acme::inner", "C");
    let friend_a = u_a.friends()[0];
    let move_a = NsCounterfactual {
        add: &[(NsRef::Real(u_a.ns("acme")), cls_a)],
        remove: &[(NsRef::Real(u_a.ns("acme::inner")), cls_a)],
        ..Default::default()
    };
    let view_a = FriendView::new(&u_a.ast, &move_a).unwrap();
    let err_a = view_a.binding(friend_a, None).unwrap_err();
    assert_eq!(err_a.why, "-F:template-id");

    // Q repro: constrained `g` moved into `acme`, queried with `as_if ::acme`
    // -> refused in stage 1a (template-id; stage 2 answers Found([both])).
    let q_src = r"
        namespace legacy { template <class U> requires true void g(U); }
        namespace acme {
            template <class U> void g(U);
            struct C { friend void g<>(C); };
        }
    ";
    let u_q = parse_with_std(q_src, Std::Cxx20);
    assert!(u_q.errors.is_empty(), "{:?}", u_q.errors);
    let lg = u_q.decl("legacy", "g");
    let cf_q = NsCounterfactual {
        add: &[(NsRef::Real(u_q.ns("acme")), lg)],
        remove: &[(NsRef::Real(u_q.ns("legacy")), lg)],
        ..Default::default()
    };
    let fv_q = FriendView::new(&u_q.ast, &cf_q).unwrap();
    let (glob, path) = u_q.as_if_syms(true, &["acme"]);
    let err_q =
        fv_q.binding(u_q.friends()[0], Some(AsIf { global: glob, path: &path })).unwrap_err();
    assert_eq!(err_q.why, "-F:template-id");
}

// =========================================================================
// Stage 1a gadgets, negative twins, and K vs K-bases tally separation
// =========================================================================

#[test]
#[allow(clippy::too_many_lines)]
fn stage1a_gadgets_and_negative_twins() {
    let mut stats = FriendHarnessStats::default();
    let (mut arms, mut refusals) = (Tally::new(), Tally::new());

    // 1. Target moved, friend stays (entity split, Friends::Detached):
    //    `f(C)` moves from `legacy` to `acme` while `legacy::C` keeps
    //    `friend void f(C);` -> Introduces in `legacy`, and with `as_if ::acme`
    //    -> Bound(acme::f, Depends).
    {
        let u = parse(
            "namespace legacy { struct C { friend /*f1*/ void f(int); }; void f(int); }
             namespace acme { }",
        );
        let f_decl = u.decl("legacy", "f");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("acme")), f_decl)],
            remove: &[(NsRef::Real(u.ns("legacy")), f_decl)],
            ..Default::default()
        };
        let fr = u.friends()[0];
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(
            fv.binding(fr, None).unwrap(),
            FriendAnswer::Introduces {
                rule: FriendBindingRule::InnermostNamespace,
                ns: NsRef::Real(u.ns("legacy")),
            }
        );
        assert_friend_view_matches_move(&u, &cf, fr, None, &mut stats, &mut arms, &mut refusals);

        let (g, p) = u.as_if_syms(true, &["acme"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(
            fv.binding(fr, as_if).unwrap(),
            FriendAnswer::Bound {
                rule: FriendBindingRule::Qualified,
                entity: f_decl,
                specialization: false,
                declared_before: BeforeFriend::Depends,
                ns: NsRef::Real(u.ns("acme")),
            }
        );
        assert_friend_view_matches_move(&u, &cf, fr, as_if, &mut stats, &mut arms, &mut refusals);
    }

    // 2. Same-key function waiting in destination (merge) vs different-key
    //    negative twin (Introduces).
    {
        let u = parse(
            "namespace A { struct C { friend /*f1*/ void f(int); friend /*f2*/ void f(double); }; }
             namespace B { void f(int); void f(char); }",
        );
        let c = u.decl("A", "C");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), c)],
            remove: &[(NsRef::Real(u.ns("A")), c)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let frs = u.friends();
        // f(int) merges with B::f(int).
        assert!(matches!(
            fv.binding(frs[0], None).unwrap(),
            FriendAnswer::Bound {
                rule: FriendBindingRule::InnermostNamespace,
                declared_before: BeforeFriend::Depends,
                ..
            }
        ));
        // f(double) has no match in B -> Introduces.
        assert_eq!(
            fv.binding(frs[1], None).unwrap(),
            FriendAnswer::Introduces {
                rule: FriendBindingRule::InnermostNamespace,
                ns: NsRef::Real(u.ns("B")),
            }
        );
        for fr in frs {
            assert_friend_view_matches_move(
                &u,
                &cf,
                fr,
                None,
                &mut stats,
                &mut arms,
                &mut refusals,
            );
        }
    }

    // 3. P1: earlier hidden friend of another class found by qualified friend.
    {
        let u = parse(
            "namespace N { struct A { friend /*f1*/ void k(int); }; }
             namespace M { struct B { friend /*f2*/ void N::k(int); }; }
             namespace Other { int x; }",
        );
        let x = u.decl("Other", "x");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("M")), x)],
            remove: &[(NsRef::Real(u.ns("Other")), x)],
            ..Default::default()
        };
        let fr_b = u.friends()[1];
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let ans = fv.binding(fr_b, None).unwrap();
        assert!(matches!(
            ans,
            FriendAnswer::Bound {
                rule: FriendBindingRule::Qualified,
                declared_before: BeforeFriend::Yes,
                ..
            }
        ));
        assert_friend_view_matches_move(&u, &cf, fr_b, None, &mut stats, &mut arms, &mut refusals);
    }

    // 4. P2: inline namespace exact-scope vs qualified-inline vs ambiguous.
    {
        let u = parse(
            "namespace N {
                 inline namespace inl { void m(int); }
                 struct A { friend /*f1*/ void m(int); };
                 struct B { friend /*f2*/ void N::m(int); };
             }
             namespace M { int y; }",
        );
        let y = u.decl("M", "y");
        // Move y into N so both A and B are after edit_front.
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("N")), y)],
            remove: &[(NsRef::Real(u.ns("M")), y)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let frs = u.friends();
        // A's unqualified `friend void m(int);` introduces N::m (exact scope, NOT inl::m).
        assert_eq!(
            fv.binding(frs[0], None).unwrap(),
            FriendAnswer::Introduces {
                rule: FriendBindingRule::InnermostNamespace,
                ns: NsRef::Real(u.ns("N")),
            }
        );
        // B's qualified `friend void N::m(int);` sees BOTH N::m (A's friend) and N::inl::m
        // -> refuses `-F:inline-ambiguous`!
        let err = fv.binding(frs[1], None).unwrap_err();
        assert_eq!(err.why, "-F:inline-ambiguous");
        assert_friend_view_matches_move(
            &u,
            &cf,
            frs[0],
            None,
            &mut stats,
            &mut arms,
            &mut refusals,
        );

        // Negative twin: remove A so ONLY N::inl::m exists -> B binds N::inl::m!
        let a_cls = u.decl("N", "A");
        let cf2 =
            NsCounterfactual { remove: &[(NsRef::Real(u.ns("N")), a_cls)], ..Default::default() };
        let fv2 = FriendView::new(&u.ast, &cf2).unwrap();
        let ans2 = fv2.binding(frs[1], None).unwrap();
        assert_eq!(
            ans2,
            FriendAnswer::Bound {
                rule: FriendBindingRule::Qualified,
                entity: u.decl("N::inl", "m"),
                specialization: false,
                declared_before: BeforeFriend::Yes,
                ns: NsRef::Real(u.ns("N::inl")),
            }
        );
        assert_friend_view_matches_move(
            &u,
            &cf2,
            frs[1],
            None,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // 5. P4: function template of the name in Q' -> QF refuses `-F:template-candidate`.
    {
        let u = parse(
            "namespace Q { void u(int); template<class U> void u(U); }
             namespace A { struct F { friend /*f1*/ void Q::u(int); }; }
             namespace B { }",
        );
        let f_cls = u.decl("A", "F");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), f_cls)],
            remove: &[(NsRef::Real(u.ns("A")), f_cls)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-F:template-candidate");
    }

    // 6. Using-declaration in N' -> refuses `-F:using`.
    {
        let u = parse(
            "namespace D { void f(int); }
             namespace A { struct C { friend /*f1*/ void f(int); }; }
             namespace B { using D::f; }",
        );
        let c = u.decl("A", "C");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), c)],
            remove: &[(NsRef::Real(u.ns("A")), c)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-F:using");
    }

    // 7. Live negative twin: parameter type rebinding at destination (table A).
    {
        let u = parse(
            "typedef int T;
             namespace A { struct C { friend /*f1*/ void f(T); }; }
             namespace B { typedef char T; void f(int); void f(char); }",
        );
        let c = u.decl("A", "C");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), c)],
            remove: &[(NsRef::Real(u.ns("A")), c)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let err = fv.binding(u.friends()[0], None).unwrap_err();
        assert_eq!(err.why, "-A:chain");
    }

    // 8. Return type table-B scan (change 3 of §4): `decltype(...)` in return type
    //    must be refused (`-B:form`), even though parameters are plain `int`.
    {
        let u = parse(
            "int pick(int);
             namespace A { struct C { friend /*f1*/ decltype(pick(0)) f(int); }; }
             namespace B { char pick(int); int f(int); }",
        );
        let c = u.decl("A", "C");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), c)],
            remove: &[(NsRef::Real(u.ns("A")), c)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-B:form");
    }

    // 9. `as_if` replacing an existing written qualifier whose old prefix is not
    //    visible at the destination.
    {
        let u = parse(
            "namespace A {
                 namespace sub { void f(int); }
                 struct C { friend /*f1*/ void sub::f(int); };
             }
             namespace B { }",
        );
        let c = u.decl("A", "C");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), c)],
            remove: &[(NsRef::Real(u.ns("A")), c)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        // As written: `sub` doesn't resolve from B -> refused (-A:chain).
        assert_eq!(fv.binding(fr, None).unwrap_err().why, "-A:chain");
        // With `as_if ::A::sub`: old `sub::` is replaced -> answers Bound!
        let (g, p) = u.as_if_syms(true, &["A", "sub"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(
            fv.binding(fr, as_if).unwrap(),
            FriendAnswer::Bound {
                rule: FriendBindingRule::Qualified,
                entity: u.decl("A::sub", "f"),
                specialization: false,
                declared_before: BeforeFriend::Yes,
                ns: NsRef::Real(u.ns("A::sub")),
            }
        );
        assert_friend_view_matches_move(&u, &cf, fr, as_if, &mut stats, &mut arms, &mut refusals);
    }

    // 10. Kept entity declared AFTER kept friend in QF -> NotFound!
    {
        let u = parse(
            "namespace Q { }
             namespace A { struct C { friend /*f1*/ void f(int); }; }
             namespace Q { void f(int); }",
        );
        let fr = u.friends()[0];
        let fv = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
        let (g, p) = u.as_if_syms(true, &["Q"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(fv.binding(fr, as_if).unwrap(), FriendAnswer::NotFound);
        assert_friend_view_matches_move(
            &u,
            &NsCounterfactual::NONE,
            fr,
            as_if,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // 11. Rule K′ (`+C:K-bases`): a closed, bound base hierarchy holding none
    //     of the checked names now answers via `+C:K-bases` (both as written
    //     and for non-global `as_if`).
    {
        let u = parse(
            "struct Base { typedef int Inner; };
             namespace A { struct C : Base { friend /*f1*/ void f(C*); }; }
             namespace B { void f(int); }",
        );
        let c = u.decl("A", "C");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), c)],
            remove: &[(NsRef::Real(u.ns("A")), c)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        view_tally();
        let ans = fv.binding(u.friends()[0], None).unwrap();
        let t = view_tally();
        assert_eq!(
            ans,
            FriendAnswer::Introduces {
                rule: FriendBindingRule::InnermostNamespace,
                ns: NsRef::Real(u.ns("B")),
            }
        );
        assert!(t.iter().any(|&(k, _)| k == "+C:K-bases"), "tally: {t:?}");
        assert!(t.iter().any(|&(k, _)| k == "+A:injected-own"), "tally: {t:?}");
        assert!(!t.iter().any(|&(k, _)| k == "-C:K"), "must not count -C:K: {t:?}");
        assert_friend_view_matches_move(
            &u,
            &cf,
            u.friends()[0],
            None,
            &mut stats,
            &mut arms,
            &mut refusals,
        );

        // Non-global `as_if` on a class with bases BEFORE edit_front answers
        // via `+C:K-bases` when `Base` does not hold the head `B`.
        let fv_none = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
        let (global, path) = u.as_if_syms(false, &["B"]);
        view_tally();
        let ans_as_if =
            fv_none.binding(u.friends()[0], Some(AsIf { global, path: &path })).unwrap();
        let t_as_if = view_tally();
        assert_eq!(ans_as_if, FriendAnswer::NotFound);
        assert!(t_as_if.iter().any(|&(k, _)| k == "+C:K-bases"), "tally: {t_as_if:?}");
        assert_friend_view_matches_move(
            &u,
            &NsCounterfactual::NONE,
            u.friends()[0],
            Some(AsIf { global, path: &path }),
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // 12. Preconditions: extern "C", local class, templated class, block-extern,
    //     layout edit, missing written-ref table.
    {
        let u = parse(
            "namespace A {
                 extern \"C\" { struct C { friend /*f1*/ void cf(int); }; }
                 void fn() { void lf(int); struct L { friend /*f2*/ void lf(int); }; }
                 template<class T> struct Tm { friend /*f3*/ void tf(T); };
                 void blk() { extern void bf(int); }
                 struct D { friend /*f4*/ void bf(int); };
             }
             namespace B { int z; }",
        );
        let z = u.decl("B", "z");
        // Remove z after A, and add z to A so edit_front is at A's opening.
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("A")), z)],
            remove: &[(NsRef::Real(u.ns("B")), z)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let frs = u.friends();
        assert_eq!(fv.binding(frs[0], None).unwrap_err().why, "-F:linkage");
        assert_eq!(fv.binding(frs[1], None).unwrap_err().why, "-F:local");
        assert_eq!(fv.binding(frs[2], None).unwrap_err().why, "-F:templated");
        assert_eq!(fv.binding(frs[3], None).unwrap_err().why, "-F:block-extern");

        // Layout edit -> -F:layout.
        let new_ns =
            [NewNs { parent: NsRef::Real(u.ast.tu), name: u.i.intern("NewN"), inline: false }];
        let cf_layout = NsCounterfactual { new_ns: &new_ns, ..Default::default() };
        let fv_layout = FriendView::new(&u.ast, &cf_layout).unwrap();
        assert_eq!(fv_layout.binding(frs[3], None).unwrap_err().why, "-F:layout");

        // A text edit needs fresh preprocessing evidence before any friend lookup.
        let u_no_refs =
            parse_raw("namespace A { struct C { friend void f(int); }; } namespace B { }", false);
        let c = u_no_refs.decl("A", "C");
        assert!(u_no_refs.ast.decl_extent(c).is_none());
        let cf_no = NsCounterfactual {
            add: &[(NsRef::Real(u_no_refs.ns("B")), c)],
            remove: &[(NsRef::Real(u_no_refs.ns("A")), c)],
            ..Default::default()
        };
        assert_eq!(
            FriendView::new(&u_no_refs.ast, &cf_no).unwrap_err(),
            NsViewError::MacroStateUnknown
        );
    }

    // 13. Non-global `as_if` shadowed by a member of the friend's class -> `-F:qualifier`.
    {
        let u = parse(
            "namespace Q { void f(int); }
             namespace A { struct C { struct Q {}; friend /*f1*/ void f(int); }; }
             namespace B { }",
        );
        let fv = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
        let (g, p) = u.as_if_syms(false, &["Q"]);
        assert_eq!(
            fv.binding(u.friends()[0], Some(AsIf { global: g, path: &p })).unwrap_err().why,
            "-F:qualifier"
        );
    }

    // 14. Frozen prefix F0 fires for non-introducing friend before edit_front,
    //     and does NOT fire when introduces=true.
    {
        let u = parse(
            "namespace Pre {
                 void f(int);
                 struct P1 { friend /*f1*/ void f(int); };
                 struct P2 { friend /*f2*/ void g(int); };
             }
             namespace A { int x; }
             namespace B { }",
        );
        let x = u.decl("A", "x");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), x)],
            remove: &[(NsRef::Real(u.ns("A")), x)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let frs = u.friends();

        view_tally();
        let ans1 = fv.binding(frs[0], None).unwrap();
        let t1 = view_tally();
        assert_eq!(
            ans1,
            FriendAnswer::Bound {
                rule: FriendBindingRule::InnermostNamespace,
                entity: u.decl("Pre", "f"),
                specialization: false,
                declared_before: BeforeFriend::Yes,
                ns: NsRef::Real(u.ns("Pre")),
            }
        );
        assert!(t1.iter().any(|&(k, _)| k == "+F:F0"), "expected +F:F0: {t1:?}");

        view_tally();
        let ans2 = fv.binding(frs[1], None).unwrap();
        let t2 = view_tally();
        assert_eq!(
            ans2,
            FriendAnswer::Introduces {
                rule: FriendBindingRule::InnermostNamespace,
                ns: NsRef::Real(u.ns("Pre")),
            }
        );
        assert!(
            t2.iter().any(|&(k, _)| k == "+F:U-introduces"),
            "expected +F:U-introduces: {t2:?}"
        );
        assert_friend_view_matches_move(
            &u,
            &cf,
            frs[0],
            None,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
        assert_friend_view_matches_move(
            &u,
            &cf,
            frs[1],
            None,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    assert!(stats.matched > 0);
}

#[test]
#[allow(clippy::too_many_lines)]
fn friend_view_rule_k_prime_twins() {
    let mut stats = FriendHarnessStats::default();
    let (mut arms, mut refusals) = (Tally::new(), Tally::new());

    // 1. CRTP facade positive twin (`+C:K-bases`).
    {
        let u = parse(
            "template <class D> struct Facade { int unrelated; };
             namespace A {
                 struct It : Facade<It> {
                     friend /*f1*/ bool operator==(const It&, const It&);
                 };
             }
             namespace B { void f(int); }",
        );
        let it = u.decl("A", "It");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), it)],
            remove: &[(NsRef::Real(u.ns("A")), it)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        view_tally();
        let ans = fv.binding(u.friends()[0], None).unwrap();
        let t = view_tally();
        assert_eq!(
            ans,
            FriendAnswer::Introduces {
                rule: FriendBindingRule::InnermostNamespace,
                ns: NsRef::Real(u.ns("B")),
            }
        );
        assert!(t.iter().any(|&(k, _)| k == "+C:K-bases"), "tally: {t:?}");
        assert_friend_view_matches_move(
            &u,
            &cf,
            u.friends()[0],
            None,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // 2. CRTP facade negative twin: base holds checked name -> `-C:K-base-found`.
    {
        let u = parse(
            "template <class D> struct Facade { using Tag = int; };
             namespace A {
                 struct It : Facade<It> { friend /*f1*/ void f(Tag); };
             }
             namespace B { void f(int); void f(char); }",
        );
        let it = u.decl("A", "It");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), it)],
            remove: &[(NsRef::Real(u.ns("A")), it)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-C:K-base-found");
    }

    // 3a. Partial specialization of base template holding checked name (live!):
    //     primary pattern has no `Tag`; moving `It` to `B` rebinds `Arg` to
    //     `int*`, selecting the partial specialization that declares `Tag`.
    {
        let u = parse(
            "typedef char Tag;
             typedef double Arg;
             template <class T> struct Facade { int unrelated; };
             template <class T> struct Facade<T*> { using Tag = int; };
             namespace A {
                 struct It : Facade<Arg> { friend /*f1*/ void f(Tag); };
             }
             namespace B {
                 typedef int* Arg;
                 void f(char);
                 void f(int);
             }",
        );
        let it = u.decl("A", "It");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), it)],
            remove: &[(NsRef::Real(u.ns("A")), it)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-C:K-base-found");
        // Verify liveness: pasted at end of B, `It` inherits `Facade<int*>` and
        // `f(Tag)` binds `B::f(int)` instead of `B::f(char)`.
        let [_, at_end] = moved_sources_for_friend(&u, &cf, u.friends()[0], None).unwrap();
        let m = parse(&at_end);
        let m_fr = m.friends()[0];
        let bound = m.ast.friend_binding(m_fr).bound.expect("bound in P'");
        let chain = m.chain_entries(bound, None);
        assert!(
            chain.iter().any(|(_, t)| t.contains("f(int)")),
            "expected live B::f(int): {chain:?}"
        );
    }

    // 3b. Explicit specialization of base template holding checked name (live!).
    {
        let u = parse(
            "typedef char Tag;
             typedef double Arg;
             template <class T> struct Facade { int unrelated; };
             template <> struct Facade<int> { using Tag = int; };
             namespace A {
                 struct It : Facade<Arg> { friend /*f1*/ void f(Tag); };
             }
             namespace B {
                 typedef int Arg;
                 void f(char);
                 void f(int);
             }",
        );
        let it = u.decl("A", "It");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), it)],
            remove: &[(NsRef::Real(u.ns("A")), it)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-C:K-base-found");
        let [_, at_end] = moved_sources_for_friend(&u, &cf, u.friends()[0], None).unwrap();
        let m = parse(&at_end);
        let m_fr = m.friends()[0];
        let bound = m.ast.friend_binding(m_fr).bound.expect("bound in P'");
        let chain = m.chain_entries(bound, None);
        assert!(
            chain.iter().any(|(_, t)| t.contains("f(int)")),
            "expected live B::f(int): {chain:?}"
        );
    }

    // 4. Base injected-class-name twin (concrete and template) -> `-C:K-base-found`.
    {
        let u = parse(
            "struct Base {};
             template <class T> struct Facade {};
             namespace A {
                 struct D1 : Base { friend /*f1*/ void f(Base); };
                 struct D2 : Facade<D2> { friend /*f2*/ void f(Facade<D2>); };
             }
             namespace B { void f(int); }",
        );
        let d1 = u.decl("A", "D1");
        let d2 = u.decl("A", "D2");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d1), (NsRef::Real(u.ns("B")), d2)],
            remove: &[(NsRef::Real(u.ns("A")), d1), (NsRef::Real(u.ns("A")), d2)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let frs = u.friends();
        assert_eq!(fv.binding(frs[0], None).unwrap_err().why, "-C:K-base-found");
        assert_eq!(fv.binding(frs[1], None).unwrap_err().why, "-C:K-base-found");
    }

    // 5. Open base twins -> `-C:K-base-open` (dependent member base,
    //    template-parameter base, dependent `using`, pack expansion, decltype).
    {
        let u = parse(
            "struct OptBase { using node_base_type = struct NodeBase {}; };
             struct PlainBase {};
             PlainBase make_base();
             template <class Opt> struct NodeImpl : Opt::node_base_type {};
             template <class T> struct OpenParam : T {};
             template <class T> struct Holder { int x; };
             template <class T> struct DepUsing : Holder<T> { using Holder<T>::x; };
             template <class... Bs> struct PackBase : Bs... {};
             namespace A {
                 struct D1 : NodeImpl<OptBase> { friend /*f1*/ void f(int); };
                 struct D2 : OpenParam<PlainBase> { friend /*f2*/ void f(int); };
                 struct D3 : DepUsing<int> { friend /*f3*/ void f(int); };
                 struct D4 : PackBase<PlainBase> { friend /*f4*/ void f(int); };
                 struct D5 : decltype(make_base()) { friend /*f5*/ void f(int); };
             }
             namespace B { void f(int); }",
        );
        let mut add = Vec::new();
        let mut rem = Vec::new();
        for name in ["D1", "D2", "D3", "D4", "D5"] {
            let d = u.decl("A", name);
            add.push((NsRef::Real(u.ns("B")), d));
            rem.push((NsRef::Real(u.ns("A")), d));
        }
        let cf = NsCounterfactual { add: &add, remove: &rem, ..Default::default() };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        for fr in u.friends() {
            assert_eq!(fv.binding(fr, None).unwrap_err().why, "-C:K-base-open");
        }
    }

    // 6. Base-specifier name rebinding, typedef, alias template, and
    //    class-qualified base -> `-C:K-base-name`.
    {
        let u = parse(
            "struct Base { int x; };
             typedef Base AliasB;
             template <class T> struct Facade { int x; };
             template <class T> using AliasF = Facade<T>;
             struct Outer { struct InnerBase {}; };
             namespace A {
                 struct D1 : Base { friend /*f1*/ void f(int); };
                 struct D2 : AliasB { friend /*f2*/ void f(int); };
                 struct D3 : AliasF<D3> { friend /*f3*/ void f(int); };
                 struct D4 : Outer::InnerBase { friend /*f4*/ void f(int); };
             }
             namespace B {
                 struct Base { using Tag = int; };
                 void f(int);
             }",
        );
        let mut add = Vec::new();
        let mut rem = Vec::new();
        for name in ["D1", "D2", "D3", "D4"] {
            let d = u.decl("A", name);
            add.push((NsRef::Real(u.ns("B")), d));
            rem.push((NsRef::Real(u.ns("A")), d));
        }
        let cf = NsCounterfactual { add: &add, remove: &rem, ..Default::default() };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        for fr in u.friends() {
            assert_eq!(fv.binding(fr, None).unwrap_err().why, "-C:K-base-name");
        }
    }

    // 7. Ancestor base inside H rebinding (live!): `GrandBase` moves into `B`
    //    where `Mid : GrandBase` and `D : Mid` live after `edit_front`.
    {
        let u = parse(
            "typedef char Tag;
             struct GrandBase { int x; };
             namespace A { struct GrandBase { using Tag = int; }; }
             namespace B {
                 struct Mid : GrandBase {};
                 struct D : Mid { friend /*f1*/ void f(Tag); };
                 void f(char);
                 void f(int);
             }",
        );
        let gb = u.decl("A", "GrandBase");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), gb)],
            remove: &[(NsRef::Real(u.ns("A")), gb)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-C:K-base-name");
        // Verify liveness: pasted at start of B, `Mid : GrandBase` inherits
        // `A::GrandBase` (holding `using Tag = int;`), so `f(Tag)` binds `B::f(int)`.
        let [at_start, _] = moved_sources_for_friend(&u, &cf, u.friends()[0], None).unwrap();
        let m = parse(&at_start);
        let m_fr = m.friends()[0];
        let bound = m.ast.friend_binding(m_fr).bound.expect("bound in P'");
        let chain = m.chain_entries(bound, None);
        assert!(
            chain.iter().any(|(_, t)| t.contains("f(int)")),
            "expected live B::f(int): {chain:?}"
        );
    }

    // 8. `using Base::Tag;` in class `D` -> `-C:K-using`.
    {
        let u = parse(
            "struct Base { using Tag = int; };
             namespace A {
                 struct D : Base {
                     using Base::Tag;
                     friend /*f1*/ void f(Tag);
                 };
             }
             namespace B { void f(int); }",
        );
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-C:K-using");
    }

    // 9. Non-global `as_if` first component shadowed by a base class ->
    //    `-C:K-base-found`; global `::B` still answers via `+C:K-bases`.
    {
        let u = parse(
            "struct Base { struct B {}; };
             namespace B { void f(int); }
             namespace A {
                 struct D : Base { friend /*f1*/ void f(int); };
             }",
        );
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let (g_rel, p_rel) = u.as_if_syms(false, &["B"]);
        assert_eq!(
            fv.binding(u.friends()[0], Some(AsIf { global: g_rel, path: &p_rel })).unwrap_err().why,
            "-C:K-base-found"
        );
        let (g_abs, p_abs) = u.as_if_syms(true, &["B"]);
        view_tally();
        let ans = fv.binding(u.friends()[0], Some(AsIf { global: g_abs, path: &p_abs })).unwrap();
        let t = view_tally();
        assert!(matches!(ans, FriendAnswer::Bound { .. }), "got {ans:?}");
        assert!(t.iter().any(|&(k, _)| k == "+C:K-bases"), "tally: {t:?}");
        assert_friend_view_matches_move(
            &u,
            &cf,
            u.friends()[0],
            Some(AsIf { global: g_abs, path: &p_abs }),
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // 10. `injected-own` preserved (`struct D : Base { friend void f(D); };`
    //     where `Base` does not hold `D`) -> answers via `+C:K-bases` + `+A:injected-own`.
    {
        let u = parse(
            "struct Base { int unrelated; };
             namespace A {
                 struct D : Base { friend /*f1*/ void f(D); };
             }
             namespace B { void f(int); }",
        );
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        view_tally();
        let ans = fv.binding(u.friends()[0], None).unwrap();
        let t = view_tally();
        assert_eq!(
            ans,
            FriendAnswer::Introduces {
                rule: FriendBindingRule::InnermostNamespace,
                ns: NsRef::Real(u.ns("B")),
            }
        );
        assert!(t.iter().any(|&(k, _)| k == "+C:K-bases"), "tally: {t:?}");
        assert!(t.iter().any(|&(k, _)| k == "+A:injected-own"), "tally: {t:?}");
        assert_friend_view_matches_move(
            &u,
            &cf,
            u.friends()[0],
            None,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    assert!(arms.get("+C:K-bases").copied().unwrap_or(0) >= 3, "arms: {arms:?}");
}

#[test]
#[allow(clippy::too_many_lines)]
fn friend_view_stage_1b_declaring_elaborated_twins() {
    let mut stats = FriendHarnessStats::default();
    let (mut arms, mut refusals) = (Tally::new(), Tally::new());

    // P21k (arm U; D kept in A; Z::Arg moved into A; partial spec F<T*> holds Tag2):
    // `struct Tag2*` declares `A::Tag2` in P (no written-ref row), but in P'
    // `D` inherits `F<int*>` and `struct Tag2*` finds `F<int*>::Tag2`, binding `A::f(T2*)`.
    {
        let u = parse(
            "typedef double Arg;
             template<class T> struct F { int u; };
             template<class T> struct F<T*> { struct Tag2 {}; };
             typedef F<int*>::Tag2 T2;
             namespace Z { typedef int* Arg; }
             namespace A { void f(T2*); }
             namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }",
        );
        let arg = u.decl("Z", "Arg");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("A")), arg)],
            remove: &[(NsRef::Real(u.ns("Z")), arg)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        assert_eq!(fv.binding(fr, None).unwrap_err().why, "-C:K-base-found");
        // Verify liveness: pasted at start of A, `Z::Arg` precedes `D`, so
        // `f(struct Tag2*)` binds `A::f(T2*)` instead of introducing a new function.
        let [at_start, _] = moved_sources_for_friend(&u, &cf, fr, None).unwrap();
        let m = parse(&at_start);
        let m_fr = m.friends()[0];
        let bound = m.ast.friend_binding(m_fr).bound.expect("P21k must bind A::f(T2*) in P'");
        let chain = m.chain_entries(bound, None);
        assert!(
            chain.iter().any(|(_, t)| t.contains("f(T2*)")),
            "P21k expected live A::f(T2*): {chain:?}"
        );
    }

    // P21l (arm U; D moved A -> B where B has `typedef int* Arg; void f(T2*);`):
    // Must refuse `-C:K-base-found` (NOT return `Introduces`).
    {
        let u = parse(
            "typedef double Arg;
             template<class T> struct F { int u; };
             template<class T> struct F<T*> { struct Tag2 {}; };
             typedef F<int*>::Tag2 T2;
             namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }
             namespace B { typedef int* Arg; void f(T2*); }",
        );
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        assert_eq!(fv.binding(fr, None).unwrap_err().why, "-C:K-base-found");
        let [_, at_end] = moved_sources_for_friend(&u, &cf, fr, None).unwrap();
        let m = parse(&at_end);
        let m_fr = m.friends()[0];
        let bound = m.ast.friend_binding(m_fr).bound.expect("P21l must bind B::f(T2*) in P'");
        let chain = m.chain_entries(bound, None);
        assert!(
            chain.iter().any(|(_, t)| t.contains("f(T2*)")),
            "P21l expected live B::f(T2*): {chain:?}"
        );
    }

    // P21m (arm QF; `as_if ::B`; explicit spec F<int> holds Tag2; Z::Arg moved into A):
    // Must refuse `-C:K-base-found` (NOT return `NotFound`).
    {
        let u = parse(
            "typedef double Arg;
             template<class T> struct F { int u; };
             template<> struct F<int> { struct Tag2 {}; };
             typedef F<int>::Tag2 T2;
             namespace B { void f(T2*); }
             namespace Z { typedef int Arg; }
             namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }",
        );
        let arg = u.decl("Z", "Arg");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("A")), arg)],
            remove: &[(NsRef::Real(u.ns("Z")), arg)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        let (g, p) = u.as_if_syms(true, &["B"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(fv.binding(fr, as_if).unwrap_err().why, "-C:K-base-found");
        let [at_start, _] = moved_sources_for_friend(&u, &cf, fr, as_if).unwrap();
        let m = parse(&at_start);
        let m_fr = m.friends()[0];
        let bound = m.ast.friend_binding(m_fr).bound.expect("P21m must bind ::B::f(T2*) in P'");
        let chain = m.chain_entries(bound, None);
        assert!(
            chain.iter().any(|(_, t)| t.contains("f(T2*)")),
            "P21m expected live ::B::f(T2*): {chain:?}"
        );
    }

    // P22a (no-base declaring elaborated-type-specifier; Z::Tag2 + Z::f moved into A):
    // Must refuse `-A:E2` (live: in P' pasted at start of A, friend binds A::f(Tag2*)).
    {
        let u = parse(
            "namespace Z { struct Tag2 {}; void f(Tag2*); }
             namespace A { struct D { friend /*f1*/ void f(struct Tag2*); }; }",
        );
        let tag2 = u.decl("Z", "Tag2");
        let zf = u.decl("Z", "f");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("A")), tag2), (NsRef::Real(u.ns("A")), zf)],
            remove: &[(NsRef::Real(u.ns("Z")), tag2), (NsRef::Real(u.ns("Z")), zf)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        assert_eq!(fv.binding(fr, None).unwrap_err().why, "-A:E2");
        let [at_start, _] = moved_sources_for_friend(&u, &cf, fr, None).unwrap();
        let m = parse(&at_start);
        let m_fr = m.friends()[0];
        assert!(m.ast.friend_binding(m_fr).bound.is_some(), "P22a must bind in P'");
    }

    // P22b (direct base G1 already holds Tag2; empty counterfactual):
    // Must match P cleanly.
    {
        let u = parse(
            "struct G0 {}; struct G1 { struct Tag2 {}; };
             typedef G1::Tag2 T2;
             namespace A { void f(T2*); typedef G0 GB; }
             namespace A { struct D : G1 { friend /*f1*/ void f(struct Tag2*); }; }",
        );
        let cf = NsCounterfactual::default();
        assert_friend_view_matches_move(
            &u,
            &cf,
            u.friends()[0],
            None,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // P22c (no-base declaring elaborated-type-specifier; B precedes edit front with
    // `struct Tag2 {}; void f(Tag2*);`, A::D moved to B): `declares_no_tag` must
    // check the enclosing namespace block and refuse `-A:E2`.
    {
        let u = parse(
            "namespace B { struct Tag2 {}; void f(Tag2*); }
             namespace A { struct D { friend /*f1*/ void f(struct Tag2*); }; }",
        );
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        assert_eq!(fv.binding(fr, None).unwrap_err().why, "-A:E2");
        let [_, at_end] = moved_sources_for_friend(&u, &cf, fr, None).unwrap();
        let m = parse(&at_end);
        let m_fr = m.friends()[0];
        assert!(m.ast.friend_binding(m_fr).bound.is_some(), "P22c must bind B::f(Tag2*) in P'");
    }

    // Return-type, template-arg, and macro-expanded declaring elaborated-type-specifiers
    // with a templated base whose specialization holds `Tag2`: all must refuse `-C:K-base-found`.
    for src in [
        "typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct Tag2 {}; };
         namespace Z { typedef int* Arg; }
         namespace A { struct D : F<Arg> { friend /*f1*/ struct Tag2* f(); }; }",
        "typedef double Arg;
         template<class T> struct W {};
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct Tag2 {}; };
         namespace Z { typedef int* Arg; }
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(W<struct Tag2*>); }; }",
        "#define KILN_ELAB_TAG struct Tag2
         typedef double Arg;
         template<class T> struct F { int u; };
         template<class T> struct F<T*> { struct Tag2 {}; };
         namespace Z { typedef int* Arg; }
         namespace A { struct D : F<Arg> { friend /*f1*/ void f(KILN_ELAB_TAG*); }; }",
    ] {
        let u = parse(src);
        let arg = u.decl("Z", "Arg");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("A")), arg)],
            remove: &[(NsRef::Real(u.ns("Z")), arg)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-C:K-base-found");
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn friend_view_wp4086_declaring_elaborated_answers_and_refusals() {
    let mut stats = FriendHarnessStats::default();
    let (mut arms, mut refusals) = (Tally::new(), Tally::new());

    // 1. P21b (direct base G holds Tag2, friend declares Tag3; A::D -> B):
    //    K′ clears G (+C:K-bases), Tag3 not in ΔNames, Tag3 not found in P′ -> answers!
    {
        let u = parse(
            "struct G { struct Tag2 {}; };
             namespace A { struct D : G { friend /*f1*/ void f(struct Tag3*); }; }
             namespace B { }",
        );
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        view_tally();
        let ans = fv.binding(fr, None).expect("P21b must answer");
        let tally = view_tally();
        assert_eq!(
            ans,
            FriendAnswer::Introduces {
                rule: FriendBindingRule::InnermostNamespace,
                ns: NsRef::Real(b),
            }
        );
        assert!(tally.iter().any(|&(k, _)| k == "+C:K-bases"), "P21b tally: {tally:?}");
        assert_friend_view_matches_move(&u, &cf, fr, None, &mut stats, &mut arms, &mut refusals);
        let (global, path) = u.as_if_syms(true, &["B"]);
        let as_if = Some(AsIf { global, path: &path });
        assert_eq!(
            fv.binding(fr, as_if).expect("P21b as_if ::B must answer"),
            FriendAnswer::NotFound
        );
        assert_friend_view_matches_move(&u, &cf, fr, as_if, &mut stats, &mut arms, &mut refusals);
    }

    // 2. No-base declaring friend (moved A::D -> B): answers and matches moved program.
    {
        let u = parse(
            "namespace A { struct D { friend /*f1*/ void f(struct Tag3*); }; }
             namespace B { }",
        );
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        assert_eq!(
            fv.binding(fr, None).expect("no-base moved declaring friend must answer"),
            FriendAnswer::Introduces {
                rule: FriendBindingRule::InnermostNamespace,
                ns: NsRef::Real(b),
            }
        );
        assert_friend_view_matches_move(&u, &cf, fr, None, &mut stats, &mut arms, &mut refusals);
    }

    // 3. No-base declaring friend (kept D in A, unrelated move Z::x -> B): answers.
    {
        let u = parse(
            "namespace Z { int x; }
             namespace A { struct D { friend /*f1*/ void f(struct Tag3*); }; }
             namespace B { }",
        );
        let x = u.decl("Z", "x");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), x)],
            remove: &[(NsRef::Real(u.ns("Z")), x)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        assert_eq!(
            fv.binding(fr, None).expect("no-base kept declaring friend must answer"),
            FriendAnswer::Introduces {
                rule: FriendBindingRule::InnermostNamespace,
                ns: NsRef::Real(u.ns("A")),
            }
        );
        assert_friend_view_matches_move(&u, &cf, fr, None, &mut stats, &mut arms, &mut refusals);
    }

    // 4. Unrelated class holding `Tag3` (not in D's bases or namespace scope): still answers.
    {
        let u = parse(
            "struct Unrelated { struct Tag3 {}; };
             namespace A { struct D { friend /*f1*/ void f(struct Tag3*); }; }
             namespace B { }",
        );
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        assert_eq!(
            fv.binding(fr, None).expect("unrelated class member must not block answering"),
            FriendAnswer::Introduces {
                rule: FriendBindingRule::InnermostNamespace,
                ns: NsRef::Real(u.ns("B")),
            }
        );
        assert_friend_view_matches_move(&u, &cf, fr, None, &mut stats, &mut arms, &mut refusals);
    }

    // 5. Refusing twins for condition (i) — declared name in ΔNames -> `-A:E2`.
    {
        // Kept D in A; Z::Tag3 moved to unrelated namespace C.
        let u = parse(
            "namespace Z { struct Tag3 {}; }
             namespace C { }
             namespace A { struct D { friend /*f1*/ void f(struct Tag3*); }; }",
        );
        let tag3 = u.decl("Z", "Tag3");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("C")), tag3)],
            remove: &[(NsRef::Real(u.ns("Z")), tag3)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-A:E2");
    }
    {
        // Moved A::D -> B AND Z::Tag3 -> C (another edit carries Tag3 into ΔNames).
        let u = parse(
            "namespace Z { struct Tag3 {}; }
             namespace C { }
             namespace A { struct D { friend /*f1*/ void f(struct Tag3*); }; }
             namespace B { }",
        );
        let d = u.decl("A", "D");
        let tag3 = u.decl("Z", "Tag3");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d), (NsRef::Real(u.ns("C")), tag3)],
            remove: &[(NsRef::Real(u.ns("A")), d), (NsRef::Real(u.ns("Z")), tag3)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-A:E2");
    }

    // 6. Refusing twins for condition (ii) — base holds the declared tag -> `-C:K-base-found`.
    {
        // P21b variant where direct base G holds `struct Tag3 {};`.
        let u = parse(
            "struct G { struct Tag3 {}; };
             namespace A { struct D : G { friend /*f1*/ void f(struct Tag3*); }; }
             namespace B { }",
        );
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-C:K-base-found");
    }
    {
        // P21h: D : F<Arg> moved A -> B, F<T*> holds Tag2, B clean -> `-C:K-base-found`.
        let u = parse(
            "typedef double Arg;
             template<class T> struct F { int u; };
             template<class T> struct F<T*> { struct Tag2 {}; };
             namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }
             namespace B { typedef int* Arg; }",
        );
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-C:K-base-found");
    }
    {
        // P21j: D : F<Arg> kept in A, Z::Arg moved to A, F<T*> holds Tag2 -> `-C:K-base-found`.
        let u = parse(
            "typedef double Arg;
             template<class T> struct F { int u; };
             template<class T> struct F<T*> { struct Tag2 {}; };
             namespace Z { typedef int* Arg; }
             namespace A { struct D : F<Arg> { friend /*f1*/ void f(struct Tag2*); }; }",
        );
        let arg = u.decl("Z", "Arg");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("A")), arg)],
            remove: &[(NsRef::Real(u.ns("Z")), arg)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-C:K-base-found");
    }

    // 7. Refusing twins for condition (iii) — tag found in P′ -> `-A:E2`.
    for src in [
        // Tag3 already exists in destination B.
        "namespace A { struct D { friend /*f1*/ void f(struct Tag3*); }; }
         namespace B { struct Tag3 {}; }",
        // Tag3 exists at global scope after A (visible when D moves to B).
        "namespace A { struct D { friend /*f1*/ void f(struct Tag3*); }; }
         struct Tag3 {};
         namespace B { }",
        // Tag3 exists as a type alias in B.
        "namespace A { struct D { friend /*f1*/ void f(struct Tag3*); }; }
         namespace B { using Tag3 = int; }",
        // Tag3 has a later redeclaration in A.
        "namespace A { struct D { friend /*f1*/ void f(struct Tag3*); }; struct Tag3 {}; }
         namespace B { }",
        // Tag3 has another ElaboratedUse outside D's friend in A.
        "namespace A { struct D { friend /*f1*/ void f(struct Tag3*); }; void f(struct Tag3*); }
         namespace B { }",
    ] {
        let u = parse(src);
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(u.friends()[0], None).unwrap_err().why, "-A:E2", "src: {src}");
    }
    // `as_if ::Q` where `Q` holds `struct Tag3 {}; void f(Tag3*);` -> `-A:E2`.
    {
        let u = parse(
            "namespace Q { struct Tag3 {}; void f(Tag3*); }
             namespace A { struct D { friend /*f1*/ void f(struct Tag3*); }; }
             namespace B { }",
        );
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let (g, p) = u.as_if_syms(true, &["Q"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(fv.binding(u.friends()[0], as_if).unwrap_err().why, "-A:E2");
    }

    // 8. Non-FriendView (`lookup_in_namespace`) keeps refusing `-A:E2`.
    {
        let u = parse(
            "namespace A { void f(struct Tag3*); }
             namespace B { void f(int); }",
        );
        let f = u.decl("A", "f");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), f)],
            remove: &[(NsRef::Real(u.ns("A")), f)],
            ..Default::default()
        };
        view_tally();
        let err = lookup_in_namespace(&u.ast, NsRef::Real(b), u.id("f"), &cf).unwrap_err();
        let t = view_tally();
        assert!(matches!(err, NsViewError::Unanswerable(_)));
        assert!(t.iter().any(|&(k, _)| k == "-A:E2"), "non-FriendView tally: {t:?}");
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn friend_view_qf_declarator_scope_twins() {
    let mut stats = FriendHarnessStats::default();
    let (mut arms, mut refusals) = (Tally::new(), Tally::new());

    // R1 (`as_if ::A`): `A` shadows `S0` with `typedef char S0;`, so `P'`
    // binds `A::f(char)` rather than `A::f(::S0)`. Must refuse `-F:q-name`.
    {
        let u = parse(
            "namespace Z { int z; }
             struct S0 {};
             namespace A { void f(S0); void f(char); typedef char S0; }
             namespace B { struct C { friend /*f1*/ void f(S0); }; }",
        );
        let z = u.decl("Z", "z");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), z)],
            remove: &[(NsRef::Real(u.ns("Z")), z)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        let (g, p) = u.as_if_syms(true, &["A"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(fv.binding(fr, as_if).unwrap_err().why, "-F:q-name");
        assert_friend_view_matches_move(&u, &cf, fr, as_if, &mut stats, &mut arms, &mut refusals);
    }

    // R1b (`NotFound` variant of R1): `A` lacks `f(::S0)` and has `f(char)` +
    // `typedef char S0;`. Must refuse `-F:q-name` rather than return `NotFound`.
    {
        let u = parse(
            "namespace Z { int z; }
             struct S0 {};
             namespace A { void f(char); typedef char S0; }
             namespace B { struct C { friend /*f1*/ void f(S0); }; }",
        );
        let z = u.decl("Z", "z");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), z)],
            remove: &[(NsRef::Real(u.ns("Z")), z)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        let (g, p) = u.as_if_syms(true, &["A"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(fv.binding(fr, as_if).unwrap_err().why, "-F:q-name");
        assert_friend_view_matches_move(&u, &cf, fr, as_if, &mut stats, &mut arms, &mut refusals);
    }

    // R1-none (`NsCounterfactual::NONE`, frozen prefix, `as_if ::A`): even
    // before `edit_front`, `as_if` changes declarator scope and must refuse.
    {
        let u = parse(
            "struct S0 {};
             namespace A { void f(S0); void f(char); typedef char S0; }
             namespace B { struct C { friend /*f1*/ void f(S0); }; }",
        );
        let fv = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
        let fr = u.friends()[0];
        let (g, p) = u.as_if_syms(true, &["A"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(fv.binding(fr, as_if).unwrap_err().why, "-F:q-name");
        assert_friend_view_matches_move(
            &u,
            &NsCounterfactual::NONE,
            fr,
            as_if,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // R2d (as written): `C` moves `B -> B2` and `typedef char T` moves `Z -> A`.
    // Must refuse `-F:q-name`.
    {
        let u = parse(
            "struct T {}; typedef T U;
             namespace A { void f(U); void f(char); }
             namespace Z { typedef char T; }
             namespace B { struct C { friend /*f1*/ void A::f(T); }; }
             namespace B2 { }",
        );
        let t = u.decl("Z", "T");
        let c = u.decl("B", "C");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("A")), t), (NsRef::Real(u.ns("B2")), c)],
            remove: &[(NsRef::Real(u.ns("Z")), t), (NsRef::Real(u.ns("B")), c)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let fr = u.friends()[0];
        assert_eq!(fv.binding(fr, None).unwrap_err().why, "-F:q-name");
        assert_friend_view_matches_move(&u, &cf, fr, None, &mut stats, &mut arms, &mut refusals);
    }

    // Nested `Q'` (`Outer::A`): `Outer` encloses `A` (not `B`), so Kiln pushes
    // `[Outer::A, Outer]` and `Outer::S0` intercepts `S0`. Must refuse `-F:q-name`.
    {
        let u = parse(
            "struct S0 {};
             namespace Outer {
                 typedef char S0;
                 namespace A { void f(::S0); void f(char); }
             }
             namespace B { struct C { friend /*f1*/ void f(S0); }; }",
        );
        let fv = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
        let fr = u.friends()[0];
        let (g, p) = u.as_if_syms(true, &["Outer", "A"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(fv.binding(fr, as_if).unwrap_err().why, "-F:q-name");
        assert_friend_view_matches_move(
            &u,
            &NsCounterfactual::NONE,
            fr,
            as_if,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // Inline namespace and using-directive inside `Q'` shadowing `S0`.
    for src in [
        "struct S0 {};
         namespace A { inline namespace I { typedef char S0; } void f(::S0); void f(char); }
         namespace B { struct C { friend /*f1*/ void f(S0); }; }",
        "struct S0 {};
         namespace M { typedef char S0; }
         namespace A { using namespace M; void f(::S0); void f(char); }
         namespace B { struct C { friend /*f1*/ void f(S0); }; }",
    ] {
        let u = parse(src);
        let fv = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
        let fr = u.friends()[0];
        let (g, p) = u.as_if_syms(true, &["A"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(fv.binding(fr, as_if).unwrap_err().why, "-F:q-name", "{src}");
        assert_friend_view_matches_move(
            &u,
            &NsCounterfactual::NONE,
            fr,
            as_if,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // Replacing `OldQ::f(S0)` (where `S0` resolved in `OldQ`) with `as_if ::NewQ`
    // drops `OldQ` from declarator scope -> must refuse `-F:q-name`.
    {
        let u = parse(
            "struct S0 {};
             namespace OldQ { typedef char S0; void f(char); }
             namespace NewQ { void f(char); void f(S0); }
             namespace B { struct C { friend /*f1*/ void OldQ::f(S0); }; }",
        );
        let fv = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
        let fr = u.friends()[0];
        let (g, p) = u.as_if_syms(true, &["NewQ"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(fv.binding(fr, as_if).unwrap_err().why, "-F:q-name");
        assert_friend_view_matches_move(
            &u,
            &NsCounterfactual::NONE,
            fr,
            as_if,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // Injected-class-name `C*` shadowed by `A::C` pushed above class scope.
    {
        let u = parse(
            "namespace A { struct C {}; void f(C*); }
             namespace B { struct C { friend /*f1*/ void f(C*); }; }",
        );
        let fv = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
        let fr = u.friends()[0];
        let (g, p) = u.as_if_syms(true, &["A"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(fv.binding(fr, as_if).unwrap_err().why, "-F:q-name");
        assert_friend_view_matches_move(
            &u,
            &NsCounterfactual::NONE,
            fr,
            as_if,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // Leading unqualified component `X` of `X::S0` shadowed by `A::X`.
    {
        let u = parse(
            "namespace X { struct S0 {}; }
             namespace A { namespace X { typedef char S0; } void f(::X::S0); void f(char); }
             namespace B { struct C { friend /*f1*/ void f(X::S0); }; }",
        );
        let fv = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
        let fr = u.friends()[0];
        let (g, p) = u.as_if_syms(true, &["A"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert_eq!(fv.binding(fr, as_if).unwrap_err().why, "-F:q-name");
        assert_friend_view_matches_move(
            &u,
            &NsCounterfactual::NONE,
            fr,
            as_if,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // Positive twins:
    // 1. Globally qualified `::S0` is NOT intercepted by `A::S0`.
    // 2. `using ::S0;` in `A` names the exact same entity `::S0`.
    // 3. Leading return type `S0*` BEFORE the declarator-id is NOT in `A`'s declarator scope.
    for src in [
        "struct S0 {};
         namespace A { void f(::S0); void f(char); typedef char S0; }
         namespace B { struct C { friend /*f1*/ void f(::S0); }; }",
        "struct S0 {};
         namespace A { using ::S0; void f(S0); void f(char); }
         namespace B { struct C { friend /*f1*/ void f(S0); }; }",
        "struct S0 {};
         namespace A { ::S0* f(int); typedef char S0; }
         namespace B { struct C { friend /*f1*/ S0* f(int); }; }",
    ] {
        let u = parse(src);
        let fv = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
        let fr = u.friends()[0];
        let (g, p) = u.as_if_syms(true, &["A"]);
        let as_if = Some(AsIf { global: g, path: &p });
        assert!(
            matches!(fv.binding(fr, as_if), Ok(FriendAnswer::Bound { .. })),
            "expected Bound for positive twin:\n{src}\ngot: {:?}",
            fv.binding(fr, as_if)
        );
        assert_friend_view_matches_move(
            &u,
            &NsCounterfactual::NONE,
            fr,
            as_if,
            &mut stats,
            &mut arms,
            &mut refusals,
        );
    }

    // Qualified friend in `B::Db` targeting `A::f(T0)` rebinds to `A::f(char)`
    // after `Z::T0 -> A` and redeclares `A::Ca`'s unqualified `friend void f(char);`.
    // Must NOT answer `Introduces` for `A::Ca`'s friend; refuses `-F:candidate`.
    {
        let u = parse(
            "struct T0 {}; typedef T0 U0;
             namespace Z { typedef char T0; }
             namespace A { void f(U0); struct Ca { friend /*f1*/ void f(char); }; }
             namespace B { struct Db { friend /*f2*/ void A::f(T0); }; }",
        );
        let t0 = u.decl("Z", "T0");
        let af = u
            .ast
            .members(u.ns("A"))
            .find(|&d| u.ast.decls.get(d).kind() == DeclKind::Function)
            .unwrap();
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("A")), t0)],
            remove: &[(NsRef::Real(u.ns("Z")), t0), (NsRef::Real(u.ns("A")), af)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        let f1 = u.friends()[0];
        assert_eq!(fv.binding(f1, None).unwrap_err().why, "-F:candidate");
        assert_friend_view_matches_move(&u, &cf, f1, None, &mut stats, &mut arms, &mut refusals);
    }

    assert!(stats.matched >= 6);
}

// =========================================================================
// Generated differential test + stage 1a coverage gate & refusal histogram
// =========================================================================

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() as usize) % n
    }

    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

struct FriendGen {
    r: Rng,
    k: u32,
}

impl FriendGen {
    fn ftok(&mut self) -> String {
        self.k += 1;
        format!("/*f{}*/", self.k)
    }

    fn dtok(&mut self) -> String {
        self.k += 1;
        format!("/*d{}*/", self.k)
    }

    #[allow(clippy::too_many_lines)]
    fn source(&mut self) -> String {
        self.k = 0;
        let mut s = String::from(
            "struct S0 {}; struct Base { typedef int Inner; }; struct Tag {};\n\
             struct T0 {}; typedef T0 U0; typedef Base AliasBase;\n\
             typedef double ElabArg;\n\
             template <class D> struct Facade { int unrelated; };\n\
             template <class D> struct FacadeTag { using Tag = int; };\n\
             template <class T> struct FacadeSpec { int unrelated; };\n\
             template <> struct FacadeSpec<int> { using Tag = int; };\n\
             template <class T> struct FacadeElab { int unrelated; };\n\
             template <class T> struct FacadeElab<T*> { struct Tag2 {}; };\n\
             typedef FacadeElab<int*>::Tag2 ElabT2;\n\
             template <class T> struct OpenBase : T {};\n\
             struct OuterB { struct InnerBase {}; };\n\
             namespace Pre {\n\
               void f(int);\n\
               void g(S0);\n\
               struct Frozen { friend /*f0*/ void f(int); friend /*f999*/ void Pre::g(S0); };\n\
             }\n\
             namespace D { void f(long); }\n",
        );

        let param_pool = ["int", "char", "S0", "const S0&", "Tag*", "long"];
        let mut a_items: Vec<String> = Vec::new();
        let mut b_items: Vec<String> = Vec::new();

        // Nested namespaces `Outer::Inner` with optional `Q'` name carriers
        // (`typedef char S0;` in `Outer` or `Inner`) and `void f(U0); void f(char);`
        // for R1 / R2d / multi-segment `as_if` coverage.
        {
            let mut inner = String::new();
            let p_in = *self.r.pick(&param_pool);
            let dt1 = self.dtok();
            let _ = write!(inner, "void {dt1} f({p_in}); void f(U0); void f(char); ");
            let p_m = *self.r.pick(&["int", "S0", "char"]);
            let dt2 = self.dtok();
            let _ = write!(inner, "void {dt2} m({p_m}); ");
            if self.r.below(4) == 0 {
                let dt3 = self.dtok();
                let _ = write!(inner, "typedef {dt3} char S0; ");
            }
            let mut outer_pre = String::new();
            if self.r.below(4) == 0 {
                let dt4 = self.dtok();
                let _ = write!(outer_pre, "typedef {dt4} char Tag; ");
            }
            let mut outer_post = String::new();
            if self.r.below(4) == 0 {
                let dt5 = self.dtok();
                let _ = write!(outer_post, "typedef {dt5} char S0; ");
            }
            let _ = writeln!(
                s,
                "namespace Outer {{ {outer_pre}namespace Inner {{ {inner}}} {outer_post}}}"
            );
        }

        // Source namespace `Z` holding `typedef char T0;` (R2d carrier) or
        // `typedef int* ElabArg;` (templated-base specialization rebind carrier).
        match self.r.below(3) {
            0 => {
                let dt = self.dtok();
                let _ = writeln!(s, "namespace Z {{ typedef {dt} char T0; }}");
            }
            1 => {
                let dt = self.dtok();
                let _ = writeln!(s, "namespace Z {{ typedef {dt} int* ElabArg; }}");
            }
            _ => {
                let dt = self.dtok();
                let _ = writeln!(s, "namespace Z {{ int {dt} z0; }}");
            }
        }

        // Functions in A (some matching friends, some different keys, plus `f(U0)`/`f(char)`).
        for _ in 0..=self.r.below(3) {
            let p = *self.r.pick(&param_pool);
            let name = *self.r.pick(&["f", "g", "k"]);
            let dt = self.dtok();
            a_items.push(format!("void {dt} {name}({p});"));
        }
        let a_has_u0 = self.r.below(2) == 0;
        if a_has_u0 {
            let dt = self.dtok();
            a_items.push(format!("void {dt} f(U0);"));
        }

        // Plain class in A with unqualified, qualified (including nested `Outer::Inner`),
        // `m` (matching B's inline namespace member for P2), and template friends.
        {
            let mut body = String::new();
            let p1 = *self.r.pick(&param_pool);
            let ft1 = self.ftok();
            let _ = write!(body, "friend {ft1} void f({p1}); ");
            if self.r.below(2) == 0 {
                let p2 = *self.r.pick(&param_pool);
                let ft2 = self.ftok();
                let _ = write!(body, "friend {ft2} void g({p2}); ");
            }
            if self.r.below(2) == 0 {
                let ft3 = self.ftok();
                let _ = write!(body, "friend {ft3} void Pre::f(int); ");
            }
            if self.r.below(3) == 0 {
                let ft4 = self.ftok();
                let p_m = *self.r.pick(&["int", "S0", "char"]);
                let _ = write!(body, "friend {ft4} void m({p_m}); ");
            }
            if self.r.below(3) == 0 {
                let ft5 = self.ftok();
                let _ = write!(body, "friend {ft5} void Outer::Inner::f(T0); ");
            }
            if self.r.below(2) == 0 {
                let ft6 = self.ftok();
                let _ = write!(body, "template <class U> friend {ft6} void ht(U); ");
            }
            let dt = self.dtok();
            a_items.push(format!("struct {dt} Ca {{ {body} }};"));
        }

        // Optional second class in A carrying a hidden friend (P1), templated
        // class (-C:K / -F:templated), K′ base carriers (+C:K-bases and all
        // four K′ refusals: -C:K-base-name, -C:K-base-open, -C:K-base-found,
        // -C:K-using), or a declaring elaborated-type-specifier with or without
        // a templated base whose specialization declares `Tag2`.
        let mut emit_elab_targets = false;
        match self.r.below(12) {
            0 => {
                let ft = self.ftok();
                let dt = self.dtok();
                a_items.push(format!("struct {dt} Cb : Base {{ friend {ft} void f(Cb*); }};"));
            }
            1 => {
                let ft = self.ftok();
                let dt = self.dtok();
                a_items.push(format!(
                    "struct {dt} Cr : Facade<Cr> {{ friend {ft} bool operator==(const Cr&, const Cr&); }};"
                ));
            }
            2 => {
                let ft = self.ftok();
                let dt = self.dtok();
                let p = *self.r.pick(&param_pool);
                a_items.push(format!("struct {dt} Ch {{ friend {ft} void k({p}); }};"));
            }
            3 => {
                let ft = self.ftok();
                let dt = self.dtok();
                a_items.push(format!(
                    "template <class T> struct {dt} Ct {{ friend {ft} void f(T); }};"
                ));
            }
            4 => {
                let ft = self.ftok();
                let dt = self.dtok();
                a_items.push(format!(
                    "struct {dt} Cbf : FacadeTag<Cbf> {{ friend {ft} void f(Tag); }};"
                ));
            }
            5 => {
                let ft = self.ftok();
                let dt = self.dtok();
                a_items.push(format!(
                    "struct {dt} Cbs : FacadeSpec<int> {{ friend {ft} void f(Tag); }};"
                ));
            }
            6 => {
                let ft = self.ftok();
                let dt = self.dtok();
                a_items.push(format!(
                    "struct {dt} Cbo : OpenBase<Base> {{ friend {ft} void f(S0); }};"
                ));
            }
            7 => {
                let ft = self.ftok();
                let dt = self.dtok();
                if self.r.below(2) == 0 {
                    a_items.push(format!(
                        "struct {dt} Cbn : AliasBase {{ friend {ft} void f(S0); }};"
                    ));
                } else {
                    a_items.push(format!(
                        "struct {dt} Cbn : OuterB::InnerBase {{ friend {ft} void f(S0); }};"
                    ));
                }
            }
            8 => {
                let ft = self.ftok();
                let dt = self.dtok();
                a_items.push(format!(
                    "struct {dt} Cbu : Base {{ using Base::Inner; friend {ft} void f(Inner); }};"
                ));
            }
            9 => {
                emit_elab_targets = true;
                if self.r.below(2) == 0 {
                    let dt = self.dtok();
                    a_items.push(format!("void {dt} f(ElabT2*);"));
                }
                let ft = self.ftok();
                let dt = self.dtok();
                a_items.push(format!(
                    "struct {dt} Cbe : FacadeElab<ElabArg> {{ friend {ft} void f(struct Tag2*); }};"
                ));
            }
            10 => {
                let ft = self.ftok();
                let dt = self.dtok();
                a_items.push(format!("struct {dt} Cne {{ friend {ft} void f(struct Tag2*); }};"));
            }
            _ => {
                let ft = self.ftok();
                let dt = self.dtok();
                a_items.push(format!(
                    "template <class T> struct {dt} Fk {{}}; template <> struct Fk<int> {{ friend {ft} void f(int); }};"
                ));
            }
        }

        // Optional typedef shadow in A (placed after A's functions/classes so P parses cleanly
        // while `A::S0` triggers R1/R1b under `as_if ::A`).
        if self.r.below(3) == 0 {
            let dt = self.dtok();
            a_items.push(format!("typedef {dt} char S0;"));
        }

        // B's items: functions, classes with friends (including `A::f(T0)` and `m`),
        // optional inline namespace (with `m` and optional `typedef char S0` for Q' inline
        // shadowing + P2 ambiguity when B also declares `m`), optional nested `Outer`
        // for qualifier rebinding, optional using-declaration, optional function template (P4).
        for _ in 0..=self.r.below(3) {
            let p = *self.r.pick(&param_pool);
            let name = *self.r.pick(&["f", "g", "k"]);
            let dt = self.dtok();
            b_items.push(format!("void {dt} {name}({p});"));
        }
        let b_m_param = *self.r.pick(&["int", "S0", "char"]);
        if self.r.below(3) == 0 {
            let dt = self.dtok();
            b_items.push(format!("void {dt} m({b_m_param});"));
        }
        {
            let p = *self.r.pick(&param_pool);
            let ft1 = self.ftok();
            let ft2 = self.ftok();
            let dt = self.dtok();
            let mut body = format!("friend {ft1} void f({p}); friend {ft2} void Pre::f(int); ");
            if a_has_u0 && self.r.below(2) == 0 {
                let ft3 = self.ftok();
                let _ = write!(body, "friend {ft3} void A::f(T0); ");
            }
            if self.r.below(2) == 0 {
                let ft4 = self.ftok();
                let _ = write!(body, "template <class U> friend {ft4} void ht(U); ");
            }
            b_items.push(format!("struct {dt} Db {{ {body} }};"));
        }
        if self.r.below(3) == 0 {
            let dt = self.dtok();
            let p_inl = if self.r.below(2) == 0 { b_m_param } else { *self.r.pick(&param_pool) };
            let extra = if self.r.below(4) == 0 { " typedef char S0;" } else { "" };
            b_items.push(format!("inline namespace {dt} Inl {{ void m({p_inl});{extra} }}"));
        }
        if self.r.below(5) == 0 {
            let dt = self.dtok();
            b_items.push(format!("namespace {dt} Outer {{ namespace Inner {{ void f(int); }} }}"));
        }
        if self.r.below(5) == 0 {
            let dt = self.dtok();
            b_items.push(format!("using {dt} D::f;"));
        }
        if self.r.below(5) == 0 {
            let dt = self.dtok();
            b_items.push(format!("template <class U> void {dt} g(U);"));
        }
        if emit_elab_targets {
            if self.r.below(2) == 0 {
                let dt = self.dtok();
                b_items.push(format!("typedef {dt} int* ElabArg;"));
            }
            if self.r.below(2) == 0 {
                let dt = self.dtok();
                b_items.push(format!("void {dt} f(ElabT2*);"));
            }
        } else if self.r.below(6) == 0 {
            let dt1 = self.dtok();
            let dt2 = self.dtok();
            b_items.push(format!("struct {dt1} Tag2 {{}}; void {dt2} f(Tag2*);"));
        }

        let _ = writeln!(s, "namespace A {{ {} }}", a_items.join(" "));
        let _ = writeln!(s, "namespace B {{ {} }}", b_items.join(" "));
        if self.r.below(2) == 0 {
            let ft = self.ftok();
            let dt = self.dtok();
            let p = *self.r.pick(&param_pool);
            let _ =
                writeln!(s, "namespace B {{ struct {dt} Db2 {{ friend {ft} void f({p}); }}; }}");
        }
        s
    }
}

fn run_generated_friend_differential(
    seed: u64,
    target: u32,
    as_if_per_unit: usize,
) -> (u32, u32, FriendHarnessStats, Tally, Tally) {
    let mut g = FriendGen { r: Rng(seed), k: 0 };
    let mut stats = FriendHarnessStats::default();
    let (mut arms, mut refusals) = (Tally::new(), Tally::new());
    let (mut cases, mut rejected) = (0u32, 0u32);

    while cases < target {
        let src = g.source();
        let u = parse_raw(&src, true);
        if !u.errors.is_empty() {
            rejected += 1;
            continue;
        }
        cases += 1;
        if src.contains("FacadeElab<ElabArg>") {
            stats.elab_base_gadget += 1;
        }
        let ns_a = u.ns("A");
        let ns_b = u.ns("B");
        let ns_z = u.ns("Z");
        let ns_oi = u.ns("Outer::Inner");
        let is_movable_top = |m: DeclId| {
            u.ast.decls.get(m).kind() != DeclKind::Namespace
                && u.ast
                    .decl_extent(m)
                    .and_then(|e| u.sm.span_text(e.full))
                    .is_some_and(|t| t.contains("/*d"))
        };
        let a_members: Vec<DeclId> = u.ast.members(ns_a).filter(|&m| is_movable_top(m)).collect();
        let z_members: Vec<DeclId> = u.ast.members(ns_z).filter(|&m| is_movable_top(m)).collect();
        if a_members.is_empty() {
            continue;
        }
        let mut add = Vec::new();
        let mut remove = Vec::new();
        for &m in &a_members {
            match g.r.below(4) {
                0..=1 => {
                    add.push((NsRef::Real(ns_b), m));
                    remove.push((NsRef::Real(ns_a), m));
                }
                2 => {
                    remove.push((NsRef::Real(ns_a), m));
                }
                _ => {}
            }
        }
        // Optionally move `Z::T0`, `Z::ElabArg`, or `Z::z0` into `A` or `Outer::Inner` to
        // exercise R2d-style `Q'` and templated-base specialization rebinds alongside `A -> B` moves.
        for &zm in &z_members {
            match g.r.below(4) {
                0 => {
                    add.push((NsRef::Real(ns_a), zm));
                    remove.push((NsRef::Real(ns_z), zm));
                }
                1 => {
                    add.push((NsRef::Real(ns_oi), zm));
                    remove.push((NsRef::Real(ns_z), zm));
                }
                _ => {}
            }
        }
        if add.is_empty() && remove.is_empty() {
            let m = a_members[g.r.below(a_members.len())];
            add.push((NsRef::Real(ns_b), m));
            remove.push((NsRef::Real(ns_a), m));
        }
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };

        let all_as_if: Vec<(bool, Vec<kiln_source::symbol::Symbol>)> = vec![
            u.as_if_syms(true, &["A"]),
            u.as_if_syms(true, &["B"]),
            u.as_if_syms(false, &["B"]),
            u.as_if_syms(true, &["Pre"]),
            u.as_if_syms(true, &["Outer", "Inner"]),
            u.as_if_syms(false, &["Outer", "Inner"]),
        ];
        let start = (cases as usize) % all_as_if.len();
        let take = as_if_per_unit.min(all_as_if.len());

        for fr in u.friends() {
            assert_friend_view_matches_move(
                &u,
                &cf,
                fr,
                None,
                &mut stats,
                &mut arms,
                &mut refusals,
            );
            for k in 0..take {
                let (glob, path) = &all_as_if[(start + k) % all_as_if.len()];
                assert_friend_view_matches_move(
                    &u,
                    &cf,
                    fr,
                    Some(AsIf { global: *glob, path }),
                    &mut stats,
                    &mut arms,
                    &mut refusals,
                );
            }
        }
    }

    (cases, rejected, stats, arms, refusals)
}

#[test]
fn friend_view_generated_moves_match_moved_program() {
    let target = 1_000u32;
    let need = 50u64;
    let (cases, rejected, stats, arms, refusals) =
        run_generated_friend_differential(0x4001_1A01, target, 2);

    println!("friend_view generated: {cases} units ({rejected} rejected); stats: {stats:?}");
    println!("  accept arms (matched): {}", show_tally(&arms));
    println!("  refusal histogram: {}", show_tally(&refusals));

    assert!(rejected * 4 < cases + rejected, "too many rejected sources: {rejected}/{cases}");
    assert!(
        stats.elab_base_gadget >= 50,
        "declaring-elaborated templated-base gadget under-covered: {}",
        stats.elab_base_gadget
    );
    for &arm in FRIEND_ARMS_1A {
        let hits = arms.get(arm).copied().unwrap_or(0);
        assert!(hits >= need, "stage 1a accept arm {arm} hit {hits} times (need {need})");
    }
    let k_bases_hits = arms.get("+C:K-bases").copied().unwrap_or(0);
    assert!(
        k_bases_hits >= 10,
        "stage 1b accept arm +C:K-bases hit {k_bases_hits} times (need 10)"
    );
    for &rule in &[
        "-A:E2",
        "-C:K-base-name",
        "-C:K-base-open",
        "-C:K-base-found",
        "-C:K-using",
        "-F:using",
        "-F:template-candidate",
        "-F:templated",
        "-F:q-name",
        "-F:inline-ambiguous",
    ] {
        assert!(refusals.contains_key(rule), "gated refusal {rule} never hit: {refusals:?}");
    }
    assert!(
        stats.qf_depends_bound > 0 && stats.qf_depends_unbound > 0,
        "QF Depends must observe both bound and unbound pastes: {stats:?}"
    );
}

#[test]
#[ignore = "eight-seed soak (>= 2,000 units per seed); run with --ignored --nocapture"]
fn friend_view_generated_soak_multi_seed() {
    let seeds = [
        0x4001_1A01u64,
        0xBEEF_4001,
        0x5EED_0042,
        0x4001_1B01,
        0xCAFE_4001,
        0x7AB1_E401,
        0x1095_A001,
        0x0DD5_1095,
    ];
    let target = 2_000u32;
    let mut total_cases = 0u32;
    let mut total_matched = 0u64;
    let mut total_elab_gadget = 0u32;
    for seed in seeds {
        let (cases, rejected, stats, arms, refusals) =
            run_generated_friend_differential(seed, target, 3);
        println!(
            "soak seed=0x{seed:08X}: {cases} units ({rejected} rejected); stats: {stats:?}\n  arms: {}\n  refusals: {}",
            show_tally(&arms),
            show_tally(&refusals)
        );
        assert!(rejected * 4 < cases + rejected, "seed 0x{seed:08X}: too many rejected");
        assert!(
            stats.elab_base_gadget >= 100,
            "seed 0x{seed:08X}: elab_base_gadget under-covered: {}",
            stats.elab_base_gadget
        );
        for &arm in FRIEND_ARMS_1A {
            assert!(
                arms.get(arm).copied().unwrap_or(0) >= 50,
                "seed 0x{seed:08X}: arm {arm} under-covered"
            );
        }
        assert!(
            arms.get("+C:K-bases").copied().unwrap_or(0) >= 50,
            "seed 0x{seed:08X}: arm +C:K-bases under-covered: {:?}",
            arms.get("+C:K-bases")
        );
        for &rule in &[
            "-A:E2",
            "-C:K-base-name",
            "-C:K-base-open",
            "-C:K-base-found",
            "-C:K-using",
            "-F:q-name",
        ] {
            assert!(refusals.contains_key(rule), "seed 0x{seed:08X}: {rule} missing");
        }
        total_cases += cases;
        total_matched += u64::from(stats.matched);
        total_elab_gadget += stats.elab_base_gadget;
    }
    println!(
        "soak TOTAL: {total_cases} units, {total_matched} matched pastes, {total_elab_gadget} elab_base_gadget units, 0 mismatches"
    );
}

#[test]
#[ignore = "WP-4086 three-fresh-seed soak (2,000 units per seed); run with --ignored --nocapture"]
fn friend_view_wp4086_fresh_seeds() {
    let seeds = [0x4086_0001u64, 0x4086_0002, 0x4086_0003];
    let target = 2_000u32;
    let mut total_cases = 0u32;
    let mut total_matched = 0u64;
    let mut total_e2 = 0u64;
    for seed in seeds {
        let (cases, rejected, stats, arms, refusals) =
            run_generated_friend_differential(seed, target, 3);
        let e2 = refusals.get("-A:E2").copied().unwrap_or(0);
        println!(
            "wp4086 seed=0x{seed:08X}: {cases} units ({rejected} rejected); stats: {stats:?}\n  arms: {}\n  refusals: {}\n  -A:E2={e2}",
            show_tally(&arms),
            show_tally(&refusals)
        );
        assert!(rejected * 4 < cases + rejected, "seed 0x{seed:08X}: too many rejected");
        total_cases += cases;
        total_matched += u64::from(stats.matched);
        total_e2 += e2;
    }
    println!(
        "wp4086 soak TOTAL: {total_cases} units, {total_matched} matched pastes, -A:E2={total_e2}, 0 mismatches"
    );
}

// =========================================================================
// NsCounterfactual::NONE self-check against Ast::friend_binding over corpus
// =========================================================================

fn collect_cpp_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_cpp_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("cpp") {
            out.push(path);
        }
    }
}

fn std_from_source(src: &str) -> Std {
    for line in src.lines().take(20) {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("//@ std:") {
            let tag = rest.trim();
            return match tag {
                "c++11" => Std::Cxx11,
                "c++14" => Std::Cxx14,
                "c++17" => Std::Cxx17,
                "c++23" => Std::Cxx23,
                "c++26" => Std::Cxx26,
                _ => Std::Cxx20,
            };
        }
    }
    Std::Cxx20
}

fn should_skip_corpus_file(src: &str) -> bool {
    for line in src.lines().take(30) {
        let l = line.trim();
        if l.starts_with("//@ expect: compile-fail")
            || l.starts_with("//@ flags:")
            || l.starts_with("//@ module")
            || l.starts_with("#include")
        {
            return true;
        }
    }
    src.contains("#include")
}

#[test]
#[allow(clippy::too_many_lines)]
fn friend_view_none_self_check_over_friend_corpus() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance");
    let dirs = ["class.friend", "temp.friend", "written_refs"];
    let mut files = Vec::new();
    for d in dirs {
        collect_cpp_files(&root.join(d), &mut files);
    }
    files.sort();
    assert!(!files.is_empty(), "expected conformance files under {}", root.display());

    let mut checked_files = 0usize;
    let mut checked_friends = 0usize;
    let mut answered = 0usize;
    let mut refusals: Tally = Tally::new();

    for path in &files {
        let Ok(src) = std::fs::read_to_string(path) else { continue };
        if should_skip_corpus_file(&src) {
            continue;
        }
        let u = parse_with_std(&src, std_from_source(&src));
        if !u.errors.is_empty() {
            continue;
        }
        let friends = u.friends();
        if friends.is_empty() {
            continue;
        }
        checked_files += 1;
        let fv = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
        for fr in friends {
            checked_friends += 1;
            let fb = u.ast.friend_binding(fr);
            match fv.binding(fr, None) {
                Ok(ans) => {
                    answered += 1;
                    match ans {
                        FriendAnswer::Bound {
                            rule,
                            entity,
                            specialization,
                            declared_before,
                            ns,
                        } => {
                            assert_eq!(rule, fb.rule, "{}: rule mismatch", path.display());
                            let bound = fb.bound.unwrap_or_else(|| {
                                panic!(
                                    "{}: Bound answered when friend_binding.bound=None",
                                    path.display()
                                )
                            });
                            assert_eq!(
                                u.ast.spec_info(bound).is_some(),
                                specialization,
                                "{}: specialization mismatch",
                                path.display()
                            );
                            let bound_base = match u.ast.spec_info(bound) {
                                Some((_, s)) => u.ast.first(s.template),
                                None => u.ast.first(bound),
                            };
                            assert_eq!(
                                u.ast.first(entity),
                                bound_base,
                                "{}: entity chain mismatch",
                                path.display()
                            );
                            if declared_before == BeforeFriend::Yes {
                                assert!(
                                    !fb.introduces,
                                    "{}: declared_before=Yes when introduces=true",
                                    path.display()
                                );
                            }
                            assert_eq!(
                                ns,
                                NsRef::Real(enclosing_ns(&u.ast, entity)),
                                "{}: ns mismatch",
                                path.display()
                            );
                        }
                        FriendAnswer::Introduces { rule, ns } => {
                            assert_eq!(rule, fb.rule, "{}: rule mismatch", path.display());
                            assert!(
                                fb.introduces,
                                "{}: Introduces when introduces=false",
                                path.display()
                            );
                            let bound = fb.bound.expect("introduces has bound decl");
                            let own_target = match u.ast.decls.friend_target(fr) {
                                FriendTarget::Decl(d) => Some(d),
                                FriendTarget::Type { .. } => None,
                            };
                            let others: Vec<DeclId> = u
                                .ast
                                .redecls_of(u.ast.first(bound))
                                .filter(|&r| Some(r) != own_target)
                                .collect();
                            assert!(
                                others.is_empty(),
                                "{}: Introduces but chain has other decls {others:?}",
                                path.display()
                            );
                            assert_eq!(
                                ns,
                                NsRef::Real(enclosing_ns(&u.ast, bound)),
                                "{}: ns mismatch",
                                path.display()
                            );
                        }
                        FriendAnswer::NotFound => {
                            assert!(
                                fb.bound.is_none(),
                                "{}: NotFound when bound={:?}",
                                path.display(),
                                fb.bound
                            );
                        }
                        FriendAnswer::Found { .. } | FriendAnswer::Ambiguous(_) => {
                            unreachable!("stage 1a does not return Found/Ambiguous");
                        }
                    }
                }
                Err(r) => {
                    *refusals.entry(r.why).or_default() += 1;
                }
            }
        }
    }

    println!(
        "corpus self-check: {checked_files} files, {checked_friends} friends, {answered} answered, refusals: {}",
        show_tally(&refusals)
    );
    assert!(checked_files >= 50, "too few corpus files checked: {checked_files}");
    assert!(answered >= 50, "too few corpus friends answered: {answered}");
}

// =========================================================================
// Scaling test (design §5): 2,000 friends x 2 queries vs 500 must be ~4x
// =========================================================================

fn measure_friend_steps(n: usize) -> u64 {
    let mut src = String::from("namespace A { void f(int); ");
    for i in 0..n {
        let _ = write!(src, "struct C{i} {{ friend void f(C{i}*); }}; ");
    }
    src.push_str("}\nnamespace B { void f(int); }\n");
    let u = parse(&src);
    let c0 = u.decl("A", "C0");
    let cf = NsCounterfactual {
        add: &[(NsRef::Real(u.ns("B")), c0)],
        remove: &[(NsRef::Real(u.ns("A")), c0)],
        ..Default::default()
    };
    let fv = FriendView::new(&u.ast, &cf).unwrap();
    let (g, p) = u.as_if_syms(true, &["B"]);
    let as_if = Some(AsIf { global: g, path: &p });
    let friends = u.friends();
    assert_eq!(friends.len(), n);

    let _ = view_steps();
    for &fr in &friends {
        let _ = fv.binding(fr, None).unwrap();
        let _ = fv.binding(fr, as_if).unwrap();
    }
    view_steps()
}

#[test]
fn friend_view_cost_is_linear() {
    let s500 = measure_friend_steps(500);
    let s2000 = measure_friend_steps(2000);
    let ratio_x100 = s2000 * 100 / s500.max(1);
    println!(
        "friend_view scaling: 500 -> {s500} steps, 2000 -> {s2000} steps (ratio {}.{:02}x)",
        ratio_x100 / 100,
        ratio_x100 % 100
    );
    assert!(
        s2000 * 10 <= s500.max(1) * 55,
        "friend_view scaling appears superlinear: 500={s500}, 2000={s2000}"
    );
}

struct HiddenOpEqFixture {
    u: Unit,
    c0: DeclId,
    ns_a: DeclId,
    ns_b: DeclId,
    friends: Vec<DeclId>,
}

impl HiddenOpEqFixture {
    fn new(n: usize) -> Self {
        let mut src = String::from("namespace A { void f(int); ");
        for i in 0..n {
            let _ = write!(
                src,
                "struct C{i} {{ friend bool operator==(const C{i}&, const C{i}&); }}; "
            );
        }
        src.push_str("}\nnamespace B { void f(int); }\n");
        let u = parse(&src);
        let c0 = u.decl("A", "C0");
        let ns_a = u.ns("A");
        let ns_b = u.ns("B");
        let friends = u.friends();
        assert_eq!(friends.len(), n);
        Self { u, c0, ns_a, ns_b, friends }
    }

    fn run_once(&self) -> (u128, u64) {
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(self.ns_b), self.c0)],
            remove: &[(NsRef::Real(self.ns_a), self.c0)],
            ..Default::default()
        };
        let fv = FriendView::new(&self.u.ast, &cf).unwrap();
        let _ = view_steps();
        let t = std::time::Instant::now();
        for &fr in &self.friends {
            let ans = fv.binding(fr, None).unwrap();
            assert!(matches!(ans, FriendAnswer::Introduces { .. }));
        }
        (t.elapsed().as_micros(), view_steps())
    }
}

/// N hidden `friend bool operator==(const Ci&, const Ci&)` declarations sharing
/// the same operator name in one namespace must scale linearly in N: `StandingIndex`
/// is built once per `(namespace, name, friends)` and indexed by canonical
/// parameter-type-list rather than scanning all N hidden friends per query.
///
/// Main gate: deterministic `kiln_ast::ns_lookup::view_steps` across four sizes
/// (1000, 2000, 4000, 8000). Secondary wall-clock guard (catches uncounted
/// quadratic scans without flaking on transient host spikes): min-of-3
/// interleaved repeats per size, checking `min_wall(8000) <= 8 * min_wall(2000)`.
#[test]
fn friend_view_hidden_operator_eq_scaling() {
    let sizes = [1000usize, 2000, 4000, 8000];
    let fixtures: Vec<HiddenOpEqFixture> =
        sizes.iter().map(|&n| HiddenOpEqFixture::new(n)).collect();
    let mut min_wall = [u128::MAX; 4];
    let mut steps_by_size = [0u64; 4];

    for round in 0..3 {
        let order: [usize; 4] = if round % 2 == 0 { [0, 1, 2, 3] } else { [3, 2, 1, 0] };
        for idx in order {
            let (wall_us, steps) = fixtures[idx].run_once();
            if round == 0 {
                assert!(
                    steps >= sizes[idx] as u64,
                    "hidden operator== view_steps counter unexpectedly low for n={}: {steps}",
                    sizes[idx]
                );
                steps_by_size[idx] = steps;
            } else {
                assert_eq!(
                    steps, steps_by_size[idx],
                    "hidden operator== view_steps not deterministic for n={}",
                    sizes[idx]
                );
            }
            min_wall[idx] = min_wall[idx].min(wall_us);
        }
    }

    for i in 0..sizes.len() {
        let n = sizes[i];
        let wall_us = min_wall[i];
        let steps = steps_by_size[i];
        if i == 0 {
            println!("hidden operator== scaling (min of 3): {n} -> {wall_us}us / {steps} steps");
        } else {
            let (prev_n, prev_wall, prev_steps) =
                (sizes[i - 1], min_wall[i - 1], steps_by_size[i - 1]);
            let step_ratio_x100 = steps * 100 / prev_steps.max(1);
            let wall_ratio_x100 = wall_us * 100 / prev_wall.max(1);
            println!(
                "hidden operator== scaling (min of 3): {n} -> {wall_us}us / {steps} steps (vs {prev_n}: wall {}.{:02}x, steps {}.{:02}x)",
                wall_ratio_x100 / 100,
                wall_ratio_x100 % 100,
                step_ratio_x100 / 100,
                step_ratio_x100 % 100,
            );
            // Each 2x size step must stay well below quadratic (4.00x).
            assert!(
                steps * 10 <= prev_steps.max(1) * 25,
                "hidden operator== view_steps scaling appears superlinear across {prev_n}->{n}: {prev_n}={prev_steps}, {n}={steps}"
            );
        }
    }
    let s1000 = steps_by_size[0];
    let s2000 = steps_by_size[1];
    let s8000 = steps_by_size[3];
    // 4x input (2000 -> 8000): linear is ~4.00x, quadratic is ~16.00x.
    assert!(
        s8000 * 10 <= s2000.max(1) * 50,
        "hidden operator== view_steps scaling appears superlinear (4x input): 2000={s2000}, 8000={s8000}"
    );
    // 8x input (1000 -> 8000): linear is ~8.00x, quadratic is ~64.00x.
    assert!(
        s8000 * 10 <= s1000.max(1) * 95,
        "hidden operator== view_steps scaling appears superlinear (8x input): 1000={s1000}, 8000={s8000}"
    );
    // Load-robust wall-clock guard (min of 3 interleaved repeats): guards against
    // uncounted quadratic scans (4x input -> ~16x wall) without flaking on transient spikes.
    let w2000 = min_wall[1];
    let w8000 = min_wall[3];
    assert!(
        w8000 <= w2000.max(1) * 8,
        "hidden operator== min-of-3 wall-clock scaling appears quadratic: 2000={w2000}us, 8000={w8000}us"
    );
}

fn measure_crtp_op_eq(n: usize) -> u64 {
    let mut src = String::from(
        "template <class D> struct Facade { int unrelated; };\nnamespace A { void f(int); ",
    );
    for i in 0..n {
        let _ = write!(
            src,
            "struct C{i} : Facade<C{i}> {{ friend bool operator==(const C{i}&, const C{i}&); }}; "
        );
    }
    src.push_str("}\nnamespace B { void f(int); }\n");
    let u = parse(&src);
    let c0 = u.decl("A", "C0");
    let cf = NsCounterfactual {
        add: &[(NsRef::Real(u.ns("B")), c0)],
        remove: &[(NsRef::Real(u.ns("A")), c0)],
        ..Default::default()
    };
    let fv = FriendView::new(&u.ast, &cf).unwrap();
    let friends = u.friends();
    assert_eq!(friends.len(), n);

    let _ = view_steps();
    for &fr in &friends {
        let ans = fv.binding(fr, None).unwrap();
        assert!(matches!(ans, FriendAnswer::Introduces { .. }));
    }
    view_steps()
}

#[test]
fn friend_view_crtp_k_bases_scaling_is_linear() {
    let s500 = measure_crtp_op_eq(500);
    let s2000 = measure_crtp_op_eq(2000);
    let ratio_x100 = s2000 * 100 / s500.max(1);
    println!(
        "CRTP +C:K-bases scaling: 500 -> {s500} steps, 2000 -> {s2000} steps (ratio {}.{:02}x)",
        ratio_x100 / 100,
        ratio_x100 % 100
    );
    assert!(
        s2000 * 10 <= s500.max(1) * 55,
        "CRTP +C:K-bases scaling appears superlinear: 500={s500}, 2000={s2000}"
    );
}

// =========================================================================
// WP-4131: PP2 (macro state) & PP3 (position builtins) probes + clang 19
// AST differential + stationary __LINE__ shift + __BASE_FILE__/#x + header
// unit import + fresh-seed macro-redefinition soak
// =========================================================================

type ClangFnRow = (String, Option<String>, String, String);

/// Parses `src` with `clang++-19 -Xclang -ast-dump` and returns the
/// `(friend_decl_ptr, prev_ptr, fn_name, fn_type)` for the first `FriendDecl`'s
/// `FunctionDecl` together with all namespace-level `FunctionDecl` `(ptr, prev, name, type)` rows.
fn clang19_friend_and_ns_fns(src: &str) -> (Option<ClangFnRow>, Vec<ClangFnRow>) {
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let mut child = Command::new("clang++-19")
        .args([
            "-x",
            "c++",
            "-std=c++20",
            "-fsyntax-only",
            "-Xclang",
            "-ast-dump",
            "-fno-color-diagnostics",
            "-Wno-everything",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run clang++-19");
    child.stdin.as_mut().unwrap().write_all(src.as_bytes()).expect("write stdin");
    let out = child.wait_with_output().expect("wait clang++-19");
    assert!(
        out.status.success(),
        "clang++-19 failed on:\n{src}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let dump = String::from_utf8_lossy(&out.stdout);
    let parse_fn_line = |line: &str| -> Option<(String, Option<String>, String, String)> {
        let after = line.split_once("FunctionDecl ")?.1;
        let ptr = after.split_whitespace().next()?.to_owned();
        let prev = after
            .split_once(" prev ")
            .and_then(|(_, rest)| rest.split_whitespace().next())
            .map(ToOwned::to_owned);
        let q1 = after.find('\'')?;
        let q2 = after[q1 + 1..].find('\'')? + q1 + 1;
        let sig = after[q1 + 1..q2].to_owned();
        let name = after[..q1].split_whitespace().last()?.to_owned();
        Some((ptr, prev, name, sig))
    };
    let mut friend_fn = None;
    let mut ns_fns = Vec::new();
    let mut expect_friend_fn = false;
    for line in dump.lines() {
        if line.contains("FriendDecl ") {
            expect_friend_fn = true;
            continue;
        }
        if expect_friend_fn && line.contains("FunctionDecl ") {
            if friend_fn.is_none() {
                friend_fn = parse_fn_line(line);
            }
            expect_friend_fn = false;
            continue;
        }
        if line.contains("FunctionDecl ")
            && !line.contains(" implicit ")
            && !line.contains(" friend ")
            && let Some(row) = parse_fn_line(line)
        {
            ns_fns.push(row);
        }
    }
    (friend_fn, ns_fns)
}

/// Checks whether clang 19's AST links the friend `FunctionDecl` to an ordinary
/// namespace `FunctionDecl` (either friend redeclares `ns_fn` via `prev`, or `ns_fn`
/// redeclares friend via `prev`), and returns the friend's `(name, type)`.
fn clang19_friend_binds_existing(src: &str) -> (bool, String, String) {
    let (friend_fn, ns_fns) = clang19_friend_and_ns_fns(src);
    let (fptr, fprev, fname, fsig) =
        friend_fn.unwrap_or_else(|| panic!("no FriendDecl FunctionDecl in clang 19 AST:\n{src}"));
    let binds_existing = fprev.as_deref().is_some_and(|p| ns_fns.iter().any(|n| n.0 == p))
        || ns_fns.iter().any(|n| n.1.as_deref() == Some(fptr.as_str()));
    (binds_existing, fname, fsig)
}

fn parse_with_header_units(src: &str, headers: &[(&str, &str)]) -> Unit {
    let i = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions {
        std: Std::Cxx20,
        written_refs: true,
        decl_extents: true,
        ..ParseOptions::default()
    };
    let mut ppo = kiln_pp::PpOptions::new(opts.std);
    ppo.parser_pragmas = true;
    ppo.modules = Some(kiln_pp::ModuleOptions::default());
    let mut resolver = kiln_pp::MemoryResolver::new();
    for &(name, text) in headers {
        resolver = resolver.with_header(name, text);
    }
    let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &i, ppo);
    pp.set_include_resolver(Box::new(resolver));
    pp.enter_main_file(file);
    let target = Target::for_arch(Arch::X86_64);
    let (tu, _) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&i),
        &engine,
        target,
        &opts,
        kiln_parse::ConstexprLimits::default(),
    );
    let errors: Vec<(Option<usize>, String)> = sink
        .take()
        .iter()
        .filter(|d| d.level == Level::Error)
        .map(|d| (sm.offset_of(d.span.lo).map(|(_, o)| o as usize), d.message.clone()))
        .collect();
    assert!(errors.is_empty(), "unexpected errors in module unit:\n{src}\n{errors:?}");
    drop(engine);
    Unit { ast: tu.ast, i, sm, src: src.to_owned(), errors }
}

fn assert_all_four_views_refuse(
    u: &Unit,
    dest_name: &str,
    dest: DeclId,
    cf: &NsCounterfactual<'_>,
    expected_err: NsViewError,
    expected_rule: &str,
    label: &str,
) {
    view_tally();
    assert_eq!(FriendView::new(&u.ast, cf).unwrap_err(), expected_err, "{label}: FriendView::new");
    let tally = view_tally();
    assert!(
        tally.iter().any(|&(r, _)| r == expected_rule),
        "{label}: missing {expected_rule} tally: {tally:?}"
    );
    assert_eq!(
        lookup_in_namespace(&u.ast, NsRef::Real(dest), u.id("D"), cf),
        Err(expected_err),
        "{label}: lookup_in_namespace"
    );
    assert_eq!(
        resolve_ns_path(&u.ast, cf, NsRef::Real(u.ast.tu), &[u.i.intern(dest_name)]),
        Err(expected_err),
        "{label}: resolve_ns_path"
    );
    assert_eq!(ns_closure(&u.ast, NsRef::Real(dest), cf), Err(expected_err), "{label}: ns_closure");
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp_4131_macro_state_and_dynamic_builtin_probes_with_clang19_differential() {
    // 1. Exact WP-4131 repro: move A::D into B where T changed from int to long.
    //    All four views must refuse with MacroStateDiffers(T), while both clang 19
    //    and kiln's reparse of P' bind existing B::f(long).
    {
        let src = "\
#define T int
namespace A { struct D { friend void f(T); }; }
#undef T
#define T long
namespace B { void f(long); }
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let a = u.ns("A");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(a), d)],
            ..Default::default()
        };

        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::MacroStateDiffers(u.i.intern("T")),
            "-layout:macro-state",
            "wp_4131_repro",
        );

        // Differential verification on P' (both start and end paste in B):
        // both clang 19 AST and kiln's reparse bind existing B::f(long).
        let fr = u.friends()[0];
        let sources = moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'");
        for p_prime in &sources {
            let (clang_bound, fname, fsig) = clang19_friend_binds_existing(p_prime);
            assert!(clang_bound, "clang 19 should bind existing B::f(long) in:\n{p_prime}");
            assert_eq!((fname.as_str(), fsig.as_str()), ("f", "void (long)"));

            let moved = parse(p_prime);
            let m_fr = moved.friends()[0];
            let fb = moved.ast.friend_binding(m_fr);
            let bound = fb.bound.expect("friend binds entity");
            assert_eq!(
                moved.ast.first(bound),
                moved.ast.first(moved.decl("B", "f")),
                "kiln reparse should bind existing B::f(long) in:\n{p_prime}"
            );
            assert_eq!(moved.ast.redecls_of(moved.ast.first(bound)).count(), 2);
        }
    }

    // 2. Comprehensive PP2 negative probes (every one MUST refuse with MacroStateDiffers).
    let pp2_refuse_cases: &[(&str, &str, &str)] = &[
        (
            "object_like_undef",
            "T",
            "#define T int\nnamespace A { struct D { friend void f(T); }; }\n#undef T\nnamespace B { void f(int); }\n",
        ),
        (
            "unexpanded_ident_becomes_macro_at_paste",
            "f",
            "namespace A { struct D { friend void f(int); }; }\n#define f g\nnamespace B { void g(int); }\n",
        ),
        (
            "keyword_becomes_macro_at_paste",
            "int",
            "namespace A { struct D { friend void f(int); }; }\n#define int long\nnamespace B { void f(long); }\n",
        ),
        (
            "unexpanded_ident_was_macro_at_early_opening",
            "f",
            "#define f g\nnamespace B { void g(int); }\n#undef f\nnamespace A { struct D { friend void f(int); }; }\nnamespace B {}\n",
        ),
        (
            "fn_like_arity_change",
            "F",
            "#define F(x) x\nnamespace A { struct D { friend void f(F(int)); }; }\n#undef F\n#define F(x, y) x\nnamespace B { void f(int); }\n",
        ),
        (
            "fn_like_variadic_change",
            "F",
            "#define F(x) x\nnamespace A { struct D { friend void f(F(int)); }; }\n#undef F\n#define F(x, ...) x\nnamespace B { void f(int); }\n",
        ),
        (
            "fn_like_body_change",
            "F",
            "#define F(x) int\nnamespace A { struct D { friend void f(F(0)); }; }\n#undef F\n#define F(x) long\nnamespace B { void f(long); }\n",
        ),
        (
            "fn_like_unused_becomes_object_like",
            "T",
            "#define T(x) x\nnamespace A { struct T {}; struct D { friend void f(T); }; }\n#undef T\n#define T long\nnamespace B { void f(long); }\n",
        ),
        (
            "nested_macro_inner_redefined",
            "INNER",
            "#define INNER int\n#define OUTER(n) friend void n(INNER);\nnamespace A { struct D { OUTER(f) }; }\n#undef INNER\n#define INNER long\nnamespace B { void f(long); }\n",
        ),
        (
            "unexpanded_ident_inside_macro_body_becomes_macro",
            "f",
            "#define DECL friend void f(int);\nnamespace A { struct D { DECL }; }\n#define f g\nnamespace B { void g(int); }\n",
        ),
        (
            "trivial_single_token_macro_result_becomes_macro",
            "int",
            "#define T int\nnamespace A { struct D { friend void f(T); }; }\n#define int long\nnamespace B { void f(long); }\n",
        ),
        (
            "token_pasted_ident_becomes_macro",
            "f1",
            "#define CAT(a, b) a##b\nnamespace A { struct D { friend void CAT(f, 1)(int); }; }\n#define f1 g1\nnamespace B { void g1(int); }\n",
        ),
        (
            "macro_in_default_arg",
            "DEF",
            "#define DEF 1\nnamespace A { struct D { friend void f(int = DEF) {} }; }\n#undef DEF\n#define DEF 2\nnamespace B { void g(); }\n",
        ),
        (
            "macro_in_noexcept",
            "NOEX",
            "#define NOEX true\nnamespace A { struct D { friend void f(int) noexcept(NOEX); }; }\n#undef NOEX\n#define NOEX false\nnamespace B { void f(int) noexcept(false); }\n",
        ),
        (
            "empty_macro_becomes_nonempty",
            "E",
            "#define E\nnamespace A { struct D { friend void f(E int); }; }\n#undef E\n#define E long\nnamespace B { void f(long int); }\n",
        ),
        (
            "pragma_push_pop_wraps_dest_with_different_def",
            "T",
            "#define T int\nnamespace A { struct D { friend void f(T); }; }\n#pragma push_macro(\"T\")\n#undef T\n#define T long\nnamespace B { void f(long); }\n#pragma pop_macro(\"T\")\n",
        ),
        (
            "pragma_pop_restores_undef_before_dest",
            "T",
            "#pragma push_macro(\"T\")\n#define T int\nnamespace A { struct D { friend void f(T); }; }\n#pragma pop_macro(\"T\")\nnamespace B { void f(int); }\n",
        ),
        (
            "pragma_push_pop_inside_dest_opening",
            "T",
            "#define T int\nnamespace A { struct D { friend void f(T); }; }\nnamespace B {\nvoid f(int);\n#pragma push_macro(\"T\")\n#undef T\n#define T long\nvoid f(long);\n#pragma pop_macro(\"T\")\n}\n",
        ),
        (
            "underscore_pragma_pop_macro_before_dest",
            "T",
            "#define T long\n#pragma push_macro(\"T\")\n#undef T\n#define T int\nnamespace A { struct D { friend void f(T); }; }\n_Pragma(\"pop_macro(\\\"T\\\")\")\nnamespace B { void f(long); }\n",
        ),
    ];
    for &(label, sym, src) in pp2_refuse_cases {
        let u = parse(src);
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        view_tally();
        assert_eq!(
            FriendView::new(&u.ast, &cf).unwrap_err(),
            NsViewError::MacroStateDiffers(u.i.intern(sym)),
            "PP2 case {label} should refuse with MacroStateDiffers({sym})"
        );
        let tally = view_tally();
        assert!(
            tally.iter().any(|&(r, _)| r == "-layout:macro-state"),
            "PP2 case {label} missing -layout:macro-state tally: {tally:?}"
        );
    }

    // 3. PP2 positive controls (MUST still answer, and match both kiln reparse and clang 19!).
    let pp2_accept_cases: &[(&str, &str)] = &[
        (
            "identical_object_redef",
            "#define T int\nnamespace A { struct D { friend void f(T); }; }\n#undef T\n#define T int\nnamespace B { void f(int); }\n",
        ),
        (
            "identical_object_redef_leading_space",
            "#define T   int\nnamespace A { struct D { friend void f(T); }; }\n#undef T\n#define T int\nnamespace B { void f(int); }\n",
        ),
        (
            "identical_fn_like_redef",
            "#define F(x) x\nnamespace A { struct D { friend void f(F(int)); }; }\n#undef F\n#define F(x) x\nnamespace B { void f(int); }\n",
        ),
        (
            "pragma_push_pop_restores_same_before_dest",
            "#define T int\nnamespace A { struct D { friend void f(T); }; }\n#pragma push_macro(\"T\")\n#undef T\n#define T long\n#pragma pop_macro(\"T\")\nnamespace B { void f(int); }\n",
        ),
        (
            "macro_changed_only_after_dest_closes",
            "#define T int\nnamespace A { struct D { friend void f(T); }; }\nnamespace B { void f(int); }\n#undef T\n#define T long\n",
        ),
        (
            "unrelated_macro_changes_between_a_and_b",
            "#define UNRELATED 1\n#define T int\nnamespace A { struct D { friend void f(T); }; }\n#undef UNRELATED\n#define UNRELATED 2\nnamespace B { void f(int); }\n",
        ),
    ];
    for &(label, src) in pp2_accept_cases {
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf)
            .unwrap_or_else(|e| panic!("PP2 positive control {label} refused unexpectedly: {e}"));
        let fr = u.friends()[0];
        let ans = fv
            .binding(fr, None)
            .unwrap_or_else(|e| panic!("PP2 positive control {label} binding refused: {e}"));
        assert!(
            matches!(ans, FriendAnswer::Bound { ns, .. } if ns == NsRef::Real(b)),
            "PP2 positive control {label} expected Bound in B, got {ans:?}"
        );
        // Verify against both kiln reparse and clang 19 AST of P'.
        let sources = moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'");
        for p_prime in &sources {
            let (clang_bound, fname, fsig) = clang19_friend_binds_existing(p_prime);
            assert!(clang_bound, "clang 19 mismatch on {label}:\n{p_prime}");
            assert_eq!((fname.as_str(), fsig.as_str()), ("f", "void (int)"), "{label}");

            let m = parse(p_prime);
            let m_fr = m.friends()[0];
            let bound = m.ast.friend_binding(m_fr).bound.expect("bound in P'");
            assert_eq!(
                m.ast.first(bound),
                m.ast.first(m.decl("B", "f")),
                "kiln reparse mismatch on {label}"
            );
            assert_eq!(m.ast.redecls_of(m.ast.first(bound)).count(), 2, "{label}");
        }
    }

    // 4. PP3 position builtin probes (__LINE__, __COUNTER__, indirect, __FILE__, __FILE_NAME__).
    let pp3_cases: &[(&str, &str)] = &[
        (
            "direct_line",
            "namespace A { struct D { friend void f(int (*)[__LINE__]); }; }\nnamespace B { void f(int (*)[1]); }\n",
        ),
        (
            "direct_counter",
            "namespace A { struct D { friend void f(int (*)[__COUNTER__ + 1]); }; }\nnamespace B { void f(int (*)[1]); }\n",
        ),
        (
            "indirect_counter_in_macro",
            "#define CNT (__COUNTER__ + 1)\nnamespace A { struct D { friend void f(int (*)[CNT]); }; }\nnamespace B { void f(int (*)[1]); }\n",
        ),
        (
            "indirect_line_in_macro",
            "#define LN __LINE__\nnamespace A { struct D { friend void f(int (*)[LN]); }; }\nnamespace B { void f(int (*)[1]); }\n",
        ),
        (
            "direct_file",
            "namespace A { struct D { static constexpr const char* p = __FILE__; friend void f(int); }; }\nnamespace B { void f(int); }\n",
        ),
        (
            "direct_file_name",
            "namespace A { struct D { static constexpr const char* p = __FILE_NAME__; friend void f(int); }; }\nnamespace B { void f(int); }\n",
        ),
    ];
    for &(label, src) in pp3_cases {
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            label,
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp_4131_p18_line_stationary_dest_and_p19_line_stationary_paste() {
    // p18_line_stationary_dest: cutting a multi-line decl in A (above B) shifts
    // B's stationary `void f(char (*)[__LINE__]);` so its signature changes in P'.
    {
        let src = "\
namespace A {
struct D {
    friend void f(char (*)[6]);
};
}
namespace B { void f(char (*)[__LINE__]); }
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let a = u.ns("A");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(a), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "p18_line_stationary_dest",
        );
        // Pure removal without add also shifts B's stationary __LINE__.
        let cut_only = NsCounterfactual { remove: &[(NsRef::Real(a), d)], ..Default::default() };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cut_only,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "p18_line_stationary_dest_cut_only",
        );
        // Differential against clang++-19: in P', B::f shifts off line 6, so the
        // friend introduces a new function instead of binding B::f.
        let fr = u.friends()[0];
        let sources = moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'");
        let (clang_bound, fname, fsig) = clang19_friend_binds_existing(&sources[0]);
        assert!(!clang_bound, "clang 19 should NOT bind shifted B::f in:\n{}", sources[0]);
        assert_eq!((fname.as_str(), fsig.as_str()), ("f", "void (char (*)[6])"));
    }

    // p19_line_stationary_paste: pasting a multi-line decl into B (above B's
    // existing `void f(char (*)[__LINE__]);`) shifts B::f's line number in P'.
    {
        let src = "\
namespace B {
void f(char (*)[__LINE__]);
}
namespace A {
struct D {
    friend void f(char (*)[2]);
};
}
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let a = u.ns("A");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(a), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "p19_line_stationary_paste",
        );
        // Differential against clang++-19 on start-of-B paste P': B::f shifts from
        // line 2 to line 5, so the friend introduces instead of binding B::f.
        let fr = u.friends()[0];
        let sources = moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'");
        let (clang_bound, fname, fsig) = clang19_friend_binds_existing(&sources[0]);
        assert!(!clang_bound, "clang 19 should NOT bind shifted B::f in:\n{}", sources[0]);
        assert_eq!((fname.as_str(), fsig.as_str()), ("f", "void (char (*)[2])"));
    }

    // Multiple openings of B: a paste into B's first opening shifts stationary __LINE__
    // in B's second opening, even when A comes after both openings.
    {
        let src = "\
namespace B { int early; }
namespace B { void f(char (*)[__LINE__]); }
namespace A {
struct D {
    friend void f(char (*)[2]);
};
}
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "p19_line_stationary_multi_opening",
        );
    }

    // Positive control: stationary __LINE__ strictly BEFORE both cut and paste does
    // NOT shift and MUST NOT over-refuse.
    {
        let src = "\
namespace B { void f(char (*)[__LINE__]); }
namespace A {
struct D {
    friend void f(char (*)[1]);
};
}
namespace C { void f(char (*)[1]); }
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let c = u.ns("C");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(c), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).expect("stationary __LINE__ before edit must answer");
        let fr = u.friends()[0];
        let ans = fv.binding(fr, None).expect("binding should succeed");
        assert!(matches!(ans, FriendAnswer::Bound { ns, .. } if ns == NsRef::Real(c)));
        let sources = moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'");
        for p_prime in &sources {
            let (clang_bound, fname, fsig) = clang19_friend_binds_existing(p_prime);
            assert!(clang_bound, "clang 19 mismatch:\n{p_prime}");
            assert_eq!((fname.as_str(), fsig.as_str()), ("f", "void (char (*)[1])"));
        }
    }
}

#[test]
fn wp_4131_p17_base_file_and_p25_stringize_operand_accepted() {
    // p17: __BASE_FILE__ is a TU-wide constant and never changes on move.
    {
        let src = "\
namespace A { struct D { static constexpr const char* base = __BASE_FILE__; friend void f(int); }; }
namespace B { void f(int); }
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).expect("p17 __BASE_FILE__ must not over-refuse");
        let fr = u.friends()[0];
        let ans = fv.binding(fr, None).expect("p17 binding");
        assert!(matches!(ans, FriendAnswer::Bound { ns, .. } if ns == NsRef::Real(b)));
        let sources = moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'");
        for p_prime in &sources {
            let (clang_bound, fname, fsig) = clang19_friend_binds_existing(p_prime);
            assert!(clang_bound, "p17 clang 19 mismatch:\n{p_prime}");
            assert_eq!((fname.as_str(), fsig.as_str()), ("f", "void (int)"));
        }
    }

    // p25: identifier used ONLY as a `#x` stringize operand is never macro-expanded
    // (including when the macro's own parameter name shadows `T`), so redefining `T`
    // between A and B must NOT over-refuse.
    for (label, macro_def) in
        [("p25_str_x", "#define STR(x) #x"), ("p25_str_shadow_param", "#define STR(T) #T")]
    {
        let src = format!(
            "{macro_def}\n\
             #define T int\n\
             namespace A {{ struct D {{ static constexpr const char* s = STR(T); static_assert(s[0] == 'T' && s[1] == '\\0'); friend void f(int); }}; }}\n\
             #undef T\n\
             #define T long\n\
             namespace B {{ void f(int); }}\n"
        );
        let u = parse(&src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf)
            .unwrap_or_else(|e| panic!("{label} must not over-refuse: {e}"));
        let fr = u.friends()[0];
        let ans = fv.binding(fr, None).expect("p25 binding");
        assert!(matches!(ans, FriendAnswer::Bound { ns, .. } if ns == NsRef::Real(b)), "{label}");
        let sources = moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'");
        for p_prime in &sources {
            let (clang_bound, fname, fsig) = clang19_friend_binds_existing(p_prime);
            assert!(clang_bound, "{label} clang 19 mismatch:\n{p_prime}");
            assert_eq!((fname.as_str(), fsig.as_str()), ("f", "void (int)"), "{label}");
        }
    }

    // Negative twins for p25: `XSTR(T)` DOES pre-expand `T` before passing it to `STR`,
    // both when `T` is initially defined and when `T` is initially undefined!
    for (label, src) in [
        (
            "p25_xstr_defined_redef",
            "#define STR(x) #x\n#define XSTR(x) STR(x)\n#define T int\nnamespace A { struct D { static constexpr const char* s = XSTR(T); friend void f(int); }; }\n#undef T\n#define T long\nnamespace B { void f(int); }\n",
        ),
        (
            "p25_xstr_undef_then_defined",
            "#define STR(x) #x\n#define XSTR(x) STR(x)\nnamespace A { struct D { static constexpr const char* s = XSTR(T); friend void f(int); }; }\n#define T long\nnamespace B { void f(int); }\n",
        ),
    ] {
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::MacroStateDiffers(u.i.intern("T")),
            "-layout:macro-state",
            label,
        );
    }
}

#[test]
fn wp_4131_p30_header_unit_import() {
    // Header unit `import "t.h";` redefining T from int to long must refuse across all 4 views.
    {
        let src = "\
#define T int
namespace A { struct D { friend void f(T); }; }
import \"t.h\";
namespace B { void f(long); }
";
        let u = parse_with_header_units(src, &[("t.h", "#define T long\n")]);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::MacroStateDiffers(u.i.intern("T")),
            "-layout:macro-state",
            "p30_header_unit_import",
        );
    }

    // Positive control: header unit importing an identical definition of T still answers.
    {
        let src = "\
#define T int
namespace A { struct D { friend void f(T); }; }
import \"t.h\";
namespace B { void f(int); }
";
        let u = parse_with_header_units(src, &[("t.h", "#define T int\n")]);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf)
            .expect("identical header-unit macro definition must still answer");
        let fr = u.friends()[0];
        let ans = fv.binding(fr, None).expect("binding");
        assert!(matches!(ans, FriendAnswer::Bound { ns, .. } if ns == NsRef::Real(b)));
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp_4131_fresh_seed_macro_redefinition_soak() {
    let mut r = Rng(0x4131_F00D);
    let mut stats = FriendHarnessStats::default();
    let (mut arms, mut refusals) = (Tally::new(), Tally::new());
    let mut macro_state_hits = 0u64;
    let mut position_builtin_hits = 0u64;
    let mut cases = 0u32;

    for i in 0..250u32 {
        let variant = r.below(8);
        let mut src = String::new();
        let ftok = format!("/*f{i}*/");
        let dtok = format!("/*d{i}*/");
        match variant {
            // Differing object-like redefinition between A and B.
            0 => {
                let t1 = *r.pick(&["int", "short", "char"]);
                let t2 = if t1 == "int" { "long" } else { "int" };
                let _ = write!(
                    src,
                    "#define MT {t1}\n\
                     namespace A {{ struct {dtok} D {{ friend {ftok} void f(MT); }}; }}\n\
                     #undef MT\n\
                     #define MT {t2}\n\
                     namespace B {{ void f({t2}); }}\n"
                );
            }
            // Identical object-like redefinition between A and B (must answer!).
            1 => {
                let t1 = *r.pick(&["int", "long", "char"]);
                let b_has = r.below(2) == 0;
                let b_decl = if b_has { format!("void f({t1});") } else { "void g();".to_owned() };
                let _ = write!(
                    src,
                    "#define MT {t1}\n\
                     namespace A {{ struct {dtok} D {{ friend {ftok} void f(MT); }}; }}\n\
                     #undef MT\n\
                     #define MT {t1}\n\
                     namespace B {{ {b_decl} }}\n"
                );
            }
            // Function-like macro: arity or body change vs identical.
            2 => {
                let same = r.below(2) == 0;
                let def2 = if same { "#define MF(x) x" } else { "#define MF(x) long" };
                let _ = write!(
                    src,
                    "#define MF(x) x\n\
                     namespace A {{ struct {dtok} D {{ friend {ftok} void f(MF(int)); }}; }}\n\
                     #undef MF\n\
                     {def2}\n\
                     namespace B {{ void f(int); void f(long); }}\n"
                );
            }
            // #pragma push_macro / pop_macro restoring same vs wrapping B with different.
            3 => {
                let wraps_b = r.below(2) == 0;
                if wraps_b {
                    let _ = write!(
                        src,
                        "#define MT int\n\
                         namespace A {{ struct {dtok} D {{ friend {ftok} void f(MT); }}; }}\n\
                         #pragma push_macro(\"MT\")\n\
                         #undef MT\n\
                         #define MT long\n\
                         namespace B {{ void f(long); }}\n\
                         #pragma pop_macro(\"MT\")\n"
                    );
                } else {
                    let _ = write!(
                        src,
                        "#define MT int\n\
                         namespace A {{ struct {dtok} D {{ friend {ftok} void f(MT); }}; }}\n\
                         #pragma push_macro(\"MT\")\n\
                         #undef MT\n\
                         #define MT long\n\
                         #pragma pop_macro(\"MT\")\n\
                         namespace B {{ void f(int); }}\n"
                    );
                }
            }
            // Unexpanded identifier in A becomes macro at B.
            4 => {
                let _ = write!(
                    src,
                    "namespace A {{ struct {dtok} D {{ friend {ftok} void f(int); }}; }}\n\
                     #define f g\n\
                     namespace B {{ void g(int); }}\n"
                );
            }
            // Two openings of B with macro changing between them.
            5 => {
                let _ = write!(
                    src,
                    "#define MT int\n\
                     namespace B {{ void f(int); }}\n\
                     #undef MT\n\
                     #define MT long\n\
                     namespace A {{ struct {dtok} D {{ friend {ftok} void f(MT); }}; }}\n\
                     namespace B {{ void f(long); }}\n"
                );
            }
            // Position builtin (__LINE__ or __COUNTER__).
            6 => {
                let dyn_expr = *r.pick(&["__LINE__", "__COUNTER__ + 1"]);
                let _ = write!(
                    src,
                    "namespace A {{ struct {dtok} D {{ friend {ftok} void f(int (*)[]); static constexpr int k = {dyn_expr}; }}; }}\n\
                     namespace B {{ void f(int (*)[]); }}\n"
                );
            }
            // Nested macro where inner changes vs stays identical.
            _ => {
                let same = r.below(2) == 0;
                let t2 = if same { "int" } else { "long" };
                let _ = write!(
                    src,
                    "#define IN int\n\
                     #define OUT(x) friend {ftok} void x(IN);\n\
                     namespace A {{ struct {dtok} D {{ OUT(f) }}; }}\n\
                     #undef IN\n\
                     #define IN {t2}\n\
                     namespace B {{ void f(int); void f(long); }}\n"
                );
            }
        }

        let u = parse(&src);
        cases += 1;
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        view_tally();
        match FriendView::new(&u.ast, &cf) {
            Ok(_) => {
                for fr in u.friends() {
                    assert_friend_view_matches_move(
                        &u,
                        &cf,
                        fr,
                        None,
                        &mut stats,
                        &mut arms,
                        &mut refusals,
                    );
                }
            }
            Err(NsViewError::MacroStateDiffers(_)) => {
                let used = view_tally();
                assert!(used.iter().any(|&(k, _)| k == "-layout:macro-state"));
                macro_state_hits += 1;
            }
            Err(NsViewError::PositionBuiltin) => {
                let used = view_tally();
                assert!(used.iter().any(|&(k, _)| k == "-layout:position-builtin"));
                position_builtin_hits += 1;
            }
            Err(other) => panic!("unexpected view error on case {i}: {other}\n{src}"),
        }
    }

    println!(
        "wp_4131 soak: {cases} units, matched={}, macro_state_refused={macro_state_hits}, position_builtin_refused={position_builtin_hits}",
        stats.matched
    );
    assert!(stats.matched > 20, "expected positive macro controls to match: {stats:?}");
    assert!(macro_state_hits > 50, "expected -layout:macro-state refusals: {macro_state_hits}");
    assert!(
        position_builtin_hits > 10,
        "expected -layout:position-builtin refusals: {position_builtin_hits}"
    );
}

// =========================================================================
// WP-4176: Compiler position builtins & source_location in counterfactual views
// =========================================================================

const STD_SOURCE_LOCATION_STUB: &str = "\
namespace std {
struct source_location {
  struct __impl {
    const char *_M_file_name;
    const char *_M_function_name;
    unsigned _M_line;
    unsigned _M_column;
  };
  const __impl *_M_impl;
  static consteval source_location current(const __impl *p = __builtin_source_location()) {
    return {p};
  }
  constexpr unsigned line() const { return _M_impl->_M_line; }
  constexpr unsigned column() const { return _M_impl->_M_column; }
  constexpr const char *file_name() const { return _M_impl->_M_file_name; }
  constexpr const char *function_name() const { return _M_impl->_M_function_name; }
};
}
";

/// Runs `clang++-19 -std=c++20 -fsyntax-only -Xclang -ast-dump` on `src` and
/// reports whether any `FunctionDecl` named `f` carries a `prev ` link (i.e.
/// redeclares/binds an earlier `f` rather than introducing a distinct overload).
/// Returns `None` if `clang++-19` is not installed.
fn clang19_f_has_prev(src: &str) -> Option<bool> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let mut child = Command::new("clang++-19")
        .args([
            "-std=c++20",
            "-fsyntax-only",
            "-Xclang",
            "-ast-dump",
            "-fno-color-diagnostics",
            "-x",
            "c++",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(src.as_bytes()).ok()?;
    let out = child.wait_with_output().ok()?;
    assert!(
        out.status.success(),
        "clang++-19 failed:\n{}\nsrc:\n{src}",
        String::from_utf8_lossy(&out.stderr)
    );
    let dump = String::from_utf8_lossy(&out.stdout);
    let has_prev = dump.lines().any(|line| {
        line.contains("FunctionDecl ") && line.contains(" prev ") && line.contains(" f '")
    });
    Some(has_prev)
}

fn assert_position_builtin_refusal(u: &Unit, cf: &NsCounterfactual<'_>, label: &str) {
    let _ = view_tally();
    let err = FriendView::new(&u.ast, cf).unwrap_err();
    assert_eq!(err, NsViewError::PositionBuiltin, "{label}: expected PositionBuiltin");
    let tally = view_tally();
    assert!(
        tally.iter().any(|&(k, n)| k == "-layout:position-builtin" && n > 0),
        "{label}: expected -layout:position-builtin in tally, got {tally:?}"
    );
}

#[test]
fn compiler_position_builtins_moved_direct_refuse_friend_view() {
    // 1. Direct __builtin_LINE() moved to another line in B: Clang-19 flips from Bound to Introduces.
    {
        let before = "\
namespace A { struct D { friend void f(char (*)[__builtin_LINE()]); }; }
namespace B { void f(char (*)[1]); }
";
        let after = "\
namespace A { }
namespace B { void f(char (*)[1]);
struct D { friend void f(char (*)[__builtin_LINE()]); }; }
";
        if let Some(bound_after) = clang19_f_has_prev(after) {
            assert!(!bound_after, "clang-19: moved __builtin_LINE() must introduce on new line");
        }
        let u = parse(before);
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_position_builtin_refusal(&u, &cf, "moved __builtin_LINE()");
    }

    // 2. Direct __builtin_COLUMN() moved to another column on the same or different line.
    {
        let before = "\
namespace A { struct D { friend void f(char (*)[__builtin_COLUMN()]); }; }
namespace B { void f(char (*)[49]); }
";
        let after = "\
namespace A { }
namespace B { void f(char (*)[49]); struct D { friend void f(char (*)[__builtin_COLUMN()]); }; }
";
        if let Some(bound_after) = clang19_f_has_prev(after) {
            assert!(!bound_after, "clang-19: moved __builtin_COLUMN() must introduce on new col");
        }
        let u = parse(before);
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_position_builtin_refusal(&u, &cf, "moved __builtin_COLUMN()");
    }

    // 3. Direct __builtin_FILE(), __builtin_FILE_NAME(), and default template arg __builtin_LINE().
    for (label, decl) in [
        ("__builtin_FILE()", "struct D { friend void f(char (*)[sizeof(__builtin_FILE())]); };"),
        (
            "__builtin_FILE_NAME()",
            "struct D { friend void f(char (*)[sizeof(__builtin_FILE_NAME())]); };",
        ),
        ("template<int = __builtin_LINE()>", "template<int = __builtin_LINE()> struct D {};"),
    ] {
        let src = format!("namespace A {{ {decl} }}\nnamespace B {{ void f(char (*)[1]); }}\n");
        let u = parse(&src);
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_position_builtin_refusal(&u, &cf, label);
    }
}

#[test]
fn compiler_position_builtins_moved_default_arg_and_pretty_fn_refuse_friend_view() {
    // 1. Direct std::source_location::current(), default-arg cur_line(), nested sl_line()/sl_col(),
    //    and default-member-init LocInit{}.l moved from A to B.
    let helpers = format!(
        "{STD_SOURCE_LOCATION_STUB}\
constexpr int cur_line(int l = __builtin_LINE()) {{ return l; }}
constexpr unsigned sl_line(std::source_location s = std::source_location::current()) {{ return s.line(); }}
constexpr unsigned sl_col(std::source_location s = std::source_location::current()) {{ return s.column(); }}
struct LocInit {{ int l = __builtin_LINE(); int c = __builtin_COLUMN(); }};
"
    );
    for (label, expr) in [
        ("moved std::source_location::current().line()", "std::source_location::current().line()"),
        ("moved cur_line()", "cur_line()"),
        ("moved sl_line()", "sl_line()"),
        ("moved sl_col()", "sl_col()"),
        ("moved LocInit{}.l", "LocInit{}.l"),
    ] {
        let src = format!(
            "{helpers}\
namespace A {{ struct D {{ friend void f(char (*)[{expr}]); }}; }}
namespace B {{ void f(char (*)[1]); }}
"
        );
        let u = parse(&src);
        let d = u.decl("A", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_position_builtin_refusal(&u, &cf, label);
    }

    // 2. Moved __PRETTY_FUNCTION__ across namespaces changes signature length in Clang-19.
    {
        let before = "\
namespace Short {
struct D {
  static constexpr int n() { return sizeof(__PRETTY_FUNCTION__); }
  friend void f(char (*)[n()]);
};
}
namespace MuchLongerNamespace {
void f(char (*)[25]);
}
";
        let after = "\
namespace Short { }
namespace MuchLongerNamespace {
void f(char (*)[25]);
struct D {
  static constexpr int n() { return sizeof(__PRETTY_FUNCTION__); }
  friend void f(char (*)[n()]);
};
}
";
        if let Some(bound_after) = clang19_f_has_prev(after) {
            assert!(!bound_after, "clang-19: moved __PRETTY_FUNCTION__ must change length");
        }
        let u = parse(before);
        let d = u.decl("Short", "D");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("MuchLongerNamespace")), d)],
            remove: &[(NsRef::Real(u.ns("Short")), d)],
            ..Default::default()
        };
        assert_position_builtin_refusal(&u, &cf, "moved __PRETTY_FUNCTION__");
    }
}

#[test]
fn compiler_position_builtins_kept_shifted_direct_refuse_friend_view() {
    // 1. Kept __builtin_LINE() after paste into B: Bound in original, Introduces after paste.
    {
        let before = "\
namespace A { void moved(); }
namespace B {
void f(char (*)[__builtin_LINE()]);
struct D { friend void f(char (*)[3]); };
}
";
        let after = "\
namespace A { }
namespace B {
void moved();
void f(char (*)[__builtin_LINE()]);
struct D { friend void f(char (*)[3]); };
}
";
        if let (Some(b), Some(a)) = (clang19_f_has_prev(before), clang19_f_has_prev(after)) {
            assert!(b && !a, "clang-19: kept __builtin_LINE() must flip Bound -> Introduces");
        }
        let u = parse(before);
        let m = u.decl("A", "moved");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), m)],
            remove: &[(NsRef::Real(u.ns("A")), m)],
            ..Default::default()
        };
        assert_position_builtin_refusal(&u, &cf, "kept __builtin_LINE() after paste");
    }

    // 2. Same-line __builtin_COLUMN() shifted by paste (0 newlines added/removed!).
    {
        let before = "\
namespace A { void moved(); }
namespace B { void f(char (*)[__builtin_COLUMN()]); struct D { friend void f(char (*)[31]); }; }
";
        let after = "\
namespace A { }
namespace B { void moved(); void f(char (*)[__builtin_COLUMN()]); struct D { friend void f(char (*)[31]); }; }
";
        if let (Some(b), Some(a)) = (clang19_f_has_prev(before), clang19_f_has_prev(after)) {
            assert!(
                b && !a,
                "clang-19: same-line paste must flip __builtin_COLUMN() Bound -> Introduces"
            );
        }
        let u = parse(before);
        let m = u.decl("A", "moved");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), m)],
            remove: &[(NsRef::Real(u.ns("A")), m)],
            ..Default::default()
        };
        assert_position_builtin_refusal(&u, &cf, "same-line paste __builtin_COLUMN()");
    }

    // 3. Same-line __builtin_COLUMN() shifted by remove-only cut on the SAME line!
    {
        let before = "namespace A { void moved(); } namespace B { void f(char (*)[__builtin_COLUMN()]); struct D { friend void f(char (*)[61]); }; }\n";
        let after = "namespace A {  } namespace B { void f(char (*)[__builtin_COLUMN()]); struct D { friend void f(char (*)[61]); }; }\n";
        if let (Some(b), Some(a)) = (clang19_f_has_prev(before), clang19_f_has_prev(after)) {
            assert!(
                b && !a,
                "clang-19: same-line cut must flip __builtin_COLUMN() Bound -> Introduces"
            );
        }
        let u = parse(before);
        let m = u.decl("A", "moved");
        let cf = NsCounterfactual { remove: &[(NsRef::Real(u.ns("A")), m)], ..Default::default() };
        assert_position_builtin_refusal(&u, &cf, "same-line cut __builtin_COLUMN()");
    }

    // 4. Same-line __builtin_COLUMN() shifted by generated namespace opening (new_ns).
    {
        let before = "namespace B { void f(char (*)[__builtin_COLUMN()]); struct D { friend void f(char (*)[31]); }; }\n";
        let u = parse(before);
        let new = [NewNs { parent: NsRef::Real(u.ns("B")), name: u.i.intern("C"), inline: false }];
        let cf = NsCounterfactual { new_ns: &new, ..Default::default() };
        assert_position_builtin_refusal(&u, &cf, "same-line new_ns __builtin_COLUMN()");
    }
}

#[test]
fn compiler_position_builtins_kept_shifted_default_arg_and_lambda_refuse_friend_view() {
    // 1. Kept default-arg cur_line(), sl_line(), same-line sl_col(), default-member-init LocInit{},
    //    and constexpr function body __builtin_LINE().
    {
        let before = format!(
            "{STD_SOURCE_LOCATION_STUB}\
constexpr int cur_line(int l = __builtin_LINE()) {{ return l; }}
constexpr unsigned sl_line(std::source_location s = std::source_location::current()) {{ return s.line(); }}
constexpr unsigned sl_col(std::source_location s = std::source_location::current()) {{ return s.column(); }}
struct LocInit {{ int l = __builtin_LINE(); }};
namespace A {{ void moved(); }}
namespace B {{
void f(char (*)[cur_line()]);
struct D {{ friend void f(char (*)[25]); }};
}}
"
        );
        let after = before.replace(
            "namespace A { void moved(); }\nnamespace B {\n",
            "namespace A { }\nnamespace B {\nvoid moved();\n",
        );
        if let (Some(b), Some(a)) = (clang19_f_has_prev(&before), clang19_f_has_prev(&after)) {
            assert!(b && !a, "clang-19: kept cur_line() must flip Bound -> Introduces");
        }
        let u = parse(&before);
        let m = u.decl("A", "moved");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), m)],
            remove: &[(NsRef::Real(u.ns("A")), m)],
            ..Default::default()
        };
        assert_position_builtin_refusal(&u, &cf, "kept default-arg cur_line()");

        for (label, b_body) in [
            ("kept sl_line()", "void f(char (*)[sl_line()]);"),
            ("same-line kept sl_col()", "void f(char (*)[sl_col()]);"),
            ("kept LocInit{}.l", "void f(char (*)[LocInit{}.l]);"),
            (
                "kept constexpr body __builtin_LINE()",
                "constexpr int g() { return __builtin_LINE(); } void f(char (*)[g()]);",
            ),
        ] {
            let src = format!(
                "{STD_SOURCE_LOCATION_STUB}\
constexpr unsigned sl_line(std::source_location s = std::source_location::current()) {{ return s.line(); }}
constexpr unsigned sl_col(std::source_location s = std::source_location::current()) {{ return s.column(); }}
struct LocInit {{ int l = __builtin_LINE(); }};
namespace A {{ void moved(); }}
namespace B {{ {b_body} }}
"
            );
            let u = parse(&src);
            let m = u.decl("A", "moved");
            let cf = NsCounterfactual {
                add: &[(NsRef::Real(u.ns("B")), m)],
                remove: &[(NsRef::Real(u.ns("A")), m)],
                ..Default::default()
            };
            assert_position_builtin_refusal(&u, &cf, label);
        }
    }

    // 2. Kept __PRETTY_FUNCTION__ formatting a lambda template argument shifted across line 9 -> 10.
    {
        let before = "\n\n\n\n\ntemplate<class T> constexpr int pf() { return sizeof(__PRETTY_FUNCTION__); }\n\
namespace A { void moved(); }\n\
namespace B {\n\
auto lam = []{};\n\
void f(char (*)[pf<decltype(lam)>()]);\n\
struct D { friend void f(char (*)[43]); };\n\
}\n";
        let after = "\n\n\n\n\ntemplate<class T> constexpr int pf() { return sizeof(__PRETTY_FUNCTION__); }\n\
namespace A { }\n\
namespace B {\n\
void moved();\n\
auto lam = []{};\n\
void f(char (*)[pf<decltype(lam)>()]);\n\
struct D { friend void f(char (*)[43]); };\n\
}\n";
        if let (Some(b), Some(a)) = (clang19_f_has_prev(before), clang19_f_has_prev(after)) {
            assert!(
                b && !a,
                "clang-19: kept lambda __PRETTY_FUNCTION__ must flip Bound -> Introduces"
            );
        }
        let u = parse(before);
        let m = u.decl("A", "moved");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("B")), m)],
            remove: &[(NsRef::Real(u.ns("A")), m)],
            ..Default::default()
        };
        assert_position_builtin_refusal(&u, &cf, "kept lambda in __PRETTY_FUNCTION__");
    }
}

#[test]
fn compiler_position_builtins_positive_controls_accepted_in_friend_view() {
    // Kept compiler position builtins strictly BEFORE all edits (including same-line!)
    // and kept ordinary __PRETTY_FUNCTION__ without unnamed tags must NOT over-refuse.
    let src = format!(
        "{STD_SOURCE_LOCATION_STUB}\
constexpr int cur_line(int l = __builtin_LINE()) {{ return l; }}
constexpr unsigned sl_line(std::source_location s = std::source_location::current()) {{ return s.line(); }}
constexpr unsigned sl_col(std::source_location s = std::source_location::current()) {{ return s.column(); }}
void early_line(char (*)[__builtin_LINE()]);
void early_sl(char (*)[sl_line()]);
void early_col(char (*)[__builtin_COLUMN()]); void early_sl_col(char (*)[sl_col()]); namespace A {{ struct D {{ friend void f(int); }}; }}
namespace B {{ void f(int); constexpr int ordinary_pf() {{ return sizeof(__PRETTY_FUNCTION__); }} }}
"
    );
    let u = parse(&src);
    let d = u.decl("A", "D");
    let cf = NsCounterfactual {
        add: &[(NsRef::Real(u.ns("B")), d)],
        remove: &[(NsRef::Real(u.ns("A")), d)],
        ..Default::default()
    };
    let fv = FriendView::new(&u.ast, &cf).expect("positive controls before edits must be accepted");
    let fr = u.friends()[0];
    let ans = fv.binding(fr, None).expect("friend binding must answer");
    assert!(matches!(ans, FriendAnswer::Bound { .. }), "expected Bound, got {ans:?}");
}

// =========================================================================
// WP-4177: Refined stationary __LINE__ allowances (behind #line, safe
// function bodies, safe default function arguments) + soundness negative
// twins verified across all 4 views and differentially against clang++-19.
// =========================================================================

fn assert_all_four_views_accept<'a, 'c>(
    u: &'a Unit,
    dest_name: &str,
    dest: DeclId,
    cf: &'c NsCounterfactual<'c>,
    label: &str,
) -> FriendView<'a, 'c> {
    let fv =
        FriendView::new(&u.ast, cf).unwrap_or_else(|e| panic!("{label}: FriendView::new: {e}"));
    lookup_in_namespace(&u.ast, NsRef::Real(dest), u.id("D"), cf)
        .unwrap_or_else(|e| panic!("{label}: lookup_in_namespace: {e}"));
    resolve_ns_path(&u.ast, cf, NsRef::Real(u.ast.tu), &[u.i.intern(dest_name)])
        .unwrap_or_else(|e| panic!("{label}: resolve_ns_path: {e}"));
    ns_closure(&u.ast, NsRef::Real(dest), cf)
        .unwrap_or_else(|e| panic!("{label}: ns_closure: {e}"));
    fv
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp_4177_kept_line_behind_line_directive() {
    // 1. Positive: `#line 100` strictly between cut/paste (A -> B) and kept C::f(__LINE__)
    //    shields C::f across all 4 views; clang++-19 confirms every P' preserves line 100.
    {
        let src = "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B { void f(int); }
#line 100
namespace C { void g(char (*)[__LINE__]); }
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let a = u.ns("A");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(a), d)],
            ..Default::default()
        };
        let fv = assert_all_four_views_accept(&u, "B", b, &cf, "line_100_shields_kept_decl");
        let fr = u.friends()[0];
        let ans = fv.binding(fr, None).expect("binding should succeed");
        assert!(matches!(ans, FriendAnswer::Bound { ns, .. } if ns == NsRef::Real(b)));
        for p_prime in moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'") {
            let (bound, fname, fsig) = clang19_friend_binds_existing(&p_prime);
            assert!(bound, "clang 19 mismatch:\n{p_prime}");
            assert_eq!((fname.as_str(), fsig.as_str()), ("f", "void (int)"));
            let u2 = parse(&p_prime);
            assert!(u2.errors.is_empty());
        }
        // Pure cut of A::D is also shielded by `#line 100`.
        let cut_only = NsCounterfactual { remove: &[(NsRef::Real(a), d)], ..Default::default() };
        assert_all_four_views_accept(&u, "B", b, &cut_only, "line_100_shields_cut_only");
        // Generated opening inside B (which closes before `#line 100`) is also shielded.
        let new_ns = [NewNs { parent: NsRef::Real(b), name: u.i.intern("Sub"), inline: false }];
        let gen_cf = NsCounterfactual { new_ns: &new_ns, ..Default::default() };
        assert_all_four_views_accept(&u, "B", b, &gen_cf, "line_100_shields_gen_in_B");
        // Generated opening in `::` (which has a gap straddling `#line 100` before C) MUST refuse!
        let new_tu =
            [NewNs { parent: NsRef::Real(u.ast.tu), name: u.i.intern("Sub"), inline: false }];
        let gen_tu = NsCounterfactual { new_ns: &new_tu, ..Default::default() };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &gen_tu,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "line_100_gen_in_TU_straddles_line_directive",
        );
    }

    // 2. Positive: GNU linemarker `# 200 "v.cpp"` and preprocessing hazards (`#if __LINE__`,
    //    `CAT(g, __LINE__)`) strictly behind `#line 100` are shielded.
    for (label, src) in [
        (
            "gnu_linemarker_shields",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B { void f(int); }
# 200 \"virtual.cpp\"
namespace C { void g(char (*)[__LINE__]); }
",
        ),
        (
            "line_shields_if_and_paste",
            "\
#define CAT0(a, b) a##b
#define CAT(a, b) CAT0(a, b)
namespace A {
struct D {
    friend void f(int);
};
}
namespace B { void f(int); }
#line 100
#if __LINE__ == 100
namespace C { void CAT(kept, __LINE__)(); }
#endif
",
        ),
    ] {
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        let fv = assert_all_four_views_accept(&u, "B", b, &cf, label);
        let fr = u.friends()[0];
        assert!(
            matches!(fv.binding(fr, None), Ok(FriendAnswer::Bound { ns, .. }) if ns == NsRef::Real(b))
        );
        for p_prime in moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'") {
            let (bound, _, _) = clang19_friend_binds_existing(&p_prime);
            assert!(bound, "{label}: clang 19 mismatch:\n{p_prime}");
        }
    }

    // 3. Soundness negative twins: all MUST STILL REFUSE with PositionBuiltin across all 4 views!
    for (label, src) in [
        // `#line 100` BEFORE the edit: edit still shifts C::f's __LINE__!
        (
            "line_before_edit",
            "\
#line 100
namespace A {
struct D {
    friend void f(char (*)[106]);
};
}
namespace B { void f(char (*)[__LINE__]); }
",
        ),
        // `#line __LINE__` between edit and B::f: `#line __LINE__` itself shifts!
        (
            "line_self_ref",
            "\
namespace A {
struct D {
    friend void f(char (*)[7]);
};
}
#line __LINE__
namespace B { void f(char (*)[__LINE__]); }
",
        ),
        // Paste destination B is AFTER `#line 100` and before C::f -> paste shifts C::f!
        (
            "paste_after_line",
            "\
namespace A {
struct D {
    friend void f(char (*)[102]);
};
}
#line 100
namespace B {
void f(char (*)[__LINE__]);
}
",
        ),
        // Destination B has a gap straddling `#line 100`!
        (
            "dest_gap_straddles_line",
            "\
namespace A {
struct D {
    friend void f(char (*)[100]);
};
}
namespace B {
void a();
#line 100
void f(char (*)[__LINE__]);
}
",
        ),
        // Destination B has two openings: one before `#line 100`, one AFTER `#line 100`!
        (
            "second_opening_after_line",
            "\
namespace A {
struct D {
    friend void f(char (*)[101]);
};
}
namespace B { int early; }
#line 100
namespace B { int late; }
namespace C { void f(char (*)[__LINE__]); }
",
        ),
    ] {
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            label,
        );
    }

    // 4. Soundness negative twin: repeated header where `#line 100` only runs in inclusion 1
    //    and is skipped in inclusion 2 -> MUST STILL REFUSE!
    {
        let header = "\
#ifndef SECOND
namespace A {
struct D {
    friend void f(int);
};
}
#line 100
#endif
namespace B { void f(int); }
#ifdef SECOND
namespace C { void kept(char (*)[__LINE__]); }
#endif
";
        let main = "#include \"h.h\"\n#define SECOND\n#include \"h.h\"\n";
        let u = parse_with_header_units(main, &[("h.h", header)]);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "repeated_header_conditional_line",
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp_4177_kept_line_in_function_body() {
    // 1. Positive: plain kept `__LINE__` inside ordinary non-constexpr, non-deduced-return
    //    function bodies (free fn, macro-wrapped, member fn, in-class friend fn) is ACCEPTED
    //    across all 4 views and agrees with clang++-19 on every P'.
    for (label, src) in [
        (
            "ordinary_fn_body_after_cut_and_paste",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
int log_line() { return __LINE__; }
}
",
        ),
        (
            "ordinary_fn_body_macro_wrapped",
            "\
#define ID(x) x
#define CUR_LINE __LINE__
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
int log_line() { return ID(CUR_LINE); }
}
",
        ),
        (
            "ordinary_member_fn_and_friend_body",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
}
namespace C {
struct Helper {
    int line() { return __LINE__; }
    friend int helper_line(Helper) { return __LINE__; }
};
}
",
        ),
    ] {
        let u = parse(src);
        let d = u.decl("A", "D");
        let a = u.ns("A");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(a), d)],
            ..Default::default()
        };
        let fv = assert_all_four_views_accept(&u, "B", b, &cf, label);
        let fr = u.friends()[0];
        assert!(
            matches!(fv.binding(fr, None), Ok(FriendAnswer::Bound { ns, .. }) if ns == NsRef::Real(b))
        );
        for p_prime in moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'") {
            let (bound, fname, fsig) = clang19_friend_binds_existing(&p_prime);
            assert!(bound, "{label}: clang 19 mismatch:\n{p_prime}");
            assert_eq!((fname.as_str(), fsig.as_str()), ("f", "void (int)"));
        }
        // Pure cut and generated opening in `::` also accept.
        let cut_only = NsCounterfactual { remove: &[(NsRef::Real(a), d)], ..Default::default() };
        assert_all_four_views_accept(&u, "B", b, &cut_only, label);
        let new_tu =
            [NewNs { parent: NsRef::Real(u.ast.tu), name: u.i.intern("Sub"), inline: false }];
        let gen_tu = NsCounterfactual { new_ns: &new_tu, ..Default::default() };
        assert_all_four_views_accept(&u, "B", b, &gen_tu, label);
    }

    // 2. Soundness negative twins with live clang++-19 differential confirmation that
    //    shifting the body actually changes a declaration's signature / friend binding!
    {
        // constexpr function body feeds into B::f's signature `char (*)[line_val()]`.
        let src = "\
namespace A {
struct D {
    friend void f(char (*)[7]);
};
}
namespace B {
constexpr int line_val() { return __LINE__; }
void f(char (*)[line_val()]);
}
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "constexpr_fn_body",
        );
        let fr = u.friends()[0];
        let sources = moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'");
        let (clang_bound, _, _) = clang19_friend_binds_existing(&sources[0]);
        assert!(!clang_bound, "clang 19 should NOT bind shifted constexpr body:\n{}", sources[0]);
    }
    {
        // auto deduced return type feeds into B::f's signature `decltype(make_tag())`.
        let src = "\
template<int N> struct Tag {};
namespace A {
struct D {
    friend void f(Tag<8>);
};
}
namespace B {
auto make_tag() { return Tag<__LINE__>{}; }
void f(decltype(make_tag()));
}
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "auto_return_fn_body",
        );
        let fr = u.friends()[0];
        let sources = moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'");
        let (clang_bound, _, _) = clang19_friend_binds_existing(&sources[0]);
        assert!(!clang_bound, "clang 19 should NOT bind shifted auto return:\n{}", sources[0]);
    }

    // 3. Remaining body soundness negative twins: MUST STILL REFUSE across all 4 views!
    for (label, src) in [
        (
            "consteval_fn_body",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
consteval int line_val() { return __LINE__; }
void f(int);
}
",
        ),
        (
            "forward_constexpr_fn_body",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
constexpr int line_val();
constexpr int line_val() { return __LINE__; }
void f(int);
}
",
        ),
        (
            "decltype_auto_return_fn_body",
            "\
template<int N> struct Tag {};
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
decltype(auto) make_tag() { return Tag<__LINE__>{}; }
void f(int);
}
",
        ),
        (
            "template_auto_return_fn_body",
            "\
template<int N> struct Tag {};
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
template<class T> auto make_tag(T) { return Tag<__LINE__>{}; }
void f(int);
}
",
        ),
        (
            "implicitly_constexpr_lambda_body",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
auto lam = []() -> int { return __LINE__; };
void f(int);
}
",
        ),
        (
            "block_scope_extern_fn_in_body",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
void host() {
    extern void g(char (*)[__LINE__]);
}
}
",
        ),
        (
            "block_scope_extern_var_in_body",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
void host() {
    extern char arr[__LINE__];
}
}
",
        ),
        (
            "local_class_friend_in_body",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
void target(char (*)[11]);
void host() {
    struct Local {
        friend void B::target(char (*)[__LINE__]);
    };
}
}
",
        ),
        (
            "static_assert_in_body",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
void host() {
    static_assert(__LINE__ == 9);
}
}
",
        ),
        (
            "paste_hazard_in_body",
            "\
#define CAT0(a, b) a##b
#define CAT(a, b) CAT0(a, b)
int item11;
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
int host() { return CAT(item, __LINE__); }
}
",
        ),
        (
            "if_directive_hazard_in_body",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
int host() {
#if __LINE__ == 9
    return 1;
#endif
    return 0;
}
}
",
        ),
    ] {
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            label,
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp_4177_kept_line_in_default_argument() {
    // 1. Positive: plain kept `__LINE__` inside default function argument expressions
    //    of non-constexpr, non-consteval functions/members/ctors is ACCEPTED across all
    //    4 views and agrees with clang++-19 on every P'.
    for (label, src) in [
        (
            "default_fn_arg_plain_line",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
void log(int line = __LINE__);
}
",
        ),
        (
            "default_fn_arg_expr_and_macro",
            "\
#define ID(x) x
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
void log1(int line = __LINE__ + 1);
void log2(int line = ID(__LINE__));
}
",
        ),
        (
            "default_member_and_ctor_arg",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
struct Logger {
    Logger(int line = __LINE__);
    void emit(int line = __LINE__);
};
}
",
        ),
    ] {
        let u = parse(src);
        let d = u.decl("A", "D");
        let a = u.ns("A");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(a), d)],
            ..Default::default()
        };
        let fv = assert_all_four_views_accept(&u, "B", b, &cf, label);
        let fr = u.friends()[0];
        assert!(
            matches!(fv.binding(fr, None), Ok(FriendAnswer::Bound { ns, .. }) if ns == NsRef::Real(b))
        );
        for p_prime in moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'") {
            let (bound, fname, fsig) = clang19_friend_binds_existing(&p_prime);
            assert!(bound, "{label}: clang 19 mismatch:\n{p_prime}");
            assert_eq!((fname.as_str(), fsig.as_str()), ("f", "void (int)"));
        }
        // Pure cut and generated opening in `::` also accept.
        let cut_only = NsCounterfactual { remove: &[(NsRef::Real(a), d)], ..Default::default() };
        assert_all_four_views_accept(&u, "B", b, &cut_only, label);
        let new_tu =
            [NewNs { parent: NsRef::Real(u.ast.tu), name: u.i.intern("Sub"), inline: false }];
        let gen_tu = NsCounterfactual { new_ns: &new_tu, ..Default::default() };
        assert_all_four_views_accept(&u, "B", b, &gen_tu, label);
    }

    // 2. Soundness negative twins with live clang++-19 confirmation!
    {
        // __LINE__ in parameter TYPE before `= nullptr`: shifts B::f's signature!
        let src = "\
namespace A {
struct D {
    friend void f(char (*)[7]);
};
}
namespace B {
void f(char (*)[__LINE__] = nullptr);
}
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "param_type_before_default_arg",
        );
        let fr = u.friends()[0];
        let sources = moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'");
        let (clang_bound, _, _) = clang19_friend_binds_existing(&sources[0]);
        assert!(!clang_bound, "clang 19 should NOT bind shifted param type:\n{}", sources[0]);
    }
    {
        // constexpr function default argument feeds into B::f's signature `char (*)[cur()]`!
        let src = "\
namespace A {
struct D {
    friend void f(char (*)[7]);
};
}
namespace B {
constexpr int cur(int l = __LINE__) { return l; }
void f(char (*)[cur()]);
}
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "constexpr_fn_default_arg",
        );
        let fr = u.friends()[0];
        let sources = moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'");
        let (clang_bound, _, _) = clang19_friend_binds_existing(&sources[0]);
        assert!(!clang_bound, "clang 19 should NOT bind shifted constexpr darg:\n{}", sources[0]);
    }

    // 3. Remaining default-argument soundness negative twins: MUST STILL REFUSE across all 4 views!
    for (label, src) in [
        (
            "macro_expanding_param_type_and_default_arg",
            "\
#define PARAM char (*p)[__LINE__] = nullptr
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
void g(PARAM);
}
",
        ),
        (
            "default_class_template_arg",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
template<int N = __LINE__> struct S {};
}
",
        ),
        (
            "default_fn_template_arg",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
template<int N = __LINE__> void g();
}
",
        ),
        (
            "consteval_fn_default_arg",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
consteval int cur(int l = __LINE__) { return l; }
}
",
        ),
        (
            "constexpr_ctor_default_arg",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
struct S { constexpr S(int l = __LINE__) : v(l) {} int v; };
}
",
        ),
        (
            "lambda_default_arg",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
auto lam = [](int l = __LINE__) { return l; };
}
",
        ),
        (
            "nsdmi_default_member_init",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
struct S { int line = __LINE__; };
}
",
        ),
        (
            "paste_hazard_in_default_arg",
            "\
#define CAT0(a, b) a##b
#define CAT(a, b) CAT0(a, b)
int item11;
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
void log(int x = CAT(item, __LINE__));
}
",
        ),
        (
            "lambda_with_block_extern_in_default_arg",
            "\
namespace A {
struct D {
    friend void f(int);
};
}
namespace B {
void f(int);
void log(int x = []() { extern void g(char (*)[__LINE__]); return 0; }());
}
",
        ),
    ] {
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            label,
        );
    }
}

// =========================================================================
// WP-4177 (global-namespace destination + #line / CompilerHazard alignment)
// and WP-4178 (rehome_ns moves text: PP1 / PP2 / PP3 across all 4 views)
// =========================================================================

#[test]
#[allow(clippy::too_many_lines)]
fn wp_4177_global_namespace_destination_and_compiler_line_shielding() {
    // 1. Global-namespace (`::`) destination: kept `__LINE__` in ordinary non-constexpr
    //    function body and ordinary default argument is ACCEPTED across all 4 views!
    {
        let src = "\
namespace A {
struct D {
    friend void f(int);
};
}
void f(int);
int kept_body() { return __LINE__; }
void kept_default(int line = __LINE__);
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let a = u.ns("A");
        let tu = u.ast.tu;
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(tu), d)],
            remove: &[(NsRef::Real(a), d)],
            ..Default::default()
        };
        let fv = assert_all_four_views_accept(&u, "A", tu, &cf, "global_dest_body_and_darg");
        let fr = u.friends()[0];
        assert!(
            matches!(fv.binding(fr, None), Ok(FriendAnswer::Bound { ns, .. }) if ns == NsRef::Real(tu))
        );
        for p_prime in moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'") {
            let (bound, fname, fsig) = clang19_friend_binds_existing(&p_prime);
            assert!(bound, "global_dest_body_and_darg: clang 19 mismatch:\n{p_prime}");
            assert_eq!((fname.as_str(), fsig.as_str()), ("f", "void (int)"));
        }
    }

    // 2. Global-namespace (`::`) destination: kept `__LINE__` shielded by `#line 100`
    //    inside a namespace block (so no top-level gap of `::` lands between `#line`
    //    and `__LINE__`) is ACCEPTED across all 4 views and verified with clang++-19!
    {
        let src = "\
namespace A {
struct D {
    friend void f(int);
};
}
void f(int);
namespace Keep {
#line 100
void g(char (*)[__LINE__]);
}
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let a = u.ns("A");
        let tu = u.ast.tu;
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(tu), d)],
            remove: &[(NsRef::Real(a), d)],
            ..Default::default()
        };
        let fv = assert_all_four_views_accept(&u, "Keep", tu, &cf, "global_dest_line_in_ns");
        let fr = u.friends()[0];
        assert!(
            matches!(fv.binding(fr, None), Ok(FriendAnswer::Bound { ns, .. }) if ns == NsRef::Real(tu))
        );
        for p_prime in moved_sources_for_friend(&u, &cf, fr, None).expect("spellable P'") {
            let (bound, _, _) = clang19_friend_binds_existing(&p_prime);
            assert!(bound, "global_dest_line_in_ns: clang 19 mismatch:\n{p_prime}");
        }
    }

    // 3. Global-namespace (`::`) destination: kept `__LINE__` in a header included
    //    inside a namespace (not a top-level gap of `::`) is ACCEPTED across all 4 views!
    {
        let main = "\
namespace A {
struct D {
    friend void f(int);
};
}
void f(int);
namespace Keep {
#include \"keep.h\"
}
";
        let header = "void g(char (*)[__LINE__]);\n";
        let u = parse_with_header_units(main, &[("keep.h", header)]);
        let d = u.decl("A", "D");
        let a = u.ns("A");
        let tu = u.ast.tu;
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(tu), d)],
            remove: &[(NsRef::Real(a), d)],
            ..Default::default()
        };
        assert_all_four_views_accept(&u, "Keep", tu, &cf, "global_dest_header_in_ns");
    }

    // 4. Global-namespace (`::`) destination soundness: kept `__LINE__` at top-level
    //    (can shift when pasted at byte 0 of `::`) MUST REFUSE with PositionBuiltin,
    //    confirmed with live clang++-19!
    {
        let before = "\
void f(char (*)[__LINE__]);
namespace A {
struct D {
    friend void f(char (*)[1]);
};
}
";
        let after = "\
struct D {
    friend void f(char (*)[1]);
};
void f(char (*)[__LINE__]);
namespace A {
}
";
        if let Some(bound_after) = clang19_f_has_prev(after) {
            assert!(!bound_after, "clang-19: pasting at top of :: must shift line 1 -> 4");
        }
        let u = parse(before);
        let d = u.decl("A", "D");
        let a = u.ns("A");
        let tu = u.ast.tu;
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(tu), d)],
            remove: &[(NsRef::Real(a), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "A",
            tu,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "global_dest_top_level_line",
        );
    }

    // 5. Global-namespace (`::`) destination soundness: `#line 100` at top level before
    //    `namespace B` can be straddled by a top-level paste into `::` -> MUST REFUSE!
    {
        let src = "\
namespace A {
struct D {
    friend void f(int);
};
}
#line 100
namespace B {
void g(char (*)[__LINE__]);
}
";
        let u = parse(src);
        let d = u.decl("A", "D");
        let a = u.ns("A");
        let tu = u.ast.tu;
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(tu), d)],
            remove: &[(NsRef::Real(a), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            tu,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "global_dest_top_level_line_straddle",
        );
    }

    // 6. Compiler position builtins (`__builtin_LINE()`, `__builtin_COLUMN()`,
    //    `std::source_location::current()`) strictly behind `#line 100` (after cut
    //    and destination's latest gap) are ACCEPTED across all 4 views and invariant in clang-19!
    {
        let before = format!(
            "{STD_SOURCE_LOCATION_STUB}\
constexpr unsigned sl_line(std::source_location s = std::source_location::current()) {{ return s.line(); }}
namespace A {{
struct D {{
    friend void f(int);
}};
}}
namespace B {{ void f(int); }}
#line 100
namespace C {{
void g1(char (*)[__builtin_LINE()]);
void g2(char (*)[__builtin_COLUMN()]);
void g3(char (*)[sl_line()]);
}}
"
        );
        let after = before.replace(
            "namespace A {\nstruct D {\n    friend void f(int);\n};\n}\nnamespace B { void f(int); }",
            "namespace A {}\nnamespace B { void f(int);\nstruct D {\n    friend void f(int);\n};\n}",
        );
        if let Some(bound_after) = clang19_f_has_prev(&after) {
            assert!(bound_after, "clang-19: shielded compiler builtins must still bind B::f");
        }
        let u = parse(&before);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_accept(&u, "B", b, &cf, "compiler_builtins_behind_line");
    }

    // 7. Negative twins for `#line` + compiler position builtins:
    //    `#line 100` BEFORE edit, or paste gap straddling `#line 100` -> MUST REFUSE!
    for (label, src) in [
        (
            "line_before_same_line_col_cut",
            "\
#line 100
namespace A { struct D { friend void f(int); }; } namespace B { void g(char (*)[__builtin_COLUMN()]); }
",
        ),
        (
            "line_before_builtin_line_move",
            "\
#line 100
namespace A { struct D { friend void f(int); }; }
namespace B { void g(char (*)[__builtin_LINE()]); }
",
        ),
        (
            "dest_straddles_line_before_builtin_col",
            "\
namespace A { struct D { friend void f(int); }; }
namespace B {
int a;
#line 100
void g(char (*)[__builtin_COLUMN()]);
}
",
        ),
    ] {
        let u = parse(src);
        let d = u.decl("A", "D");
        let b = u.ns("B");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(b), d)],
            remove: &[(NsRef::Real(u.ns("A")), d)],
            ..Default::default()
        };
        assert_all_four_views_refuse(
            &u,
            "B",
            b,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            label,
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp_4178_rehome_ns_pp1_pp2_pp3_all_four_views() {
    // 1. PP1: re-home-only view refuses NotPlainText when a namespace opening contains
    //    a directive (`#define`, `#include`), spans a macro invocation, or has a second
    //    opening containing a directive.
    {
        let src = "\
namespace A {
#define INNER 1
int x = INNER;
}
namespace dst {}
";
        let u = parse(src);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_refuse(
            &u,
            "dst",
            dst,
            &cf,
            NsViewError::NotPlainText(a),
            "-layout:plain-text",
            "rehome_pp1_directive_in_ns",
        );
    }
    {
        let main = "namespace A {\n#include \"m.h\"\n}\nnamespace dst {}\n";
        let u = parse_with_header_units(main, &[("m.h", "int x;\n")]);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_refuse(
            &u,
            "dst",
            dst,
            &cf,
            NsViewError::NotPlainText(a),
            "-layout:plain-text",
            "rehome_pp1_include_in_ns",
        );
    }
    {
        // Macro invocation crossing `A`'s extent boundary (expands two namespaces) -> PP1 refuses
        // with `MacroProducedOpening` (`-layout:macro-opening`).
        let src = "\
#define TWO_NS namespace A { int x; } namespace Z { int z; }
TWO_NS
namespace dst {}
";
        let u = parse(src);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let def = u.ast.namespace_def(a).expect("namespace def for A");
        let name_lo = def.name.expect("name span for A").lo;
        let expected = NsViewError::MacroProducedOpening {
            opening: a,
            macro_name: u.i.intern("TWO_NS"),
            site: u.sm.expansion_loc(name_lo),
            spelled: u.sm.spelling_loc(name_lo),
        };
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_refuse(
            &u,
            "dst",
            dst,
            &cf,
            expected,
            "-layout:macro-opening",
            "rehome_pp1_macro_boundary",
        );
    }
    {
        // Complete macro invocation `OPEN_A` inside `A`'s extent is plain text, so PP2 catches
        // redefinition of `OPEN_A` between `A` and `dst`.
        let src = "\
#define OPEN_A namespace A {
OPEN_A
int x;
}
#undef OPEN_A
#define OPEN_A namespace Other {
namespace dst {}
";
        let u = parse(src);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_refuse(
            &u,
            "dst",
            dst,
            &cf,
            NsViewError::MacroStateDiffers(u.i.intern("OPEN_A")),
            "-layout:macro-state",
            "rehome_pp2_open_macro_redef",
        );
    }
    {
        let src = "\
namespace A { int x; }
namespace dst {}
namespace A {
#define LATE 2
int y = LATE;
}
";
        let u = parse(src);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let second_a = u.ast.redecls_of(a).find(|&o| o != a).expect("second opening of A");
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_refuse(
            &u,
            "dst",
            dst,
            &cf,
            NsViewError::NotPlainText(second_a),
            "-layout:plain-text",
            "rehome_pp1_second_opening_directive",
        );
    }

    // 2. PP2: re-home-only view refuses MacroStateDiffers when a macro used inside `A`
    //    or `A`'s own name is redefined between `A` and `dst`; identical redef accepts.
    {
        let src = "\
#define T int
namespace A { void f(T); }
#undef T
#define T long
namespace dst {}
";
        let u = parse(src);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_refuse(
            &u,
            "dst",
            dst,
            &cf,
            NsViewError::MacroStateDiffers(u.i.intern("T")),
            "-layout:macro-state",
            "rehome_pp2_macro_redef",
        );
    }
    {
        let src = "\
namespace A { int x; }
#define A hijacked
namespace dst {}
";
        let u = parse(src);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_refuse(
            &u,
            "dst",
            dst,
            &cf,
            NsViewError::MacroStateDiffers(u.i.intern("A")),
            "-layout:macro-state",
            "rehome_pp2_ns_name_hijacked",
        );
    }
    {
        let src = "\
#define T int
namespace A { void f(T); }
#undef T
#define T int
namespace dst {}
";
        let u = parse(src);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_accept(&u, "dst", dst, &cf, "rehome_pp2_identical_redef");
    }

    // 3. PP3 (preprocessor): moved `__LINE__` outside safe body, moved `__COUNTER__`,
    //    and kept `__LINE__` after cut `A` or paste `dst` all refuse PositionBuiltin.
    for (label, src) in [
        (
            "rehome_pp3_moved_line_sig",
            "namespace A { void f(char (*)[__LINE__]); }\nnamespace dst {}\n",
        ),
        (
            "rehome_pp3_moved_counter",
            "namespace A { constexpr int k = __COUNTER__; }\nnamespace dst {}\n",
        ),
        (
            "rehome_pp3_kept_line_after_cut_and_paste",
            "namespace A {\nint x;\n}\nnamespace dst {}\nnamespace C { void kept(char (*)[__LINE__]); }\n",
        ),
        (
            "rehome_pp3_kept_line_after_paste",
            "namespace dst {\nvoid kept(char (*)[__LINE__]);\n}\nnamespace A {\nint x;\n}\n",
        ),
    ] {
        let u = parse(src);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_refuse(
            &u,
            "dst",
            dst,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            label,
        );
    }

    // 4. PP3 (preprocessor positive controls): kept `__LINE__` strictly before `A` and
    //    `dst`, in a verified safe body or default arg, behind `#line 100`, or moved
    //    `__LINE__` inside a verified safe function body in `A` -> ACCEPTED!
    for (label, src) in [
        (
            "rehome_pp3_kept_line_before",
            "namespace Early { void kept(char (*)[__LINE__]); }\nnamespace A { int x; }\nnamespace dst {}\n",
        ),
        (
            "rehome_pp3_kept_line_safe_body_and_darg",
            "namespace A { int x; }\nnamespace dst {}\nnamespace Late { int b() { return __LINE__; } void d(int l = __LINE__); }\n",
        ),
        (
            "rehome_pp3_kept_line_behind_line_dir",
            "namespace A {\nint x;\n}\nnamespace dst {}\n#line 100\nnamespace Late { void kept(char (*)[__LINE__]); }\n",
        ),
        (
            "rehome_pp3_moved_line_in_safe_body",
            "namespace A { int log() { return __LINE__; } }\nnamespace dst {}\n",
        ),
    ] {
        let u = parse(src);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_accept(&u, "dst", dst, &cf, label);
    }

    // 5. PP3 (compiler builtins): moved `__builtin_LINE()`, `__builtin_COLUMN()`,
    //    `std::source_location::current()`, moved `__PRETTY_FUNCTION__` (confirmed with
    //    live clang++-19!), and kept `__builtin_LINE()` / same-line `__builtin_COLUMN()`
    //    after cut or paste -> REFUSED (`PositionBuiltin`) across all 4 views!
    {
        let before = "\
namespace legacy {
namespace A {
constexpr int pf() { return sizeof(__PRETTY_FUNCTION__); }
void f(char (*)[pf()]);
struct D { friend void f(char (*)[20]); };
}
}
namespace target_long_name {}
";
        let after = "\
namespace legacy {}
namespace target_long_name {
namespace A {
constexpr int pf() { return sizeof(__PRETTY_FUNCTION__); }
void f(char (*)[pf()]);
struct D { friend void f(char (*)[20]); };
}
}
";
        if let (Some(b), Some(a)) = (clang19_f_has_prev(before), clang19_f_has_prev(after)) {
            assert!(
                b && !a,
                "clang-19: rehoming legacy::A into target_long_name must change __PRETTY_FUNCTION__"
            );
        }
        let u = parse(before);
        let a = u.ns("legacy::A");
        let dst = u.ns("target_long_name");
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_refuse(
            &u,
            "target_long_name",
            dst,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            "rehome_pp3_moved_pretty_function",
        );
    }
    for (label, src) in [
        (
            "rehome_pp3_moved_builtin_line",
            "namespace A { void f(char (*)[__builtin_LINE()]); }\nnamespace dst {}\n".to_owned(),
        ),
        (
            "rehome_pp3_moved_builtin_col",
            "namespace A { void f(char (*)[__builtin_COLUMN()]); }\nnamespace dst {}\n".to_owned(),
        ),
        (
            "rehome_pp3_moved_source_location",
            format!(
                "{STD_SOURCE_LOCATION_STUB}namespace A {{ void f(char (*)[std::source_location::current().line()]); }}\nnamespace dst {{}}\n"
            ),
        ),
        (
            "rehome_pp3_kept_builtin_line_after_cut",
            "namespace A {\nint x;\n}\nnamespace dst {}\nnamespace C { void f(char (*)[__builtin_LINE()]); }\n"
                .to_owned(),
        ),
        (
            "rehome_pp3_kept_same_line_col_after_cut",
            "namespace A { int x; } namespace C { void f(char (*)[__builtin_COLUMN()]); }\nnamespace dst {}\n"
                .to_owned(),
        ),
        (
            "rehome_pp3_kept_same_line_col_after_paste",
            "namespace dst { void f(char (*)[__builtin_COLUMN()]); }\nnamespace A { int x; }\n"
                .to_owned(),
        ),
    ] {
        let u = parse(&src);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_refuse(
            &u,
            "dst",
            dst,
            &cf,
            NsViewError::PositionBuiltin,
            "-layout:position-builtin",
            label,
        );
    }

    // 6. PP3 (compiler builtins positive controls) + plain rehome + no-op rehome -> ACCEPTED!
    {
        let src = "\
void early_line(char (*)[__builtin_LINE()]);
void early_col(char (*)[__builtin_COLUMN()]); namespace A { int x; }
namespace dst { int y; }
#line 100
namespace Late {
void late_line(char (*)[__builtin_LINE()]);
void late_col(char (*)[__builtin_COLUMN()]);
}
";
        let u = parse(src);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let cf = NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst))], ..Default::default() };
        assert_all_four_views_accept(&u, "dst", dst, &cf, "rehome_pp3_compiler_positive_controls");
    }
    {
        // No-op rehome (direct or last-entry-wins back to original parent `::`) moves no text,
        // so directives and `__LINE__` inside `A` do not trigger refusals.
        let src = "\
namespace A {
#define STAY 1
void f(char (*)[__LINE__]);
}
namespace dst {}
";
        let u = parse(src);
        let a = u.ns("A");
        let dst = u.ns("dst");
        let tu = NsRef::Real(u.ast.tu);
        let cf_direct_noop = NsCounterfactual { rehome_ns: &[(a, tu)], ..Default::default() };
        assert_all_four_views_accept(&u, "dst", dst, &cf_direct_noop, "rehome_direct_noop");
        let cf_last_wins_noop =
            NsCounterfactual { rehome_ns: &[(a, NsRef::Real(dst)), (a, tu)], ..Default::default() };
        assert_all_four_views_accept(&u, "dst", dst, &cf_last_wins_noop, "rehome_last_wins_noop");
    }
}

/// Negative twin B1 for the WP-4177 safe-body `__LINE__` exemption
/// (`is_safe_kept_hazard`, spec/ast.md §4.3.1): `g`'s body instantiates
/// `X<__LINE__>`, injecting `friend void f(char (*)[N])`. Cutting the
/// multi-line `struct M` out of `namespace A` shifts `g`'s line number so
/// `D`'s `friend void f(char (*)[4])` changes from `Bound` to `Introduces`
/// in clang 19. The exemption stays sound ONLY because the friend view
/// refuses templated candidates / named values (`-F:templated` / `-F:candidate`);
/// relaxing that refusal must trip this test.
#[test]
fn wp_4177_safe_kept_line_depends_on_friend_refusal() {
    let src = "\
template<int N> struct X { friend void f(char (*)[N]) {} };
namespace A { struct M {
}; }
void g() { (void)sizeof(X<__LINE__>); }
struct D { friend void f(char (*)[4]); };
namespace B { }
";
    let u = parse(src);
    let a = u.ns("A");
    let b = u.ns("B");
    let m = u.ast.members(a).next().expect("struct M");
    let d_rec = u.decl("", "D");
    let fr = u
        .friends()
        .into_iter()
        .find(|&f| u.ast.decls.get(f).ctx() == Some(d_rec))
        .expect("D's friend");
    let cf = NsCounterfactual {
        add: &[(NsRef::Real(b), m)],
        remove: &[(NsRef::Real(a), m)],
        ..Default::default()
    };
    let fv = FriendView::new(&u.ast, &cf).expect("layout accepts safe-body __LINE__");
    let err = fv.binding(fr, None).expect_err(
        "B1: D's friend must be refused (-F:templated / -F:candidate) so safe-body __LINE__ stays sound",
    );
    assert!(
        matches!(err.why, "-F:candidate" | "-F:templated" | "-F:template-candidate"),
        "B1: expected friend refusal (-F:candidate / -F:templated), got {err:?}",
    );
}

/// `[dcl.fct.default]/4` (WP-4770): `FriendView::binding` refuses when a
/// carried friend would redeclare a kept friend specifying a default argument
/// (or when a carried friend specifying a default argument would redeclare a
/// kept declaration), while keeping non-friend default-arg declarations and
/// distinct-signature overloads accepted.
#[test]
fn wp4770_friend_default_arg_redecl_refused_in_friend_view() {
    let find_friend = |u: &Unit, ns_name: &str, class_name: &str| {
        let rec = u.decl(ns_name, class_name);
        u.friends()
            .into_iter()
            .find(|&f| u.ast.decls.get(f).ctx() == Some(rec))
            .expect("friend decl")
    };

    // 1. Carried non-default friend onto kept friend definition with default arg -> refuse.
    let u1 = parse(
        "namespace D { struct S { friend void f(int); }; }\n\
         namespace N { struct K { friend void f(int = 0) {} }; }\n",
    );
    let s1 = u1.decl("D", "S");
    let cf1 = NsCounterfactual {
        add: &[(NsRef::Real(u1.ns("N")), s1)],
        remove: &[(NsRef::Real(u1.ns("D")), s1)],
        ..Default::default()
    };
    let fv1 = FriendView::new(&u1.ast, &cf1).unwrap();
    assert_eq!(fv1.binding(find_friend(&u1, "D", "S"), None).unwrap_err().why, "-F:candidate");

    // 2. Carried friend definition with default arg onto kept non-friend / friend -> refuse.
    for n_body in ["void f(int);", "struct K { friend void f(int); };"] {
        let src = format!(
            "namespace D {{ struct S {{ friend void f(int = 0) {{}} }}; }}\n\
             namespace N {{ {n_body} }}\n"
        );
        let u = parse(&src);
        let s = u.decl("D", "S");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(u.ns("N")), s)],
            remove: &[(NsRef::Real(u.ns("D")), s)],
            ..Default::default()
        };
        let fv = FriendView::new(&u.ast, &cf).unwrap();
        assert_eq!(fv.binding(find_friend(&u, "D", "S"), None).unwrap_err().why, "-F:candidate");
    }

    // 3. Control: kept non-friend with default arg + carried non-default friend -> Bound.
    let u3 = parse(
        "namespace D { struct S { friend void f(int); }; }\n\
         namespace N { void f(int = 0); }\n",
    );
    let s3 = u3.decl("D", "S");
    let cf3 = NsCounterfactual {
        add: &[(NsRef::Real(u3.ns("N")), s3)],
        remove: &[(NsRef::Real(u3.ns("D")), s3)],
        ..Default::default()
    };
    let fv3 = FriendView::new(&u3.ast, &cf3).unwrap();
    assert!(matches!(
        fv3.binding(find_friend(&u3, "D", "S"), None),
        Ok(FriendAnswer::Bound { .. })
    ));

    // 4. Control: carried friend with default arg into N with only distinct overload -> Introduces.
    let u4 = parse(
        "namespace D { struct S { friend void f(int = 0) {} }; }\n\
         namespace N { void f(long); }\n",
    );
    let s4 = u4.decl("D", "S");
    let cf4 = NsCounterfactual {
        add: &[(NsRef::Real(u4.ns("N")), s4)],
        remove: &[(NsRef::Real(u4.ns("D")), s4)],
        ..Default::default()
    };
    let fv4 = FriendView::new(&u4.ast, &cf4).unwrap();
    assert!(matches!(
        fv4.binding(find_friend(&u4, "D", "S"), None),
        Ok(FriendAnswer::Introduces { .. })
    ));
}

/// `[dcl.fct.default]/4` (WP-4775): `FriendView::binding` `arm_qf` accepts a
/// qualified friend `friend void N::f(int);` on the identity view, and
/// refuses `-F:candidate` when `D::S { friend void f(int = 0) {} };` is added
/// or moved into `N`.
#[test]
fn wp4775_arm_qf_friend_default_arg_refused() {
    let u = parse(
        "namespace N { void f(int); }\n\
         namespace D { struct S { friend void f(int = 0) {} }; }\n\
         namespace Z { struct X { friend void N::f(int); }; }\n",
    );
    let x_rec = u.decl("Z", "X");
    let x_friend = u
        .friends()
        .into_iter()
        .find(|&f| u.ast.decls.get(f).ctx() == Some(x_rec))
        .expect("X's qualified friend");
    let s_decl = u.decl("D", "S");
    let n_ns = NsRef::Real(u.ns("N"));
    let d_ns = NsRef::Real(u.ns("D"));

    // Identity view: X's qualified friend binds N::f(int).
    let fv_id = FriendView::new(&u.ast, &NsCounterfactual::NONE).unwrap();
    assert!(matches!(fv_id.binding(x_friend, None), Ok(FriendAnswer::Bound { .. })));

    // Add-only D::S into N -> refuses -F:candidate.
    let cf_add = NsCounterfactual { add: &[(n_ns, s_decl)], ..Default::default() };
    let fv_add = FriendView::new(&u.ast, &cf_add).unwrap();
    assert_eq!(fv_add.binding(x_friend, None).unwrap_err().why, "-F:candidate");

    // Move D::S from D into N -> refuses -F:candidate.
    let cf_move = NsCounterfactual {
        add: &[(n_ns, s_decl)],
        remove: &[(d_ns, s_decl)],
        ..Default::default()
    };
    let fv_move = FriendView::new(&u.ast, &cf_move).unwrap();
    assert_eq!(fv_move.binding(x_friend, None).unwrap_err().why, "-F:candidate");
}
