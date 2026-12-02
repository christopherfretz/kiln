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
use kiln_ast::ns_lookup::{NewNs, NsCounterfactual, NsRef, view_steps, view_tally};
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
            if name.starts_with("+F:") {
                *arms.entry(name).or_default() += count;
            }
        }
    }
}

fn show_tally(t: &Tally) -> String {
    t.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", ")
}

// ======================= review probes =======================

fn decl_by_tok(u: &Unit, tok: &str) -> DeclId {
    let mut best: Option<(DeclId, usize)> = None;
    for d in u.ast.decls.ids() {
        let k = u.ast.decls.get(d).kind();
        if matches!(k, DeclKind::Friend | DeclKind::TranslationUnit | DeclKind::Namespace) {
            continue;
        }
        if u.ast.decl_extent(d).is_some_and(|e| {
            e.full.is_valid() && u.sm.span_text(e.full).is_some_and(|t| t.contains(tok))
        }) {
            let len = u.ast.decl_extent(d).map(|e| e.full.hi.to_raw() - e.full.lo.to_raw()).unwrap() as usize;
            // outermost namespace member containing tok
            if u.anchor(d) == d && best.is_none_or(|(_, l)| len > l) {
                best = Some((d, len));
            }
        }
    }
    best.unwrap_or_else(|| panic!("no decl {tok}")).0
}

fn friend_by_tok(u: &Unit, tok: &str) -> DeclId {
    u.friends()
        .into_iter()
        .find(|&f| u.friend_token(f).as_deref() == Some(tok))
        .unwrap_or_else(|| panic!("no friend {tok}"))
}

/// moves: (decl token, from ns path, to ns path); to == "-" means remove only.
fn probe(name: &str, src: &str, moves: &[(&str, &str, &str)], ftok: &str, as_if: Option<(bool, &[&str])>) {
    let u = parse(src);
    let mut add = Vec::new();
    let mut remove = Vec::new();
    for &(t, from, to) in moves {
        let d = decl_by_tok(&u, t);
        remove.push((NsRef::Real(u.ns(from)), d));
        if to != "-" {
            add.push((NsRef::Real(u.ns(to)), d));
        }
    }
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    let fr = friend_by_tok(&u, ftok);
    let syms = as_if.map(|(g, p)| u.as_if_syms(g, p));
    let ai = syms.as_ref().map(|(g, p)| AsIf { global: *g, path: p });
    let fv = match FriendView::new(&u.ast, &cf) { Ok(f) => f, Err(e) => { println!("=== {name}\n  cf invalid: {e:?}"); return; } };
    view_tally();
    let ans = fv.binding(fr, ai);
    let used: Vec<_> = view_tally().into_iter().filter(|(k, _)| k.starts_with("+F") || k.starts_with("-F") || k.starts_with("-C") || k.starts_with("-A")).collect();
    let ans_s = match &ans {
        Ok(FriendAnswer::Bound { rule, entity, declared_before, ns, .. }) => format!(
            "Bound{{{rule:?}, entity={:?} in {:?}, {declared_before:?}, ns={:?}}}",
            u.decl_text(*entity), u.ns_path(enclosing_ns(&u.ast, *entity)), u.ns_ref_path(*ns)
        ),
        other => format!("{other:?}"),
    };
    println!("=== {name}\n  view: {ans_s}  tally={used:?}");
    if let Some(srcs) = moved_sources_for_friend(&u, &cf, fr, ai) {
        for (i, s) in srcs.iter().enumerate() {
            let m = parse_raw(s, true);
            let mf = m.friends().into_iter().find(|&f| m.friend_token(f).as_deref() == Some(ftok));
            let b = mf.map(|f| m.ast.friend_binding(f));
            let bt = b.and_then(|b| b.bound).map(|d| (m.decl_text(d), m.ns_path(enclosing_ns(&m.ast, d))));
            println!("  P'{i}: introduces={:?} bound={bt:?} rule={:?} errors={:?}", b.map(|b| b.introduces), b.map(|b| b.rule), m.errors.iter().map(|e| &e.1).collect::<Vec<_>>());
        }
    } else {
        println!("  (no moved sources)");
    }
    let mut stats = FriendHarnessStats::default();
    let (mut arms, mut refusals) = (Tally::new(), Tally::new());
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert_friend_view_matches_move(&u, &cf, fr, ai, &mut stats, &mut arms, &mut refusals);
    }));
    match r {
        Ok(()) => println!("  harness: ok {stats:?}"),
        Err(e) => {
            let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned())).unwrap_or_default();
            println!("  harness: MISMATCH: {}", msg.lines().next().unwrap_or(""));
        }
    }
}

#[test]
fn rev_probes() {
    // a. written qualifier rebinds at destination
    probe("a qual rebinds", "namespace N { void k(int); }
        namespace X { namespace N { void k(int); } }
        namespace A { struct /*c*/ C { friend /*f1*/ void N::k(int); }; }",
        &[("/*c*/", "A", "X")], "/*f1*/", None);
    // b. as_if to namespace with inline child holding target
    probe("b as_if inline child", "namespace Z { int /*z*/ z; }
        namespace N { inline namespace I { void f(int); } }
        namespace A { struct C { friend /*f1*/ void f(int); }; }",
        &[("/*z*/", "Z", "A")], "/*f1*/", Some((true, &["N"])));
    // c. as_if leading :: empty path
    probe("c as_if ::", "void f(int);
        namespace Z { int /*z*/ z; }
        namespace A { struct C { friend /*f1*/ void f(int); }; }",
        &[("/*z*/", "Z", "A")], "/*f1*/", Some((true, &[])));
    // d. using-directive in Q (qualified friend)
    probe("d2 directive in Q as_if", "namespace Z { int /*z*/ z; }
        namespace M { void f(int); }
        namespace Q { using namespace M; }
        namespace A { struct C { friend /*f1*/ void f(int); }; }",
        &[("/*z*/", "Z", "A")], "/*f1*/", Some((true, &["Q"])));
    // e. parameter type moved away
    probe("e param type moved", "namespace B { }
        namespace A { struct /*t*/ T {}; struct C { friend /*f1*/ void f(T*); }; void f(T*); }",
        &[("/*t*/", "A", "B")], "/*f1*/", None);
    // f. class moved, param type is a sibling class left behind
    probe("f class moved, param left", "namespace B { }
        namespace A { struct T {}; struct /*c*/ C { friend /*f1*/ void f(T*); }; }",
        &[("/*c*/", "A", "B")], "/*f1*/", None);
    // g. UT0 with template via inline namespace
    probe("g UT0 inline", "namespace Z { int /*z*/ z; }
        namespace A { inline namespace I { template<class U> void h(U); } struct C { template<class U> friend /*f1*/ void h(U); }; }",
        &[("/*z*/", "Z", "A")], "/*f1*/", None);
    // h. UT0 with template via using-declaration
    probe("h UT0 using", "namespace D { template<class U> void h(U); }
        namespace Z { int /*z*/ z; }
        namespace A { struct /*c*/ C { template<class U> friend /*f1*/ void h(U); }; } namespace B { using D::h; }",
        &[("/*c*/", "A", "B")], "/*f1*/", None);
    // i. later same-signature declaration in destination
    probe("i later same-sig in dest", "namespace A { struct /*c*/ C { friend /*f1*/ void f(int); }; }
        namespace B { void f(int); }",
        &[("/*c*/", "A", "B")], "/*f1*/", None);
    // j. qualified friend whose target moves away
    probe("j qual target moves", "namespace N { void /*k*/ k(int); }
        namespace M { }
        namespace A { struct C { friend /*f1*/ void N::k(int); }; }",
        &[("/*k*/", "N", "M")], "/*f1*/", None);
    // k. qualified friend whose target moves into an inline child of Q
    probe("k qual target to inline child", "namespace N { inline namespace I { } }
        namespace M { void /*k*/ k(int); }
        namespace A { struct C { friend /*f1*/ void k(int); }; }",
        &[("/*k*/", "M", "N::I")], "/*f1*/", Some((true, &["N"])));
    // l. hidden friend only ADL finds, redeclared by a moved class
    probe("l hidden friend", "namespace A { struct S {}; struct C { friend /*f0*/ void f(S); }; }
        namespace B { struct S {}; }
        namespace A { struct /*d*/ D { friend /*f1*/ void f(S); }; }",
        &[("/*d*/", "A", "B")], "/*f1*/", None);
    // m. friend nested class in moved class
    probe("m nested class", "namespace A { struct /*o*/ O { struct C { friend /*f1*/ void f(int); }; }; }
        namespace B { void f(int); }",
        &[("/*o*/", "A", "B")], "/*f1*/", None);
    // n. as_if non-global, namespace first declared after the friend
    probe("n as_if later ns", "namespace Z { int /*z*/ z; }
        namespace A { struct C { friend /*f1*/ void f(int); }; }
        namespace B { void f(int); }",
        &[("/*z*/", "Z", "A")], "/*f1*/", Some((false, &["B"])));
    // o. added class named N shadows the namespace qualifier (kept friend)
    probe("o added class shadows qualifier", "namespace N { void k(int); }
        namespace Z { struct /*n*/ N { static void k(int); }; }
        namespace A { struct C { friend /*f1*/ void N::k(int); }; }",
        &[("/*n*/", "Z", "A")], "/*f1*/", None);
    // p. as_if inline child + Q has same key in parent too -> ambiguity
    probe("p as_if N both", "namespace Z { int /*z*/ z; }
        namespace N { void f(int); inline namespace I { void /*g*/ f(char); } }
        namespace A { struct C { friend /*f1*/ void f(int); }; }",
        &[("/*z*/", "Z", "A")], "/*f1*/", Some((true, &["N"])));
    // q. moved friend in class, return type rebinds
    probe("q return type rebinds", "typedef int R;
        namespace A { struct /*c*/ C { friend /*f1*/ R f(int); }; }
        namespace B { typedef char R; int f(int); }",
        &[("/*c*/", "A", "B")], "/*f1*/", None);
    // r. as_if non-global first component is the class's own enclosing namespace name via chain
    probe("r as_if nested path", "namespace Z { int /*z*/ z; }
        namespace P { namespace Q { void f(int); } struct C { friend /*f1*/ void f(int); }; }",
        &[("/*z*/", "Z", "P")], "/*f1*/", Some((false, &["Q"])));
    // s. U arm: candidate is a later kept friend in another class (both kept), friend moved before it
    probe("s two friends", "namespace B { }
        namespace A { struct /*c*/ C { friend /*f1*/ void f(int); }; struct D { friend /*f2*/ void f(int); }; }",
        &[("/*c*/", "A", "B")], "/*f2*/", None);
    // t. QF to friend-only entity where hidden friend's class moves away
    probe("t qual hidden friend moves", "namespace N { struct /*a*/ A { friend /*f0*/ void k(int); }; }
        namespace M { }
        namespace X { struct B { friend /*f1*/ void N::k(int); }; }",
        &[("/*a*/", "N", "M")], "/*f1*/", None);
    // u. QF: Q has a function of the name with different key + variable of the name
    probe("u extern C candidate", "namespace Z { int /*z*/ z; }
        namespace N { extern \"C\" void ec(int); }
        namespace A { struct C { friend /*f1*/ void N::ec(int); }; }",
        &[("/*z*/", "Z", "A")], "/*f1*/", None);
}

#[test]
fn rev_probes2() {
    probe("v extern C block friend, class moved out", "namespace B { }
        namespace A { extern \"C\" { struct /*c*/ C { friend /*f1*/ void f(int); }; } }",
        &[("/*c*/", "A", "B")], "/*f1*/", None);
    probe("v2 extern C block friend kept", "namespace Z { int /*z*/ z; }
        namespace Y { extern \"C\" void f(int); }
        namespace A { extern \"C\" { struct C { friend /*f1*/ void f(int); }; } }",
        &[("/*z*/", "Z", "A")], "/*f1*/", None);
    probe("w kept friend, kept match before, added class carries same key", "namespace Z { struct /*d*/ D { friend void f(int); }; }
        namespace A { void f(int); struct C { friend /*f1*/ void f(int); }; }",
        &[("/*d*/", "Z", "A")], "/*f1*/", None);
    probe("x QF moved friend, target in dest first opening", "namespace B { void f(int); }
        namespace A { struct /*c*/ C { friend /*f1*/ void B::f(int); }; }
        namespace B { }",
        &[("/*c*/", "A", "B")], "/*f1*/", None);
    probe("y as_if moved class, target kept in frozen prefix", "namespace Q { void f(int); }
        namespace B { }
        namespace A { struct /*c*/ C { friend /*f1*/ void f(int); }; }",
        &[("/*c*/", "A", "B")], "/*f1*/", Some((true, &["Q"])));
    probe("z U: target moved into friend's namespace", "namespace A { struct C { friend /*f1*/ void f(int); }; }
        namespace M { void /*g*/ f(int); }",
        &[("/*g*/", "M", "A")], "/*f1*/", None);
    probe("z2 U: friend param type is a class moved together", "namespace B { void f(int); }
        namespace A { struct /*t*/ T {}; struct /*c*/ C { friend /*f1*/ void f(T*); }; }",
        &[("/*t*/", "A", "B"), ("/*c*/", "A", "B")], "/*f1*/", None);
    probe("z3 U: class moved, B has typedef of same type", "struct S0 {};
        namespace B { typedef S0 T; void f(T); }
        namespace A { struct /*c*/ C { friend /*f1*/ void f(S0); }; }",
        &[("/*c*/", "A", "B")], "/*f1*/", None);
    probe("z4 as_if non-global head is namespace of class itself", "namespace Z { int /*z*/ z; }
        namespace A { void f(int); struct C { friend /*f1*/ void f(int); }; }",
        &[("/*z*/", "Z", "A")], "/*f1*/", Some((false, &["A"])));
    probe("z5 as_if head shadowed by later inner namespace", "namespace Z { int /*z*/ z; }
        namespace B { void f(int); }
        namespace A { struct C { friend /*f1*/ void f(int); }; namespace B { void f(int); } }",
        &[("/*z*/", "Z", "A")], "/*f1*/", Some((false, &["B"])));
    probe("z6 as_if head: class moved into ns where head rebinds", "namespace B { void f(int); }
        namespace X { namespace B { void f(int); } }
        namespace A { struct /*c*/ C { friend /*f1*/ void f(int); }; }",
        &[("/*c*/", "A", "X")], "/*f1*/", Some((false, &["B"])));
}

fn wall(n: usize) -> (u128, u64) {
    let mut src = String::from("namespace A { void f(int); ");
    for i in 0..n {
        let _ = write!(src, "struct C{i} {{ friend bool operator==(const C{i}&, const C{i}&); }}; ");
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
    let _ = view_steps();
    let t = std::time::Instant::now();
    for &fr in &friends {
        let _ = fv.binding(fr, None);
    }
    (t.elapsed().as_micros(), view_steps())
}

#[test]
fn rev_wall_scaling() {
    for n in [500usize, 2000, 8000] {
        let (us, steps) = wall(n);
        println!("n={n} wall={us}us steps={steps}");
    }
}

#[test]
fn rev_probes3() {
    probe("R1 as_if: signature names read in Q", "namespace Z { int /*z*/ z; }
        struct S0 {};
        namespace A { void f(S0); void f(char); typedef char S0; }
        namespace B { struct C { friend /*f1*/ void f(S0); }; }",
        &[("/*z*/", "Z", "B")], "/*f1*/", Some((true, &["A"])));
    probe("R1b as_if NotFound but binds", "namespace Z { int /*z*/ z; }
        struct S0 {};
        namespace A { void f(char); typedef char S0; }
        namespace B { struct C { friend /*f1*/ void f(S0); }; }",
        &[("/*z*/", "Z", "B")], "/*f1*/", Some((true, &["A"])));
    probe("R2 as written: type added to Q", "struct T {};
        namespace A { void f(T); void f(char); }
        namespace Z { typedef char /*t*/ T; }
        namespace B { struct /*c*/ C { friend /*f1*/ void A::f(T); }; }
        namespace B2 { }",
        &[("/*t*/", "Z", "A"), ("/*c*/", "B", "B2")], "/*f1*/", None);
}

#[test]
fn rev_probes4() {
    probe("R2b as written: type added to Q", "struct T {};
        namespace A { void f(::T); void f(char); }
        namespace Z { typedef char /*t*/ T; }
        namespace B { struct /*c*/ C { friend /*f1*/ void A::f(T); }; }
        namespace B2 { }",
        &[("/*t*/", "Z", "A"), ("/*c*/", "B", "B2")], "/*f1*/", None);
    probe("R2d as written: type added to Q, typedef candidate", "struct T {}; typedef T U;
        namespace A { void f(U); void f(char); }
        namespace Z { typedef char /*t*/ T; }
        namespace B { struct /*c*/ C { friend /*f1*/ void A::f(T); }; }
        namespace B2 { }",
        &[("/*t*/", "Z", "A"), ("/*c*/", "B", "B2")], "/*f1*/", None);
    probe("R2e as written: class moved into Q's child; qualifier names", "struct T {};
        namespace A { void f(T); void f(char); namespace In { typedef char T; } }
        namespace B { struct /*c*/ C { friend /*f1*/ void A::f(T); }; }",
        &[("/*c*/", "B", "A::In")], "/*f1*/", None);
    probe("R1-none as_if with NONE-like view", "struct S0 {};
        namespace A { void f(S0); void f(char); typedef char S0; }
        namespace B { struct C { friend /*f1*/ void f(S0); }; }
        namespace Z { int /*z*/ z; }",
        &[("/*z*/", "Z", "B")], "/*f1*/", Some((true, &["A"])));
}
