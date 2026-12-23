//! COUNTING PROBE (WP-5745), never part of the product: one dump line for
//! every key whose substitution failed while entries of its region were not
//! evaluated any more. It reads the tables; it changes no answer, no key and
//! no other line.
//!
//! ```text
//! keys  key=<text> skipped-behind-failure=<n|?> same=<a|?> later=<b|?> pack=<c> kind=<kind> step=<step|-> fail=<reason> cert=<0|1|none> reasons=<word>:<n>,...[ why=<reason>]
//! keys  key=<text> skipped-behind-rejection=<n|?> kind=deduce step=<step> cert=<0|1|none> reasons=<word>:<n>[ why=<reason>]
//! keys  key=<text> relies-on-skipped=1 kind=<kind> cert=1
//! keys  withheld-key=<text> group=<dependent|constant> kind=<kind> reason=<r> unaccounted=<n|none> account=<complete|short> edge=<omitted|kept|-> rows=<all|fields-differ|partial> unmirrored=<n> differ=<n> no-twin=<n> bindings=<n> runs=<n> reader-none=<n> reader=<none|open|both> key-written=<0|1> pattern-files=[<string>,...]
//! keys  withheld-runs=<n> keys=<n> reader-none-keys=<n>
//! keys  skipped-probe-not-counted=<list>
//! ```

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use kiln_source::fx::FxHashSet;
use kiln_source::{Loc, SourceManager};

use super::{
    DeductionStep, FailReason, REF_UNRESOLVED, RegionPart, RegionSpan, SPEC_BUILTIN,
    SUBST_DEPENDENT, SUBST_EXPANDED, SpecRef, SubstKeyId, SubstKind, SubstOutcome, SubstRef,
    WrittenRefId, WrittenRefs,
};
use crate::ids::{ArgListId, DeclId};

/// The identity of a key or of a failed attempt without a key.
pub type ProbeIdentity = (SubstKind, DeclId, ArgListId, u32);

/// A completed run whose key was withheld.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeWithheld {
    /// The arguments are dependent; else the key is a constant evaluation.
    pub dependent: bool,
    /// The branch that withheld it.
    pub reason: &'static str,
    /// `u16::MAX` when the run has no account.
    pub unaccounted: u16,
    /// The caller's edge as this place decides it: `omitted`, `kept`, or
    /// `-` when no caller waits for this scope's close.
    pub edge: &'static str,
    /// The bindings of the lost run.
    pub lost: Vec<SubstRef>,
    /// The lost bindings without an ordinary row made beside them in this
    /// run (what the edge rule of a dependent-argument run asks).
    pub no_twin: usize,
    /// The specializations of the ordinary rows made beside the lost rows.
    pub twins: Vec<DeclId>,
    /// No key scope was open around the run.
    pub alone: bool,
}

/// A failed attempt that committed no key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProbeNoKey {
    pub identity: ProbeIdentity,
    pub rejected: bool,
    /// Its scope held no row, no delegation and no miss: nothing of the
    /// region was evaluated through a name.
    pub no_evidence: bool,
    pub why: &'static str,
}

/// What the lines above do not count, printed once per dump.
pub(super) const NOT_COUNTED: &str = "keys  skipped-probe-not-counted=discarded-statements,mismatch-before-any-substitution,dependent-arguments,\
restored-attempts-without-key,exception-specifications\n";

pub(super) struct Skipped {
    pub(super) entries: Vec<(WrittenRefId, RegionSpan)>,
    pub(super) pack: usize,
    /// The reason word of each of the `pack` entries, with its count.
    pub(super) words: BTreeMap<&'static str, usize>,
}

/// `reasons=<word>:<count>,...`, the counts in the order of the words.
pub(super) fn reasons(words: &BTreeMap<&'static str, usize>) -> String {
    words.iter().map(|(w, n)| format!("{w}:{n}")).collect::<Vec<_>>().join(",")
}

impl WrittenRefs {
    /// Notes the entries of a pack expansion that failed at one element
    /// while further elements were left.
    pub fn probe_note_cut(
        &mut self,
        identity: ProbeIdentity,
        entries: &[(WrittenRefId, &'static str)],
    ) {
        if !entries.is_empty() {
            self.subst.probe_cut.entry(identity).or_insert_with(|| entries.to_vec());
        }
    }

    /// Notes a completed run whose key was withheld.
    pub fn probe_note_withheld(&mut self, identity: ProbeIdentity, run: ProbeWithheld) {
        self.subst.probe_withheld.entry(identity).or_default().push(run);
    }

    /// The bindings of the lost run that have no live ordinary row for the
    /// same name, entity and specialization, and those that have one with
    /// another route, argument-dependent set or naming class only.
    fn probe_unmirrored(
        &self,
        ast: &crate::Ast,
        (_, template, args, _): ProbeIdentity,
        run: &ProbeWithheld,
        live: &HashMap<WrittenRefId, Vec<SpecRef>>,
    ) -> (usize, usize) {
        let mask = !(SUBST_DEPENDENT | SUBST_EXPANDED);
        // The template and the classes around it, as patterns, and the
        // specializations around a member template of one.
        let (mut patterns, mut around) = (vec![template], Vec::new());
        let mut ctx = ast.decls.get(template).ctx();
        while let Some(c) = ctx {
            if ast.spec_info(c).is_some() {
                around.push(c);
            }
            patterns.push(ast.first(ast.described_template(c).unwrap_or(c)));
            ctx = ast.decls.get(c).ctx();
        }
        let own = |spec: DeclId| {
            if run.twins.contains(&spec) || around.contains(&spec) {
                return true;
            }
            // A specialization of a class made from a partial specialization
            // has that one as its pattern, not the primary template.
            let from = match ast.spec_info(spec) {
                Some((_, info)) => [Some(info.template), Some(info.from)],
                None => [ast.instantiated_from(spec), None],
            };
            if !from.into_iter().flatten().any(|p| patterns.contains(&ast.first(p))) {
                return false;
            }
            // The arguments of the nearest specialization around the row.
            let mut cur = Some(spec);
            while let Some(d) = cur {
                if let Some((_, info)) = ast.spec_info(d) {
                    return ast.types.canonical_args(info.args) == args;
                }
                cur = ast.decls.get(d).ctx();
            }
            false
        };
        let (mut none, mut differ) = (0, 0);
        for r in &run.lost {
            let same = |o: &&SpecRef| {
                o.entity == r.entity
                    && o.found == r.found
                    && o.how == r.how
                    && (o.flags ^ r.flags) & SPEC_BUILTIN == 0
                    && own(o.spec)
            };
            let mut rows = live.get(&r.entry).into_iter().flatten().filter(same).peekable();
            if rows.peek().is_none() {
                none += 1;
            } else if !rows.any(|o| {
                o.adl == r.adl
                    && o.udir == r.udir
                    && o.naming_class == r.naming_class
                    && o.routes == r.routes
                    && o.flags & mask == r.flags & mask
            }) {
                differ += 1;
            }
        }
        (none, differ)
    }

    /// One line per withheld key, sorted, and the sums.
    pub(super) fn probe_withheld_lines(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        canon: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
    ) -> Vec<String> {
        let (mut out, mut runs, mut alone_keys) = (Vec::new(), 0, 0);
        let mut live: HashMap<WrittenRefId, Vec<SpecRef>> = HashMap::new();
        for r in self.subst.probe_withheld.values().flatten().flat_map(|w| &w.lost) {
            live.entry(r.entry).or_default();
        }
        for (_, r) in self.specs() {
            if let Some(v) = live.get_mut(&r.entry) {
                v.push(*r);
            }
        }
        for (&identity, v) in &self.subst.probe_withheld {
            let v: Vec<_> = v
                .iter()
                .map(|r| {
                    let n = self.probe_unmirrored(ast, identity, r, &live);
                    let n = (n.0, n.1, r.no_twin, r.lost.len());
                    ((r.dependent, r.reason, r.unaccounted, r.edge, n), r.alone)
                })
                .collect();
            let mut kinds: Vec<_> = v.iter().map(|x| x.0).collect();
            kinds.sort_unstable();
            kinds.dedup();
            runs += v.len();
            alone_keys += usize::from(v.iter().any(|x| x.1));
            let mut key = String::new();
            Self::write_key_identity(identity, ast, canon, pos, &mut key);
            let (kind, template, args, extra) = identity;
            let mut files = String::new();
            Self::probe_pattern_files(ast, sm, kind, template, &mut files);
            for r in kinds {
                let n = v.iter().filter(|x| x.0 == r).count();
                let none = v.iter().filter(|x| x.0 == r && x.1).count();
                let (dependent, reason, unaccounted, edge, n4) = r;
                let (unmirrored, differ, no_twin, bindings) = n4;
                out.push(format!(
                    "keys  withheld-key={key} group={} kind={} reason={reason} unaccounted={} account={} edge={edge} rows={} unmirrored={unmirrored} differ={differ} no-twin={no_twin} bindings={bindings} runs={n} reader-none={none} reader={} key-written={}{files}\n",
                    if dependent { "dependent" } else { "constant" },
                    kind.spelling(),
                    if unaccounted == u16::MAX { "none".to_owned() } else { unaccounted.to_string() },
                    if unaccounted == 0 { "complete" } else { "short" },
                    if unmirrored != 0 { "partial" } else if differ != 0 { "fields-differ" } else { "all" },
                    if none == 0 { "open" } else if none == n { "none" } else { "both" },
                    u8::from(self.subst_key_of(kind, template, args, extra).is_some()),
                ));
            }
        }
        out.sort();
        out.push(format!(
            "keys  withheld-runs={runs} keys={} reader-none-keys={alone_keys}\n",
            self.subst.probe_withheld.len()
        ));
        out
    }

    /// Notes a failed attempt that committed no key.
    pub fn probe_note_no_key(&mut self, attempt: ProbeNoKey) {
        self.subst.probe_no_key.push(attempt);
    }

    /// Whether constraints are checked before the signature is substituted.
    pub fn probe_set_early_constraints(&mut self, early: bool) {
        self.subst.probe_early = early;
    }

    fn probe_deduction_part_open(
        &self,
        span: RegionSpan,
        step: DeductionStep,
        explicit: u16,
        index: u16,
        constraint_failed: bool,
    ) -> bool {
        use DeductionStep as S;
        let next_param = match step {
            S::Explicit | S::Default => index,
            S::Deduce => explicit,
            S::Signature | S::Post => u16::MAX,
        };
        match span.part {
            RegionPart::NttpType | RegionPart::TtpParams | RegionPart::DefaultArg => {
                span.index >= next_param && next_param != u16::MAX
            }
            RegionPart::ParamType | RegionPart::ReturnType => step != S::Post,
            RegionPart::Constraint => {
                !constraint_failed
                    && match step {
                        S::Explicit | S::Deduce | S::Default => true,
                        S::Signature => !self.subst.probe_early,
                        S::Post => false,
                    }
            }
            RegionPart::Explicit => true,
            // [temp.deduct.general]/7: not substituted by deduction.
            _ => false,
        }
    }

    fn probe_spans(&self, ast: &crate::Ast, decl: DeclId, kind: SubstKind) -> Vec<RegionSpan> {
        let mut spans: Vec<RegionSpan> = self
            .subst_region_spans(decl)
            .iter()
            .copied()
            .filter(|s| s.part.belongs_to(kind))
            .collect();
        if kind == SubstKind::Deduction {
            // Default arguments written on other redeclarations.
            for r in ast.redecls_of(decl) {
                for &sp in self.subst_region_spans(r) {
                    if r != decl
                        && sp.part == RegionPart::DefaultArg
                        && sp.lo < sp.hi
                        && !spans
                            .iter()
                            .any(|o| o.part == RegionPart::DefaultArg && o.index == sp.index)
                    {
                        spans.push(sp);
                    }
                }
            }
        }
        spans
    }

    /// The entries of the parts of `decl` that a deduction ending at `extra`
    /// had not finished, without those `bound` has.
    fn probe_deduction_open(
        &self,
        ast: &crate::Ast,
        decl: DeclId,
        extra: u32,
        constraint_failed: bool,
        bound: &FxHashSet<WrittenRefId>,
    ) -> Option<Vec<(WrittenRefId, RegionSpan)>> {
        let step = step_of(extra)?;
        let (explicit, index) = (((extra >> 16) & 0xff) as u16, (extra & 0xffff) as u16);
        let spans = self.probe_spans(ast, decl, SubstKind::Deduction);
        if spans.is_empty() {
            return None;
        }
        let mut seen = FxHashSet::default();
        let mut out = Vec::new();
        for sp in spans {
            if !self.probe_deduction_part_open(sp, step, explicit, index, constraint_failed) {
                continue;
            }
            for i in sp.lo as usize..(sp.hi as usize).min(self.entries.len()) {
                let w = WrittenRefId::from_index(i);
                let e = &self.entries[i];
                let needs = super::subst::region_entry_needs_account(sp.part, e);
                if needs && !bound.contains(&w) && seen.insert(w) {
                    out.push((w, sp));
                }
            }
        }
        Some(out)
    }

    fn probe_bound(&self, id: SubstKeyId, depth: u8, out: &mut FxHashSet<WrittenRefId>) {
        let k = self.subst_key(id);
        out.extend(
            self.subst_rows(id)
                .iter()
                .filter(|r| {
                    r.flags & (SUBST_EXPANDED | SUBST_DEPENDENT) == 0
                        && (r.entity.is_some() || r.flags & (SPEC_BUILTIN | REF_UNRESOLVED) != 0)
                })
                .map(|r| r.entry),
        );
        if depth == 0 {
            return;
        }
        for &d in self.subst_delegations(id) {
            if d.kind == SubstKind::Deduction
                && d.template == k.template
                && d.args == k.args
                && let Some(t) = self.subst_delegation_key(d)
                && t != id
            {
                self.probe_bound(t, depth - 1, out);
            }
        }
    }

    pub(super) fn probe_skipped(
        &self,
        ast: &crate::Ast,
        id: SubstKeyId,
    ) -> Result<Skipped, &'static str> {
        let k = self.subst_key(id);
        let decl = self.subst_region_decl(ast, id);
        let entries = if k.kind == SubstKind::Deduction {
            let mut bound = FxHashSet::default();
            self.probe_bound(id, 4, &mut bound);
            let fail = self.subst_fail(id);
            if let Some(w) = fail.and_then(|f| f.entry) {
                bound.insert(w);
            }
            let constraint = fail.is_some_and(|f| f.reason == FailReason::CONSTRAINT);
            self.probe_deduction_open(ast, decl, k.extra, constraint, &bound).ok_or("no-region")?
        } else {
            if k.unaccounted().is_none() {
                return Err("no-region");
            }
            let spans = self.probe_spans(ast, decl, k.kind);
            let span_of = |w: WrittenRefId| {
                let i = w.index() as u32;
                spans.iter().copied().find(|s| (s.lo..s.hi).contains(&i)).unwrap_or(RegionSpan {
                    lo: 0,
                    hi: 0,
                    part: RegionPart::Args,
                    index: 0,
                })
            };
            // The last run of the not-reached list is the after-failure
            // one; the entries no reason names are the silent ones.
            let mut v: Vec<_> =
                self.subst_after_failure(id).iter().map(|&w| (w, span_of(w))).collect();
            v.extend(
                self.subst_unaccounted_region_entries(ast, id)
                    .filter(|&(_, _, short)| !short)
                    .map(|(w, ..)| (w, span_of(w))),
            );
            v
        };
        let cut = self.subst.probe_cut.get(&(k.kind, k.template, k.args, k.extra));
        let mut words = BTreeMap::new();
        for (w, why) in cut.into_iter().flatten() {
            if !entries.iter().any(|(e, _)| e == w) {
                *words.entry(*why).or_insert(0) += 1;
            }
        }
        Ok(Skipped { entries, pack: words.values().sum(), words })
    }

    /// `(same, later)`: the skipped entries in the same full expression as
    /// the failure, and those further behind; `None` when the failure has no
    /// position or a macro hides the text.
    fn probe_split(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        id: SubstKeyId,
        entries: &[(WrittenRefId, RegionSpan)],
    ) -> Option<(usize, usize)> {
        if entries.is_empty() {
            return Some((0, 0));
        }
        let k = self.subst_key(id);
        let fail = self.subst_fail(id)?;
        if fail.reason == FailReason::CONSTRAINT {
            // The constraints are an expression of their own.
            return Some((0, entries.len()));
        }
        let at = fail.entry?;
        let i = at.index() as u32;
        let spans = self.probe_spans(ast, self.subst_region_decl(ast, id), k.kind);
        let home = spans.iter().find(|s| (s.lo..s.hi).contains(&i))?;
        let mut same = 0;
        for (w, sp) in entries {
            if sp == home && same_expression(sm, self.get(at).range.lo, self.get(*w).range.lo)? {
                same += 1;
            }
        }
        Some((same, entries.len() - same))
    }

    /// The probe lines of every key, by key index.
    pub(super) fn probe_skipped_lines(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        headers: &[String],
        certified: &[bool],
    ) -> Vec<String> {
        let n = headers.len();
        let mut lines = vec![String::new(); n];
        let mut hit = vec![false; n];
        for (id, k) in self.subst_keys() {
            let i = id.index();
            let key = &headers[i];
            let cert = u8::from(certified[i]);
            let kind = k.kind.spelling();
            let step = step_of(k.extra)
                .filter(|_| k.kind == SubstKind::Deduction)
                .map_or("-", DeductionStep::spelling);
            let l = &mut lines[i];
            match k.outcome {
                SubstOutcome::Substituted => {}
                SubstOutcome::Rejected => match self.probe_skipped(ast, id) {
                    Ok(s) if s.entries.is_empty() => {}
                    r => {
                        let _ = write!(l, "keys  key={key} skipped-behind-rejection=");
                        let _ = match &r {
                            Ok(s) => write!(l, "{}", s.entries.len()),
                            Err(_) => write!(l, "?"),
                        };
                        let _ = write!(l, " kind={kind} step={step} cert={cert}");
                        let _ = match r {
                            Ok(s) => {
                                write!(l, " reasons=unknown(behind-rejection):{}", s.entries.len())
                            }
                            Err(why) => write!(l, " reasons=unknown:? why={why}"),
                        };
                        l.push('\n');
                    }
                },
                SubstOutcome::Failed | SubstOutcome::Unsatisfied => {
                    let fail = self.subst_fail(id).map_or("unsatisfied", |f| f.reason.spelling());
                    let tail = format!("kind={kind} step={step} fail={fail} cert={cert}");
                    match self.probe_skipped(ast, id) {
                        Ok(s) if s.entries.is_empty() && s.pack == 0 => {}
                        Ok(s) => {
                            hit[i] = true;
                            let total = s.entries.len() + s.pack;
                            let _ = write!(l, "keys  key={key} skipped-behind-failure={total}");
                            let _ = match self.probe_split(ast, sm, id, &s.entries) {
                                Some((a, b)) => write!(l, " same={a} later={b}"),
                                None => write!(l, " same=? later=?"),
                            };
                            let mut words = s.words;
                            if !s.entries.is_empty() {
                                words.insert("unknown(behind-failure)", s.entries.len());
                            }
                            let _ =
                                writeln!(l, " pack={} {tail} reasons={}", s.pack, reasons(&words));
                        }
                        Err(why) => {
                            hit[i] = true;
                            let _ = writeln!(
                                l,
                                "keys  key={key} skipped-behind-failure=? same=? later=? pack=0 {tail} reasons=unknown:? why={why}"
                            );
                        }
                    }
                }
            }
        }
        // The certified keys that rely, directly or not, on one of these.
        let mut relied_by: Vec<Vec<usize>> = vec![Vec::new(); n];
        let _ = self.subst_reliance(ast, |r, t| relied_by[t].push(r));
        let mut reached = hit.clone();
        let mut work: Vec<usize> = (0..n).filter(|&i| hit[i]).collect();
        while let Some(t) = work.pop() {
            for &r in &relied_by[t] {
                if !reached[r] {
                    reached[r] = true;
                    work.push(r);
                }
            }
        }
        for (id, k) in self.subst_keys() {
            let i = id.index();
            if reached[i] && !hit[i] && certified[i] {
                let _ = writeln!(
                    lines[i],
                    "keys  key={} relies-on-skipped=1 kind={} cert=1",
                    headers[i],
                    k.kind.spelling()
                );
            }
        }
        lines
    }

    /// What a failed attempt without a key skipped: `None` when it got a
    /// key later or skipped nothing, `Some(None)` when nobody can tell.
    pub(super) fn probe_no_key_count(
        &self,
        ast: &crate::Ast,
        a: &ProbeNoKey,
    ) -> Option<Option<usize>> {
        let (kind, template, args, extra) = a.identity;
        if self.subst_key_of(kind, template, args, extra).is_some() {
            return None;
        }
        if !a.no_evidence {
            return Some(None);
        }
        let constraint = a.why == "constraint";
        let decl = Self::subst_written_decl(ast, template);
        let count = if kind == SubstKind::Deduction {
            self.probe_deduction_open(ast, decl, extra, constraint, &FxHashSet::default())
                .map(|v| v.len())
        } else {
            let spans = self.probe_spans(ast, decl, kind);
            (!spans.is_empty()).then(|| {
                self.subst_region_for(decl, kind).map(|(w, ..)| w).collect::<FxHashSet<_>>().len()
            })
        };
        (count != Some(0)).then_some(count)
    }

    /// The probe lines of the failed attempts that committed no key, sorted.
    pub(super) fn probe_no_key_lines(
        &self,
        ast: &crate::Ast,
        canon: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
    ) -> Vec<String> {
        let mut seen = FxHashSet::default();
        let mut out = Vec::new();
        for a in &self.subst.probe_no_key {
            let (kind, _, _, extra) = a.identity;
            if !seen.insert(*a) {
                continue;
            }
            let Some(count) = self.probe_no_key_count(ast, a) else { continue };
            let step = step_of(extra)
                .filter(|_| kind == SubstKind::Deduction)
                .map_or("-", DeductionStep::spelling);
            let mut l = String::from("keys  key=");
            Self::write_key_identity(a.identity, ast, canon, pos, &mut l);
            l.push_str(if a.rejected {
                " skipped-behind-rejection="
            } else {
                " skipped-behind-failure="
            });
            let _ = match count {
                Some(c) => write!(l, "{c}"),
                None => write!(l, "?"),
            };
            if !a.rejected {
                l.push_str(" same=? later=? pack=0");
            }
            let _ = write!(l, " kind={} step={step}", kind.spelling());
            if !a.rejected {
                l.push_str(" fail=-");
            }
            let _ = match count {
                Some(c) => write!(l, " cert=none reasons=unknown(no-key):{c}"),
                None => write!(l, " cert=none reasons=unknown:?"),
            };
            let _ = writeln!(l, " why=no-key:{}", a.why);
            out.push(l);
        }
        out.sort();
        out.dedup();
        out
    }
}

/// The step of a `Deduction` key's encoded `extra`.
fn step_of(extra: u32) -> Option<DeductionStep> {
    super::DeductionExtra::decode(extra).map(|e| e.step)
}

/// Whether two occurrences of one declaration part stand in one full
/// expression: no comma of a template argument list separates them. Reads
/// the text between them; a `<` directly behind a name opens an argument
/// list. `None` for a macro or another buffer.
fn same_expression(sm: &SourceManager, a: Loc, b: Loc) -> Option<bool> {
    if sm.is_macro_loc(a) || sm.is_macro_loc(b) {
        return None;
    }
    let (fa, a) = sm.offset_of(a)?;
    let (fb, b) = sm.offset_of(b)?;
    if fa != fb {
        return None;
    }
    let (lo, hi) = (a.min(b) as usize, a.max(b) as usize);
    let text = sm.text(fa).as_bytes();
    let mut stack: Vec<u8> = Vec::new();
    let mut comma = false;
    let mut i = lo;
    let end = text.len().min(hi + (1 << 16));
    while i < end {
        if i >= hi && !comma {
            return Some(true);
        }
        let c = text[i];
        let prev = if i > 0 { text[i - 1] } else { 0 };
        match c {
            b'/' if text.get(i + 1) == Some(&b'/') => {
                while i < end && text[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if text.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < end && !(text[i] == b'*' && text[i + 1] == b'/') {
                    i += 1;
                }
            }
            b'"' | b'\'' if c == b'"' || !prev.is_ascii_alphanumeric() => {
                i += 1;
                while i < end && text[i] != c {
                    i += if text[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'(' | b'[' | b'{' => stack.push(c),
            b')' | b']' | b'}' => {
                while stack.last() == Some(&b'<') {
                    stack.pop();
                }
                if stack.pop().is_none() {
                    if i >= hi {
                        return Some(true);
                    }
                    comma = false;
                }
            }
            b'<' if (prev.is_ascii_alphanumeric() || prev == b'_')
                && !matches!(text.get(i + 1), Some(b'<' | b'=')) =>
            {
                stack.push(c);
            }
            b'>' if prev != b'-' => {
                if stack.last() == Some(&b'<') {
                    stack.pop();
                } else if stack.is_empty() {
                    if i >= hi {
                        return Some(false);
                    }
                    comma = false;
                }
            }
            b',' if stack.is_empty() && i < hi => comma = true,
            b';' if i >= hi => return None,
            _ => {}
        }
        i += 1;
    }
    None
}
