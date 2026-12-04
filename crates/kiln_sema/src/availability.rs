//! clang's `availability` attribute (WP-4306; spec/sema.md "Deprecation
//! warnings"): `handleAvailabilityAttr`'s checks, `mergeAvailabilityAttr`
//! within a declaration and across redeclarations, and
//! `Decl::getAvailability` / `CheckAvailability`, whose verdict the use
//! checks of `deprecated.rs` report.
//!
//! A declaration keeps only its own attributes (those its declaration
//! wrote, after the merge among themselves). What clang's redeclaration
//! merge inherits is recomputed from the redeclaration chain when a use
//! asks ([`Sema::effective_availability`]), so nothing derived is stored;
//! the merge's diagnostics are reported once, when the redeclaration is
//! declared ([`Sema::merge_availability_attrs`]).

use kiln_ast::attr::{AttrKind, AttrNode, AttrSyntax};
use kiln_ast::availability::{Availability, Version, pretty_platform};
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::RawId;
use kiln_ast::{AttrId, DeclId, ExprId};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::decl::AttrArg;

/// One `availability` attribute of a declaration: the node, its decoded
/// arguments, and whether the declaration inherited it (clang
/// `Attr::isInherited`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AvailAttr {
    pub(crate) node: AttrNode,
    pub(crate) av: Availability,
    pub(crate) inherited: bool,
}

/// clang `AvailabilityResult`, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum AvailResult {
    Available,
    NotYetIntroduced,
    Deprecated,
    Unavailable,
}

/// The availability of a declaration for its uses (clang
/// `Decl::getAvailability`): the result, the message after the name
/// (`None`: none, the plain warning).
#[derive(Clone, Debug)]
pub(crate) struct Verdict {
    pub(crate) result: AvailResult,
    pub(crate) text: Option<String>,
}

/// clang's `availability` priorities: an explicit attribute (0) wins over
/// one a `#pragma clang attribute` applied (1).
fn priority(n: &AttrNode) -> u8 {
    u8::from(n.flags & AttrNode::AVAIL_PRAGMA != 0)
}

/// clang `versionsMatch` (not an override): either is empty, or equal.
fn versions_match(x: Version, y: Version) -> bool {
    x.is_empty() || y.is_empty() || x.same(y)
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

    /// clang `checkAvailabilityAttr`: the versions in order (introduced
    /// <= deprecated <= obsoleted), else a warning at `at` (with `emit`)
    /// and `true`, the attribute ignored.
    fn availability_misordered(
        &mut self,
        at: Loc,
        n: &AttrNode,
        v: [Version; 3],
        emit: bool,
    ) -> bool {
        let [i, d, o] = v;
        let bad = |x: Version, y: Version| !x.is_empty() && !y.is_empty() && x.cmp_key(y).is_gt();
        let which = if bad(i, d) {
            (1u32, d, 0u32, i)
        } else if bad(i, o) {
            (2, o, 0, i)
        } else if bad(d, o) {
            (2, o, 1, d)
        } else {
            return false;
        };
        if emit {
            let msg = self
                .diag(DiagId::sema_availability_ordering, at)
                .arg(which.0)
                .arg(self.avail_platform_shown(n))
                .arg(which.1)
                .arg(which.2)
                .arg(which.3);
            self.emit(msg);
        }
        true
    }

    /// clang `mergeAvailabilityAttr` (not an override): merges `incoming`
    /// into a declaration's attributes `existing`, which may lose
    /// attributes; whether `incoming`'s values become a new attribute.
    fn merge_availability(
        &mut self,
        existing: &mut Vec<AvailAttr>,
        incoming: &AvailAttr,
        emit: bool,
    ) -> bool {
        let inc = incoming.av;
        let mut merged = [inc.introduced, inc.deprecated, inc.obsoleted];
        let mut found_any = false;
        let mut i = 0;
        while i < existing.len() {
            let old = existing[i];
            if old.node.a != incoming.node.a {
                i += 1;
                continue;
            }
            match priority(&old.node).cmp(&priority(&incoming.node)) {
                std::cmp::Ordering::Less => return false,
                std::cmp::Ordering::Greater => {
                    existing.remove(i);
                    continue;
                }
                std::cmp::Ordering::Equal => {}
            }
            found_any = true;
            let o = old.av;
            if !versions_match(o.introduced, inc.introduced)
                || !versions_match(inc.deprecated, o.deprecated)
                || !versions_match(inc.obsoleted, o.obsoleted)
                || o.unavailable != inc.unavailable
            {
                if emit {
                    let note = self.diag(DiagId::note_previous_attribute, incoming.node.loc);
                    let msg =
                        self.diag(DiagId::sema_availability_mismatch, old.node.loc).with_note(note);
                    self.emit(msg);
                }
                existing.remove(i);
                continue;
            }
            let olds = [o.introduced, o.deprecated, o.obsoleted];
            let mut next = merged;
            for (m, o) in next.iter_mut().zip(olds) {
                if m.is_empty() {
                    *m = o;
                }
            }
            if self.availability_misordered(old.node.loc, &old.node, next, emit) {
                existing.remove(i);
                continue;
            }
            merged = next;
            i += 1;
        }
        let incs = [inc.introduced, inc.deprecated, inc.obsoleted];
        if found_any && merged.iter().zip(incs).all(|(m, x)| m.same(x)) {
            return false;
        }
        !self.availability_misordered(incoming.node.loc, &incoming.node, merged, emit)
    }

    /// `d`'s own `availability` attributes, in order.
    fn own_availability_attrs(&self, d: DeclId) -> Vec<AvailAttr> {
        self.ast
            .lists
            .iter::<AttrId>(self.ast.attrs.of_decl(d))
            .filter_map(|a| {
                let node = *self.ast.attrs.get(a);
                if node.kind != AttrKind::AVAILABILITY {
                    return None;
                }
                let av = self.avail_of(&node)?;
                Some(AvailAttr { node, av, inherited: false })
            })
            .collect()
    }

    /// clang `mergeDeclAttributes` for `availability`: a redeclaration
    /// with attributes `own` inherits each of `prev`'s (the previous
    /// declaration's, inherited ones included) that
    /// [`Sema::merge_availability`] creates, before its own.
    fn inherit_availability(
        &mut self,
        own: Vec<AvailAttr>,
        prev: &[AvailAttr],
        emit: bool,
    ) -> Vec<AvailAttr> {
        let mut attrs = own;
        for p in prev {
            if self.merge_availability(&mut attrs, p, emit) {
                let at = attrs.iter().position(|a| !a.inherited).unwrap_or(attrs.len());
                attrs.insert(at, AvailAttr { inherited: true, ..*p });
            }
        }
        attrs
    }

    /// The `availability` attributes declaration `d` has, as clang's
    /// redeclaration merge leaves them on the declaration a use finds
    /// (its latest): inherited ones first. A namespace definition's are
    /// its own (no merge); a declaration with none has its template
    /// pattern's ([`Sema::avail_pattern`]).
    pub(crate) fn effective_availability(&mut self, d: DeclId) -> Vec<AvailAttr> {
        let latest = self.ast.latest(d);
        if self.kind_of(d) == DeclKind::Namespace {
            return self.own_availability_attrs(latest);
        }
        let got = self.chain_availability(latest);
        if !got.is_empty() {
            return got;
        }
        match self.avail_pattern(d) {
            Some(p) => {
                let latest = self.ast.latest(p);
                self.chain_availability(latest)
            }
            None => got,
        }
    }

    /// The merged attributes of redeclaration `x` (its chain replayed
    /// from the first declaration, silently).
    fn chain_availability(&mut self, x: DeclId) -> Vec<AvailAttr> {
        if self.find_attr(x, AttrKind::AVAILABILITY).is_none() {
            return Vec::new();
        }
        let mut chain = vec![x];
        let mut cur = self.ast.prev(x);
        while let Some(p) = cur {
            if chain.len() > 4096 {
                break;
            }
            chain.push(p);
            cur = self.ast.prev(p);
        }
        let mut eff: Vec<AvailAttr> = Vec::new();
        for &c in chain.iter().rev() {
            let own = self.own_availability_attrs(c);
            eff = if eff.is_empty() { own } else { self.inherit_availability(own, &eff, false) };
        }
        eff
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
        let inherited = self.chain_availability(prev);
        if inherited.is_empty() {
            return;
        }
        let own: Vec<AvailAttr> = kept.iter().map(|&(_, x)| x).collect();
        let _ = self.inherit_availability(own, &inherited, true);
    }

    /// clang `CheckAvailability` of one attribute for the target.
    fn check_one_availability(&self, a: &AvailAttr) -> (AvailResult, String) {
        let target = self.availability_version;
        let name = self.ast.symbols().as_str(Symbol::from_index(a.node.a));
        if target.is_empty() || self.availability_platform != Some(name) {
            return (AvailResult::Available, String::new());
        }
        let pretty = pretty_platform(name).unwrap_or(name);
        let hint =
            a.av.message
                .map(|m| self.ast.symbols().as_str(m))
                .filter(|m| !m.is_empty())
                .map_or_else(String::new, |m| format!(" - {m}"));
        let av = a.av;
        if av.unavailable {
            return (AvailResult::Unavailable, format!("not available on {pretty}{hint}"));
        }
        if !av.introduced.is_empty() && target.cmp_key(av.introduced).is_lt() {
            // clang appends the triple's environment name (`android`).
            let text = format!("introduced in {pretty} {} android{hint}", av.introduced);
            let r =
                if av.strict { AvailResult::Unavailable } else { AvailResult::NotYetIntroduced };
            return (r, text);
        }
        if !av.obsoleted.is_empty() && !target.cmp_key(av.obsoleted).is_lt() {
            return (
                AvailResult::Unavailable,
                format!("obsoleted in {pretty} {}{hint}", av.obsoleted),
            );
        }
        if !av.deprecated.is_empty() && !target.cmp_key(av.deprecated).is_lt() {
            let text = format!("first deprecated in {pretty} {}{hint}", av.deprecated);
            return (AvailResult::Deprecated, text);
        }
        (AvailResult::Available, String::new())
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
        if !self.availability_version.is_empty() {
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
            let (r, text) = self.check_one_availability(&x);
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
        let Some(platform) = self.availability_platform else { return at };
        let first_for_target = |s: &mut Self, x: DeclId| {
            let eff = s.chain_availability(x);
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
