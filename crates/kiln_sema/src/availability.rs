//! clang's `availability` attribute (WP-4306; spec/sema.md "Deprecation
//! warnings"): `handleAvailabilityAttr`'s checks, `mergeAvailabilityAttr`
//! within a declaration and across redeclarations, and
//! `Decl::getAvailability` / `CheckAvailability`, whose verdict the use
//! checks of `deprecated.rs` report.
//!
//! A declaration keeps only its own attributes (those its declaration
//! wrote, after the merge among themselves). What clang's redeclaration
//! merge inherits is recomputed from the redeclaration chain when a use
//! asks ([`Sema::effective_availability`], [`kiln_ast::Ast::chain_availability`],
//! which codegen and the Oven also read for the weak import of a
//! declaration not yet introduced), so nothing derived is stored;
//! the merge's diagnostics are reported once, when the redeclaration is
//! declared ([`Sema::merge_availability_attrs`]).

use kiln_ast::attr::{AttrKind, AttrNode, AttrSyntax};
pub(crate) use kiln_ast::availability::{AvailAttr, AvailResult};
use kiln_ast::availability::{Availability, MergeDiag, pretty_platform};
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::RawId;
use kiln_ast::templates::SpecKind;
use kiln_ast::{AttrId, DeclId, ExprId};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::decl::AttrArg;

/// The availability of a declaration for its uses (clang
/// `Decl::getAvailability`): the result, the message after the name
/// (`None`: none, the plain warning).
#[derive(Clone, Debug)]
pub(crate) struct Verdict {
    pub(crate) result: AvailResult,
    pub(crate) text: Option<String>,
}

impl Sema<'_, '_> {
    /// The text of an `availability` `message=` or `replacement=` string
    /// (as a diagnostic prints it), interned; `None` for a string that is
    /// not narrow.
    pub fn availability_text(&self, e: ExprId) -> Option<Symbol> {
        let s = self.string_msg(e)?;
        Some(self.ast.symbols().intern(&s))
    }

    /// The node of a parsed `availability` attribute (clang
    /// `handleAvailabilityAttr`, its parts that do not depend on the
    /// declaration): an unknown platform is warned at its name.
    pub(crate) fn availability_attribute(
        &mut self,
        syntax: AttrSyntax,
        args: &[AttrArg],
        loc: Loc,
    ) -> Option<AttrId> {
        let [AttrArg::Availability(platform, platform_loc, list)] = *args else { return None };
        let name = self.ast.symbols().as_str(platform).to_owned();
        if pretty_platform(&name).is_none() {
            let d = self
                .diag(DiagId::sema_availability_unknown_platform, platform_loc)
                .arg(format!("'{name}'"));
            self.emit(d);
        }
        let node = AttrNode {
            kind: AttrKind::AVAILABILITY,
            syntax,
            flags: 0,
            loc,
            a: platform.index(),
            b: list.raw(),
        };
        Some(self.ast.attrs.push(node))
    }

    /// The decoded arguments of `availability` node `n`.
    fn avail_of(&self, n: &AttrNode) -> Option<Availability> {
        Availability::of_list(&self.ast.lists, n.b)
    }

    /// The platform name of `availability` node `n` as diagnostics print
    /// it (clang `getPrettyPlatformName`, else as written).
    fn avail_platform_shown(&self, n: &AttrNode) -> String {
        let name = self.ast.symbols().as_str(Symbol::from_index(n.a));
        pretty_platform(name).map_or_else(|| name.to_owned(), str::to_owned)
    }

    /// The checks of `handleAvailabilityAttr` that follow the subject's: a
    /// using-declaration ignores it with a warning; Swift's takes only
    /// `unavailable` and `deprecated`, Fuchsia's no minor version (both
    /// dropped with a warning). Whether the attribute is kept.
    pub(crate) fn check_availability_subject(&mut self, kind: DeclKind, node: AttrNode) -> bool {
        if kind == DeclKind::Using {
            let shown = self.attr_shown(&node, "availability");
            let msg = self
                .diag(DiagId::sema_attribute_no_effect_on_using, node.loc)
                .arg(format!("'{shown}'"));
            self.emit(msg);
            return false;
        }
        let Some(av) = self.avail_of(&node) else { return false };
        let platform = self.ast.symbols().as_str(Symbol::from_index(node.a)).to_owned();
        if platform == "swift"
            && (!av.introduced.is_empty()
                || !av.obsoleted.is_empty()
                || (!av.unavailable && av.deprecated.is_empty()))
        {
            self.emit(self.diag(DiagId::sema_availability_swift, node.loc));
            return false;
        }
        if platform == "fuchsia"
            && (av.introduced.minor.is_some() || av.introduced.subminor.is_some())
        {
            self.emit(self.diag(DiagId::sema_availability_fuchsia_minor, node.loc));
            return false;
        }
        true
    }

    /// clang `warn_availability_version_ordering` at `at` about `n`.
    fn report_misordered(&mut self, at: Loc, n: &AttrNode, m: kiln_ast::availability::Misorder) {
        let msg = self
            .diag(DiagId::sema_availability_ordering, at)
            .arg(m.early)
            .arg(self.avail_platform_shown(n))
            .arg(m.early_version)
            .arg(m.late)
            .arg(m.late_version);
        self.emit(msg);
    }

    /// Reports the warnings of a merge ([`kiln_ast::availability::merge`]).
    fn report_merge(&mut self, diags: Vec<MergeDiag>) {
        for d in diags {
            match d {
                MergeDiag::Mismatch { existing, incoming } => {
                    let note = self.diag(DiagId::note_previous_attribute, incoming.loc);
                    let msg =
                        self.diag(DiagId::sema_availability_mismatch, existing.loc).with_note(note);
                    self.emit(msg);
                }
                MergeDiag::Misordered { node, order } => {
                    self.report_misordered(node.loc, &node, order);
                }
            }
        }
    }

    /// clang `mergeAvailabilityAttr` (not an override): merges `incoming`
    /// into a declaration's attributes `existing`, which may lose
    /// attributes; whether `incoming`'s values become a new attribute.
    /// The warnings are reported when `emit`.
    fn merge_availability(
        &mut self,
        existing: &mut Vec<AvailAttr>,
        incoming: &AvailAttr,
        emit: bool,
    ) -> bool {
        let mut diags = Vec::new();
        let created = kiln_ast::availability::merge(existing, incoming, &mut |d| diags.push(d));
        if emit {
            self.report_merge(diags);
        }
        created
    }

    /// The `availability` attributes declaration `d` has, as clang's
    /// redeclaration merge leaves them on the declaration a use finds
    /// (its latest): inherited ones first. A namespace definition's are
    /// its own (no merge); a declaration with none has its template
    /// pattern's ([`Sema::availability_attr_pattern`]).
    pub(crate) fn effective_availability(&mut self, d: DeclId) -> Vec<AvailAttr> {
        let latest = self.ast.latest(d);
        if self.kind_of(d) == DeclKind::Namespace {
            return self.ast.own_availability_attrs(latest);
        }
        let got = self.ast.chain_availability(latest);
        if !got.is_empty() {
            return got;
        }
        match self.availability_attr_pattern(d) {
            Some(p) => self.ast.chain_availability(self.ast.latest(p)),
            None => got,
        }
    }

    /// The declaration whose `availability` attributes `d` has when it
    /// has none of its own. A class template specialization has its
    /// pattern's (the primary template's or the partial specialization's
    /// definition) only once it is instantiated: clang's
    /// `CheckTemplateIdType` instantiates `deprecated` and `unavailable`
    /// at the template-id, but `availability` is instantiated with the
    /// definition (`InstantiateClass`), so `TU<char> *p` is no use of an
    /// unavailable class. Otherwise as [`Sema::avail_pattern`].
    pub(crate) fn availability_attr_pattern(&self, d: DeclId) -> Option<DeclId> {
        if self.ast.decls.record(d).is_none() {
            return self.avail_pattern(d);
        }
        let (_, info) = self.ast.spec_info(d)?;
        if matches!(info.kind, SpecKind::Undeclared | SpecKind::ExplicitSpecialization)
            || info.from == d
            || self.ast.definition(d).is_none()
        {
            return None;
        }
        Some(info.from)
    }

    /// The merges of `d`'s own `availability` attributes among `attrs`
    /// (clang's `AMK_None` merge as each is added, then
    /// `AMK_Redeclaration` against the previous declaration's): the
    /// dropped ones leave `attrs`; the warnings are reported here, once.
    pub(crate) fn merge_availability_attrs(&mut self, d: DeclId, attrs: &mut Vec<AttrId>) {
        if !attrs.iter().any(|&a| self.ast.attrs.get(a).kind == AttrKind::AVAILABILITY) {
            return;
        }
        let mut kept: Vec<(AttrId, AvailAttr)> = Vec::new();
        let mut drop = Vec::new();
        for &a in attrs.iter() {
            let node = *self.ast.attrs.get(a);
            if node.kind != AttrKind::AVAILABILITY {
                continue;
            }
            let Some(av) = self.avail_of(&node) else {
                drop.push(a);
                continue;
            };
            let incoming = AvailAttr { node, av, inherited: false };
            let mut cur: Vec<AvailAttr> = kept.iter().map(|&(_, x)| x).collect();
            let create = self.merge_availability(&mut cur, &incoming, true);
            // `cur` kept a subsequence of `kept`: match them up in order.
            let mut j = 0;
            kept.retain(|&(id, x)| {
                let keep = cur.get(j).is_some_and(|c| c.node == x.node);
                if keep {
                    j += 1;
                } else {
                    drop.push(id);
                }
                keep
            });
            if create {
                kept.push((a, incoming));
            } else {
                drop.push(a);
            }
        }
        attrs.retain(|a| !drop.contains(a));
        // The redeclaration merge: its warnings only (the result is
        // recomputed at each use).
        if self.kind_of(d) == DeclKind::Namespace {
            return;
        }
        let Some(prev) = self.attr_merge_prev(d) else { return };
        let prev = self.ast.latest(prev);
        let inherited = self.ast.chain_availability(prev);
        if inherited.is_empty() {
            return;
        }
        let own: Vec<AvailAttr> = kept.iter().map(|&(_, x)| x).collect();
        let mut diags = Vec::new();
        let _ = kiln_ast::availability::inherit(own, &inherited, &mut |x| diags.push(x));
        self.report_merge(diags);
    }

    /// clang `Decl::getAvailability` of `d` (its latest declaration): its
    /// `deprecated`, `unavailable` and `availability` attributes in
    /// source order, the first `unavailable` verdict deciding, else the
    /// first of the most severe.
    pub(crate) fn availability_verdict(&mut self, d: DeclId) -> Verdict {
        let mut items: Vec<(Loc, Option<AttrId>, Option<AvailAttr>)> = Vec::new();
        for kind in [AttrKind::UNAVAILABLE, AttrKind::DEPRECATED] {
            if let Some(a) = self.own_avail(d, kind) {
                items.push((self.ast.attrs.get(a).loc, Some(a), None));
            }
        }
        if self.ast.availability_target.is_some_and(|(_, v)| !v.is_empty()) {
            for x in self.effective_availability(d) {
                items.push((x.node.loc, None, Some(x)));
            }
        }
        items.sort_by_key(|&(l, ..)| l);
        let mut v = Verdict { result: AvailResult::Available, text: None };
        for (_, attr, avail) in items {
            if let Some(a) = attr {
                let node = *self.ast.attrs.get(a);
                let text = ExprId::from_raw(node.a).and_then(|m| self.string_msg(m));
                if node.kind == AttrKind::UNAVAILABLE {
                    return Verdict { result: AvailResult::Unavailable, text };
                }
                if v.result < AvailResult::Deprecated {
                    v = Verdict { result: AvailResult::Deprecated, text };
                }
                continue;
            }
            let Some(x) = avail else { continue };
            let (r, text) = self.ast.check_availability(&x);
            if r == AvailResult::Unavailable {
                return Verdict { result: r, text: Some(text) };
            }
            if r > v.result {
                v = Verdict { result: r, text: Some(text) };
            }
        }
        v
    }

    /// Where the note of an availability diagnostic about `owner` points
    /// when no `deprecated` attribute decides it (clang
    /// `DoEmitAvailabilityWarning`): the declaration a use finds (the
    /// latest), or, when its `availability` attribute for the target is
    /// inherited, the latest redeclaration that wrote one.
    pub(crate) fn availability_note_loc(&mut self, owner: DeclId) -> Loc {
        let latest = self.ast.latest(owner);
        let at = self.ast.decls.get(latest).loc();
        let Some((platform, _)) = self.ast.availability_target else { return at };
        let first_for_target = |s: &mut Self, x: DeclId| {
            let eff = s.ast.chain_availability(x);
            eff.into_iter()
                .find(|a| s.ast.symbols().as_str(Symbol::from_index(a.node.a)) == platform)
        };
        if self.kind_of(owner) == DeclKind::Namespace {
            return at;
        }
        if !first_for_target(self, latest).is_some_and(|a| a.inherited) {
            return at;
        }
        let mut cur = Some(latest);
        let mut n = 0;
        while let Some(x) = cur {
            if first_for_target(self, x).is_some_and(|a| !a.inherited) {
                return self.ast.decls.get(x).loc();
            }
            n += 1;
            if n > 4096 {
                break;
            }
            cur = self.ast.prev(x);
        }
        at
    }
}
