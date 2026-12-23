//! COUNTING PROBE (WP-5745), never part of the product: for every key with
//! an entry that was skipped, or that nobody can tell was not skipped, the
//! three classes of the count and what a client needs to decide whether an
//! edit can reach the key. Printed after the key blocks, in key order.
//!
//! ```text
//! keys  live-key=<i> skipped=<n|?> unrecorded=<n> unknown=<n|?> arms=<n> kind=<kind> outcome=<o> cert=<0|1|none> reasons=<word>:<n>,... at=<pos> key=<text>
//! keys  live-key=<i> pattern-files=[<string>,...]
//! keys  live-key=<i> argument-files=[<string>,...]
//! keys  live-key=<i> namespaces=[<string>,...] incomplete=<reason,...|->
//! keys  live-key=<i> skipped-arm=<root index> lookups=<n> reason=<reason>
//! ```
//!
//! The strings are JSON strings. A builtin type counts as the file
//! `<builtin>`, a declaration without a position as `<no-location>`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use kiln_source::fx::FxHashSet;
use kiln_source::{Loc, SourceManager};

use super::skipped::{ProbeIdentity, reasons};
use super::{RootTag, SubstKeyId, SubstKind, SubstOutcome, WrittenRefId, WrittenRefs};
use crate::QualType;
use crate::assoc::associated_entities;
use crate::consts::{ConstValue, PtrBase, Scalar};
use crate::diag_names::DiagNames;
use crate::ids::{ArgListId, ConstValueId, DeclId, TemplateNameId, TypeId};
use crate::types::{ArgView, TemplateName, TypeNames, TypeView};

/// The declarations the arguments of a key name, at any depth, and the
/// namespaces argument-dependent lookup associates with them.
#[derive(Default)]
struct Reached {
    decls: BTreeSet<DeclId>,
    namespaces: BTreeSet<DeclId>,
    incomplete: BTreeSet<String>,
    builtin: bool,
    types: FxHashSet<TypeId>,
}

impl Reached {
    fn decl(&mut self, ast: &crate::Ast, d: DeclId) {
        let mut cur = Some(d);
        while let Some(d) = cur {
            if matches!(
                ast.decls.get(d).kind(),
                crate::decl::DeclKind::Namespace | crate::decl::DeclKind::TranslationUnit
            ) || !self.decls.insert(ast.first(d))
            {
                return;
            }
            if let Some((_, info)) = ast.spec_info(d) {
                self.decl(ast, info.template);
                self.args(ast, info.args, false);
            }
            cur = ast.decls.get(d).ctx();
        }
    }

    fn args(&mut self, ast: &crate::Ast, args: ArgListId, adl: bool) {
        for &a in ast.types.args(ast.types.canonical_args(args)) {
            match a.view() {
                ArgView::Type(t) => {
                    self.ty(ast, t);
                    if adl {
                        self.adl(ast, t);
                    }
                }
                ArgView::Value { ty, value } => {
                    self.ty(ast, ty);
                    if adl {
                        self.adl(ast, ty);
                    }
                    self.value(ast, value);
                }
                ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                    self.template(ast, n, adl);
                }
                ArgView::Pack(inner) => self.args(ast, inner, adl),
                ArgView::Null | ArgView::Expr { .. } | ArgView::Profile(_) => {}
            }
        }
    }

    fn adl(&mut self, ast: &crate::Ast, t: QualType) {
        let set = associated_entities(ast, t);
        self.namespaces.extend(set.namespaces.iter().copied());
        self.incomplete.extend(set.incomplete_reasons().iter().map(|r| format!("{r:?}")));
    }

    fn template(&mut self, ast: &crate::Ast, mut n: TemplateNameId, adl: bool) {
        for _ in 0..16 {
            match ast.types.template_name_view(n) {
                TemplateName::Template(d) => {
                    self.decl(ast, d);
                    if adl {
                        self.namespaces.extend(ast.innermost_namespace(d));
                    }
                    return;
                }
                TemplateName::Qualified { underlying, .. } => n = underlying,
                _ => return,
            }
        }
    }

    fn value(&mut self, ast: &crate::Ast, c: ConstValueId) {
        match ast.consts.get(c) {
            ConstValue::Scalar(Scalar::Pointer { base, .. }) => match base {
                PtrBase::Decl(d) | PtrBase::Function(d) | PtrBase::Temporary(d) => {
                    self.decl(ast, d);
                }
                PtrBase::Const(inner) => self.value(ast, inner),
                PtrBase::TypeInfo(t) => self.ty(ast, t),
                _ => {}
            },
            ConstValue::Scalar(Scalar::MemberPtr { member, .. }) => self.decl(ast, member),
            ConstValue::Scalar(_) => {}
            ConstValue::Aggregate(img) => {
                for rel in img.relocs {
                    self.value(ast, rel.value);
                }
            }
        }
    }

    fn ty(&mut self, ast: &crate::Ast, q: QualType) {
        let mut stack = vec![q.ty()];
        while let Some(t) = stack.pop() {
            if !self.types.insert(t) {
                continue;
            }
            match ast.types.view(t) {
                TypeView::Builtin(_) | TypeView::BitInt { .. } => self.builtin = true,
                TypeView::Record(d) | TypeView::Enum(d) => self.decl(ast, d),
                TypeView::InjectedClassName { pattern, .. } => self.decl(ast, pattern),
                TypeView::Pointer(x)
                | TypeView::LValueRef(x)
                | TypeView::RValueRef(x)
                | TypeView::IncompleteArray(x)
                | TypeView::Paren(x)
                | TypeView::Complex(x)
                | TypeView::Atomic(x)
                | TypeView::ExtQual { base: x, .. }
                | TypeView::PackExpansion { pattern: x, .. }
                | TypeView::Typedef { underlying: x, .. }
                | TypeView::Using { underlying: x, .. }
                | TypeView::Elaborated { named: x, .. }
                | TypeView::SubstTemplateTypeParm { replacement: x, .. }
                | TypeView::Vector { elem: x, .. }
                | TypeView::VariableArray { elem: x, .. }
                | TypeView::DependentSizedArray { elem: x, .. }
                | TypeView::DependentVector { elem: x, .. }
                | TypeView::DependentAddrSpace { pointee: x, .. }
                | TypeView::Decltype { underlying: x, .. }
                | TypeView::Attributed { equivalent: x, .. }
                | TypeView::Decayed { adjusted: x, .. } => stack.push(x.ty()),
                TypeView::ConstantArray(a) => stack.push(a.elem.ty()),
                TypeView::QualifiedArray { base, .. } => stack.push(base),
                TypeView::MemberPointer { pointee, class } => {
                    stack.push(pointee.ty());
                    stack.push(class);
                }
                TypeView::Function(p) => {
                    stack.push(p.ret().ty());
                    stack.extend(ast.types.params(&p).iter().map(|x| x.ty()));
                }
                TypeView::TemplateSpecialization { name, args, underlying, .. } => {
                    self.template(ast, name, false);
                    self.args(ast, args, false);
                    stack.extend(underlying.map(|u| u.ty()));
                }
                _ => {}
            }
        }
    }
}

/// Whether the constraints of `d` can be substituted with the arguments of
/// an enclosing template, outside a satisfaction check with its own: a
/// friend, or a member of a templated class.
fn in_enclosing_template(ast: &crate::Ast, d: DeclId) -> bool {
    if ast.decls.get(d).kind() == crate::decl::DeclKind::Concept {
        return false;
    }
    if ast.redecls_of(d).any(|r| crate::ns_lookup::is_friend_decl(ast, r)) {
        return true;
    }
    let mut cur = ast.decls.get(d).ctx();
    while let Some(c) = cur {
        if ast.spec_info(c).is_some()
            || ast.described_template(c).is_some()
            || ast.partial_spec_info(c).is_some()
        {
            return true;
        }
        cur = ast.decls.get(c).ctx();
    }
    false
}

fn json(items: impl IntoIterator<Item = String>, out: &mut String) {
    out.push('[');
    for (i, s) in items.into_iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        out.push('"');
        for c in s.chars() {
            match c {
                '"' | '\\' => {
                    out.push('\\');
                    out.push(c);
                }
                c if (c as u32) < 0x20 => {
                    let _ = write!(out, "\\u{:04x}", c as u32);
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }
    out.push(']');
}

/// The files of every declaration of `decls`: where the name stands, for a
/// macro where the outermost expansion stands.
fn files(
    ast: &crate::Ast,
    sm: &SourceManager,
    decls: impl IntoIterator<Item = DeclId>,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for d in decls {
        for r in ast.redecls_of(d) {
            let loc = sm.expansion_loc(ast.decls.get(r).loc());
            out.insert(match sm.file_and_offset(loc) {
                Some((f, _)) if loc.is_valid() => sm.file_name(f).to_owned(),
                _ => "<no-location>".to_owned(),
            });
        }
    }
    out
}

impl WrittenRefs {
    /// Notes the lookups a key's scope ran: `looked` are the occurrences
    /// that were looked up for every element they stand for, `misses` the
    /// charges of a recording site that had its result and no entry.
    pub fn probe_note_looked(
        &mut self,
        identity: ProbeIdentity,
        looked: Vec<WrittenRefId>,
        misses: u16,
    ) {
        if misses != 0 || !looked.is_empty() {
            self.subst.probe_looked.entry(identity).or_insert((looked, misses));
        }
    }

    /// Notes why each skipped root slot of a satisfaction key was skipped.
    pub fn probe_note_arms(&mut self, identity: ProbeIdentity, arms: Vec<(u32, &'static str)>) {
        if !arms.is_empty() {
            self.subst.probe_arms.entry(identity).or_insert(arms);
        }
    }

    /// Why root slot `arm` of a satisfaction key was skipped.
    fn probe_arm_word(&self, ast: &crate::Ast, id: SubstKeyId, arm: usize) -> &'static str {
        let k = self.subst_key(id);
        let why = self
            .subst
            .probe_arms
            .get(&(k.kind, k.template, k.args, k.extra))
            .and_then(|v| v.iter().find(|x| x.0 as usize == arm))
            .map_or("unknown", |x| x.1);
        match why {
            "conjunct-after-unsatisfied" | "disjunct-after-satisfied"
                if in_enclosing_template(ast, k.template) =>
            {
                "unknown(enclosing-arguments)"
            }
            why => why,
        }
    }

    /// `(skipped, unrecorded, unknown)`; `None` for a count nobody knows.
    /// `words` gets the reason words of the first and the last.
    fn probe_classes(
        &self,
        ast: &crate::Ast,
        id: SubstKeyId,
        arms: &[(usize, u32, &'static str)],
        words: &mut BTreeMap<&'static str, usize>,
    ) -> (Option<usize>, usize, Option<usize>) {
        let k = self.subst_key(id);
        let failed = k.outcome != SubstOutcome::Substituted;
        let empty = (Vec::new(), 0);
        let (looked, resolved) =
            self.subst.probe_looked.get(&(k.kind, k.template, k.args, k.extra)).unwrap_or(&empty);
        let mut gap: FxHashSet<WrittenRefId> = FxHashSet::default();
        let mut silent = 0usize;
        let mut charge = |w: WrittenRefId| {
            if looked.contains(&w) {
                gap.insert(w);
            } else {
                silent += 1;
            }
        };
        if k.kind == SubstKind::Deduction {
            self.subst_reach_short(id).iter().for_each(|&w| charge(w));
        } else {
            self.subst_unaccounted_region_entries(ast, id)
                .filter(|(w, ..)| !self.subst_after_failure(id).contains(w))
                .for_each(|(w, ..)| charge(w));
        }
        let named = gap.len();
        let skipped = if failed {
            self.probe_skipped(ast, id).ok().map(|s| {
                let mut n = s.pack;
                words.extend(s.words);
                for (w, _) in s.entries {
                    if k.kind != SubstKind::Deduction && !self.subst_after_failure(id).contains(&w)
                    {
                        continue;
                    }
                    if looked.contains(&w) {
                        gap.insert(w);
                    } else {
                        n += 1;
                        *words.entry("unknown(behind-failure)").or_insert(0) += 1;
                    }
                }
                n
            })
        } else {
            Some(0)
        };
        let unknown = k.unaccounted().map(|n| {
            let rest = usize::from(n).saturating_sub(named);
            rest - rest.saturating_sub(silent).min(usize::from(*resolved))
        });
        let resolved = k.unaccounted().map_or(0, |n| {
            usize::from(n).saturating_sub(named + silent).min(usize::from(*resolved))
        });
        // The place that skipped an arm said how many lookups stood in it.
        let arm_lookups = arms.iter().map(|a| a.1 as usize).sum();
        let by_arm = unknown.map_or(0, |u| u.min(arm_lookups));
        if by_arm == arm_lookups {
            for a in arms.iter().filter(|a| a.1 != 0) {
                *words.entry(a.2).or_insert(0) += a.1 as usize;
            }
        } else if by_arm != 0 {
            *words.entry("unknown").or_insert(0) += by_arm;
        }
        match unknown {
            Some(u) if u > by_arm => *words.entry("unknown").or_insert(0) += u - by_arm,
            _ => {}
        }
        (skipped.map(|s| s + by_arm), gap.len() + resolved, unknown.map(|u| u - by_arm))
    }

    /// ` pattern-files=[...]`: the files of the pattern of a key.
    pub(super) fn probe_pattern_files(
        ast: &crate::Ast,
        sm: &SourceManager,
        kind: SubstKind,
        template: DeclId,
        out: &mut String,
    ) {
        let mut pattern = vec![template, Self::subst_written_decl(ast, template)];
        if kind == SubstKind::PartialMatch
            && let Some((_, p)) = ast.partial_spec_info(template)
        {
            pattern.push(p.template);
        }
        out.push_str(" pattern-files=");
        json(files(ast, sm, pattern), out);
    }

    fn probe_live_body(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        names: &DiagNames<'_>,
        head: &str,
        (kind, template, args, _): ProbeIdentity,
        out: &mut String,
    ) {
        let mut r = Reached::default();
        r.args(ast, args, true);
        // The arguments of an enclosing specialization are arguments too.
        let mut cur = Some(template);
        while let Some(d) = cur {
            if let Some((_, info)) = ast.spec_info(d) {
                r.args(ast, info.args, true);
            }
            cur = ast.decls.get(d).ctx();
        }
        out.push_str(head);
        Self::probe_pattern_files(ast, sm, kind, template, out);
        let _ = write!(out, "\n{head} argument-files=");
        let mut f = files(ast, sm, r.decls.iter().copied());
        if r.builtin {
            f.insert("<builtin>".to_owned());
        }
        json(f, out);
        let _ = write!(out, "\n{head} namespaces=");
        let spelled: BTreeSet<String> = r
            .namespaces
            .iter()
            .map(|&n| {
                if ast.decls.get(n).kind() == crate::decl::DeclKind::TranslationUnit {
                    return "::".to_owned();
                }
                let mut s = String::new();
                names.write_decl_name(n, true, &mut s);
                s
            })
            .collect();
        json(spelled, out);
        out.push_str(" incomplete=");
        if r.incomplete.is_empty() {
            out.push('-');
        }
        out.push_str(&r.incomplete.into_iter().collect::<Vec<_>>().join(","));
        out.push('\n');
    }

    /// The lines of the module's head for every key and every failed
    /// attempt without a key.
    pub(super) fn probe_live_lines(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        names: &DiagNames<'_>,
        headers: &[String],
        certified: &[bool],
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        for (id, k) in self.subst_keys() {
            let i = id.index();
            let arms: Vec<(usize, u32, &'static str)> = if k.kind == SubstKind::Satisfaction {
                self.subst_root(id)
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.tag == RootTag::NotReached)
                    .map(|(n, s)| (n, s.short_circuited_lookups(), self.probe_arm_word(ast, id, n)))
                    .collect()
            } else {
                Vec::new()
            };
            let mut words = BTreeMap::new();
            let (skipped, unrecorded, unknown) = self.probe_classes(ast, id, &arms, &mut words);
            let mut why = reasons(&words);
            if skipped.is_none() || unknown.is_none() {
                why.push_str(if why.is_empty() { "unknown:?" } else { ",unknown:?" });
            } else if why.is_empty() {
                why.push('-');
            }
            let live = skipped != Some(0) || unknown != Some(0) || !arms.is_empty();
            if !live && unrecorded == 0 {
                continue;
            }
            let n = |c: Option<usize>| c.map_or("?".to_owned(), |c| c.to_string());
            let head = format!("keys  live-key={i}");
            let outcome = match k.outcome {
                SubstOutcome::Substituted => "substituted",
                SubstOutcome::Failed => "failed",
                SubstOutcome::Unsatisfied => "unsatisfied",
                SubstOutcome::Rejected => "rejected",
            };
            let _ = writeln!(
                out,
                "{head} skipped={} unrecorded={unrecorded} unknown={} arms={} kind={} outcome={outcome} cert={} reasons={why} at={} key={}",
                n(skipped),
                n(unknown),
                arms.len(),
                k.kind.spelling(),
                u8::from(certified[i]),
                pos(ast.decls.get(k.template).loc()),
                headers[i]
            );
            if live {
                let identity = (k.kind, k.template, k.args, k.extra);
                self.probe_live_body(ast, sm, names, &head, identity, out);
            }
            for (a, l, why) in arms {
                let _ = writeln!(out, "{head} skipped-arm={a} lookups={l} reason={why}");
            }
        }
        let mut seen = FxHashSet::default();
        for a in &self.subst.probe_no_key {
            let Some(count) = self.probe_no_key_count(ast, a) else { continue };
            if !seen.insert(*a) {
                continue;
            }
            let head = format!("keys  live-key=n{}", seen.len() - 1);
            let mut key = String::new();
            Self::write_key_identity(a.identity, ast, names, pos, &mut key);
            let _ = writeln!(
                out,
                "{head} skipped={} unrecorded=0 unknown={} arms=0 kind={} outcome={} cert=none reasons=unknown(no-key):{} at={} key={key}",
                count.map_or("?".to_owned(), |c| c.to_string()),
                if count.is_some() { "0" } else { "?" },
                a.identity.0.spelling(),
                if a.rejected { "rejected" } else { "failed" },
                count.map_or("?".to_owned(), |c| c.to_string()),
                pos(ast.decls.get(a.identity.1).loc()),
            );
            self.probe_live_body(ast, sm, names, &head, a.identity, out);
        }
    }
}
