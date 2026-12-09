//! Where dependent names were written (spec/sema-templates.md §5.8):
//! kiln's types carry no source locations (they are interned), so a
//! diagnostic found while substituting a dependent name (`T::type`,
//! `T::N::`, `X<T>`) would otherwise sit at the declaration being
//! instantiated. Each dependent type or nested-name-specifier the parser
//! forms records its written location here; the substituter reports at
//! the occurrence nearest to its anchor, or, for a declaration's own type,
//! the one on the declared type's side of the declarator-id (clang keeps a
//! `TypeLoc` per occurrence and reports at the name).

use kiln_ast::ids::{DeclId, NnsId, QualType, TemplateNameId};
use kiln_ast::written_refs::{REF_DEPENDENT, RefRole};
use kiln_source::{Loc, SourceManager, Span, fx::FxHashSet};
use std::cmp::Ordering;

use crate::Sema;

/// Total-order key matching [`token_cmp`]: translation-unit position first,
/// then root-to-leaf expansion path (so macro tokens inside one expansion site
/// sort strictly after the site's file token and never collide with included
/// files).
pub(crate) type ExpOrderKey = (Vec<u32>, Vec<u32>);
pub(crate) type ExpOrderEntry = (usize, Vec<(ExpOrderKey, Loc)>);

/// Computes the expansion-order sort key matching [`token_cmp`] for `loc`.
pub(crate) fn token_order_key(sm: &SourceManager, mut loc: Loc) -> ExpOrderKey {
    let tu = kiln_ast::decl_order::tu_position(sm, loc);
    let mut path = vec![loc.to_raw()];
    while let Some(info) = sm.expansion_info(loc) {
        loc = info.expansion.lo;
        path.push(loc.to_raw());
    }
    path.reverse();
    (tu, path)
}

/// Token-order bounds of a dependent-typed declaration's type extent
/// `Sigma(D) = [S, spec_end) U [begin, end)` where `S` is `decls.cold.begin_loc`
/// (spec/sema-templates.md §5.8, WP-4477).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub(crate) struct DeclTypeSpan {
    /// First token after the decl-specifier-seq.
    pub spec_end: Loc,
    /// Start of this declarator (`Declarator::loc`, or `S` for parameters).
    pub begin: Loc,
    /// First token after this declarator (exclusive upper bound).
    pub end: Loc,
}

/// Order within one written construct, including nested macro arguments.
pub(crate) fn token_cmp(sm: &SourceManager, left: Loc, right: Loc) -> Ordering {
    if left == right || sm.entry_bounds(left).is_some_and(|(lo, hi)| lo <= right && right <= hi) {
        return left.cmp(&right);
    }
    let file_order = kiln_ast::decl_order::tu_cmp(sm, left, right);
    if !file_order.is_eq() {
        return file_order;
    }
    let expansion_path = |mut at| {
        let mut path = vec![at];
        while let Some(info) = sm.expansion_info(at) {
            at = info.expansion.lo;
            path.push(at);
        }
        path
    };
    expansion_path(left).iter().rev().cmp(expansion_path(right).iter().rev())
}

/// Which occurrence of a dependent name a declaration-level substitution
/// means, relative to a bound in the declaration (§5.8): the declared
/// type of a variable, field, typedef, named parameter or leading return
/// type is written before the declarator-id; that of an alias-declaration,
/// unnamed parameter (located where it starts), conversion function or
/// trailing return type after it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WrittenSide {
    /// The nearest occurrence at or before the bound.
    Before,
    /// The next occurrence in the function's leading return type.
    Leading(DeclId),
    /// The nearest occurrence at or after the bound.
    After,
    /// The next occurrence in expansion order. When `or_nearest` is true and
    /// unbounded, falls back to the nearest occurrence (marked guessed) if
    /// nothing lies at or after the bound, matching `After`.
    Expansion { include_end: bool, or_nearest: bool },
    /// Token-order declaration type extent
    /// `Sigma(D) = [bound, spec_end) U [begin, limit)` (WP-4477).
    Extent { decl: DeclId, spec_end: Loc, begin: Loc },
}

/// The declaration-level occurrence rule in force for one anchor
/// ([`crate::templ::subst::Substituter::written_scope`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct WrittenScope {
    /// The anchor the declaration's type is substituted with; a lookup
    /// with any other anchor (an expression inside the type) is nearest.
    pub anchor: Loc,
    /// Where the occurrence lies relative to `bound`.
    pub side: WrittenSide,
    /// The declarator-id (or the end of the parameters, for a trailing
    /// return type).
    pub bound: Loc,
    /// For an *after* scope, the last location the occurrence may have
    /// (the end of the expression whose written type is substituted):
    /// with none in `bound..=limit`, the lookup gives the anchor itself,
    /// no occurrence, rather than the nearest one, which belongs to
    /// another site (spec/ast.md §18.9.4 "Misses"). Invalid: unbounded.
    pub limit: Loc,
}

impl WrittenScope {
    /// The unbounded *after* scope anchored at `at`: the first
    /// occurrence at or after it (an alias template's aliased type after
    /// its `using`, a base-specifier's type after its start).
    pub(crate) const fn after(at: Loc) -> Self {
        WrittenScope { anchor: at, side: WrittenSide::After, bound: at, limit: Loc::INVALID }
    }

    /// The unbounded expansion-order scope anchored at `at`: the first
    /// occurrence at or after `at` in token expansion order, falling back to
    /// the nearest occurrence (marked guessed) when none follows (WP-4477).
    pub(crate) const fn expansion(at: Loc) -> Self {
        WrittenScope {
            anchor: at,
            side: WrittenSide::Expansion { include_end: true, or_nearest: true },
            bound: at,
            limit: Loc::INVALID,
        }
    }
}

/// A dependent parameter of a function type written inside another
/// declarator (§5.8.1): where it is declared, and what its type check at
/// substitution needs that the function type does not keep (clang keeps a
/// `ParmVarDecl` per parameter of every `FunctionProtoTypeLoc` and checks
/// it again in `SubstParmVarDecl`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub(crate) struct NestedParam {
    /// The parameter's name, or where it would be (clang's `NameLoc`).
    pub loc: Loc,
    /// Its Swift parameter ABI attribute, when written (else invalid).
    pub abi_loc: Loc,
    /// Declared as an array (adjusted to the pointer the type keeps): its
    /// element type is the one an address space must not qualify.
    pub array: bool,
}

/// A dependent entity whose written locations are recorded.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
pub(crate) enum WrittenKey {
    /// A dependent type (`typename T::type`, `X<T>`).
    Type(QualType),
    /// A dependent nested-name-specifier component (`T::N::`).
    Nns(NnsId),
    /// A dependent template name (`T::template Z` as a template template
    /// argument).
    Template(TemplateNameId),
}

impl Sema<'_, '_> {
    pub(crate) fn note_leading_type_locs(
        &mut self,
        function: DeclId,
        range: std::ops::Range<usize>,
        returned: &[std::ops::Range<usize>],
    ) {
        let refs = &self.ast.written_refs;
        if range.is_empty() && returned.is_empty() {
            return;
        }
        // Parsing a member pointer finishes the inner declarator before
        // adding the qualifier's range to this list.
        let mut returned = returned.to_vec();
        returned.sort_unstable_by_key(|r| r.start);
        let names = || {
            std::iter::once(range.clone())
                .chain(returned.iter().cloned())
                .flat_map(|range| refs.iter_range(range))
        };
        // An alias can have dependent arguments even when the function's
        // canonical return type is already concrete. A member-pointer
        // class type can be written as a qualifier.
        if !names().any(|(_, row)| {
            matches!(row.role, RefRole::Type | RefRole::Nns) && row.flags & REF_DEPENDENT != 0
        }) {
            return;
        }
        let mut seen = FxHashSet::default();
        let locs = names()
            .filter(|(_, r)| matches!(r.role, RefRole::Type | RefRole::Template | RefRole::Nns))
            .map(|(id, _)| refs.name_lo(id))
            .filter(|&loc| loc.is_valid() && seen.insert(loc))
            .collect::<Vec<_>>();
        if !locs.is_empty() {
            self.templ.leading_type_locs.insert(function, locs);
        }
    }

    /// The written function that supplied this pattern's leading type.
    pub(crate) fn leading_type_source(&self, mut function: DeclId) -> Option<DeclId> {
        if self.templ.leading_type_locs.is_empty() {
            return None;
        }
        for _ in 0..64 {
            if self.templ.leading_type_locs.contains_key(&function) {
                return Some(function);
            }
            function = self
                .templ
                .specialized_signature_sources
                .get(&function)
                .copied()
                .or_else(|| self.ast.instantiated_from(function))?;
        }
        None
    }

    /// The declaration that supplies the written signature of `function`.
    /// A written redeclaration contributes its own signature.
    pub(crate) fn signature_source(&self, mut function: DeclId) -> DeclId {
        for _ in 0..64 {
            let Some(&source) = self.templ.specialized_signature_sources.get(&function) else {
                break;
            };
            function = source;
        }
        function
    }

    /// Extends translation-unit order with positions inside an expansion.
    /// Two uses of one macro argument have different positions in the
    /// replacement list, even with the same spelling.
    pub(crate) fn expansion_loc_order(&self, mut loc: Loc) -> Vec<u32> {
        let sm = self.diags.sm();
        let mut order = kiln_ast::decl_order::tu_position(sm, loc);
        let depth = order.len();
        while let Some(entry) = sm.expansion_info(loc) {
            order.push(loc.to_raw());
            loc = entry.expansion.lo;
        }
        order[depth..].reverse();
        order
    }

    /// Keeps the partial's written template-id separate from its body.
    /// Substitution uses this bound to pick instantiation sites in all modes.
    pub(crate) fn note_partial_arg_range(&mut self, partial: DeclId, range: Span) {
        if range.hi <= range.lo {
            return;
        }
        let end = Loc::from_raw(range.hi.to_raw() - 1);
        let sm = self.diags.sm();
        if !sm.has_inclusion_or_embed_in(range.lo, range.hi) {
            self.note_partial_arg_end(partial, end);
        }
    }

    /// Restores the same bound when reading a declaration image.
    pub(crate) fn note_partial_arg_end(&mut self, partial: DeclId, end: Loc) {
        if !end.is_valid() {
            return;
        }
        let bound = self.ast.decls.get(partial).loc();
        let sm = self.diags.sm();
        if let (Some((first_file, lo)), Some((last_file, hi))) =
            (sm.offset_of(bound), sm.offset_of(end))
            && first_file == last_file
            && bound < end
            && end.to_raw() - bound.to_raw() == hi.saturating_sub(lo)
        {
            self.templ.partial_arg_ends.insert(partial, end);
        }
    }

    /// The written partial's occurrence scope, including for a member
    /// partial copied while instantiating its enclosing class.
    pub(crate) fn partial_arg_scope(
        &self,
        mut partial: DeclId,
        anchor: Loc,
    ) -> Option<WrittenScope> {
        for _ in 0..64 {
            if let Some(&limit) = self.templ.partial_arg_ends.get(&partial) {
                let bound = self.ast.decls.get(partial).loc();
                if bound.is_valid() && limit > bound {
                    return Some(WrittenScope {
                        anchor,
                        side: WrittenSide::Expansion { include_end: false, or_nearest: false },
                        bound,
                        limit,
                    });
                }
                return None;
            }
            let source = self.ast.instantiated_from(partial)?;
            if source == partial {
                break;
            }
            partial = source;
        }
        None
    }

    /// Records that `key` was written at `loc` (kept sorted, so the
    /// lookup is a binary search). Nothing while instantiating: only the
    /// pattern as written is recorded.
    pub(crate) fn note_written_loc(&mut self, key: WrittenKey, loc: Loc) {
        if !loc.is_valid() || !self.inst.stack.is_empty() {
            return;
        }
        let v = self.templ.written_locs.entry(key).or_default();
        let i = v.partition_point(|&l| l < loc);
        if v.get(i) != Some(&loc) {
            v.insert(i, loc);
            let new_len = v.len();
            if let Some((len, entries)) = self.templ.written_locs_exp.get_mut().get_mut(&key)
                && *len + 1 == new_len
            {
                let ord = token_order_key(self.diags.sm(), loc);
                if entries.last().is_none_or(|(last, _)| *last < ord) {
                    entries.push((ord, loc));
                } else {
                    let pos = entries.partition_point(|(k, _)| *k < ord);
                    entries.insert(pos, (ord, loc));
                }
                *len = new_len;
            }
        }
    }

    /// Records the dependent parameters `(adjusted type, written)` of a
    /// function type written inside another declarator (§5.8.1); nothing
    /// while instantiating.
    pub(crate) fn note_nested_params(&mut self, params: &[(QualType, NestedParam)]) {
        if !self.inst.stack.is_empty() {
            return;
        }
        for (i, &(ty, np)) in params.iter().enumerate() {
            let Ok(i) = u16::try_from(i) else { break };
            if !np.loc.is_valid() || !self.is_instantiation_dependent_type(ty) {
                continue;
            }
            let v = self.templ.nested_params.entry((ty, i)).or_default();
            let at = v.partition_point(|p| p.loc < np.loc);
            if v.get(at).is_none_or(|p| p.loc != np.loc) {
                v.insert(at, np);
            }
        }
    }

    /// [`Self::note_nested_params`] of a function declarator's `params`
    /// whose types in the function type are `ptys`.
    pub(crate) fn note_declarator_nested_params(
        &mut self,
        params: &[crate::declspec::ParamInfo],
        ptys: &[QualType],
    ) {
        if !params.iter().any(|p| self.is_instantiation_dependent_type(p.ty)) {
            return;
        }
        let v: Vec<(QualType, NestedParam)> = params
            .iter()
            .zip(ptys)
            .map(|(p, &ty)| {
                let loc = p.decl.map_or_else(
                    || p.name.map_or(p.loc, |n| n.1),
                    |pd| self.ast.decls.get(pd).loc(),
                );
                let abi_loc = p
                    .attrs
                    .iter()
                    .map(|&a| self.ast.attrs.get(a))
                    .find(|n| n.kind == kiln_ast::attr::AttrKind::SWIFT_PARAM_ABI)
                    .map_or(Loc::INVALID, |n| n.loc);
                let array = p.original_ty.is_some_and(|o| self.ast.types.is_array(o));
                (ty, NestedParam { loc, abi_loc, array })
            })
            .collect();
        self.note_nested_params(&v);
    }

    /// The written parameter `i` (of pattern type `ty`) of a function type
    /// inside another declarator nearest to `anchor`, if one was recorded
    /// ([`Self::note_nested_params`]).
    pub(crate) fn nested_param(&self, ty: QualType, i: usize, anchor: Loc) -> Option<NestedParam> {
        let v = self.templ.nested_params.get(&(ty, u16::try_from(i).ok()?))?;
        let at = v.partition_point(|p| p.loc <= anchor);
        let before = at.checked_sub(1).and_then(|j| v.get(j)).copied();
        let after = v.get(at).copied();
        let dist = |p: &NestedParam| p.loc.to_raw().abs_diff(anchor.to_raw());
        match (before, after) {
            (Some(b), Some(a)) => Some(if dist(&a) < dist(&b) { a } else { b }),
            (b, a) => b.or(a),
        }
    }

    /// Records the class-key `kw` of a dependent tag name written at
    /// `name` (`class T::X`); nothing while instantiating.
    pub fn note_tag_keyword_loc(&mut self, name: Loc, kw: Loc) {
        if name.is_valid() && kw.is_valid() && self.inst.stack.is_empty() {
            self.templ.tag_keyword_locs.insert(name, kw);
        }
    }

    /// The class-key written before the dependent tag name at `name`, or
    /// `name` when none was recorded.
    pub(crate) fn tag_keyword_loc(&self, name: Loc) -> Loc {
        self.templ.tag_keyword_locs.get(&name).copied().unwrap_or(name)
    }

    /// Records the declaration type extent `[spec_begin, spec_end) U [decl_begin, decl_end)`
    /// for dependent declaration `id` when all four locations are valid and ordered
    /// `spec_begin <= spec_end <= decl_begin < decl_end` in token expansion order
    /// (§5.8, WP-4477).
    pub(crate) fn note_decl_type_span(
        &mut self,
        id: DeclId,
        spec_begin: Loc,
        spec_end: Loc,
        decl_begin: Loc,
        decl_end: Loc,
    ) {
        if spec_begin.is_valid()
            && spec_end.is_valid()
            && decl_begin.is_valid()
            && decl_end.is_valid()
        {
            let sm = self.diags.sm();
            if !token_cmp(sm, spec_end, spec_begin).is_lt()
                && !token_cmp(sm, decl_begin, spec_end).is_lt()
                && token_cmp(sm, decl_begin, decl_end).is_lt()
            {
                self.templ
                    .decl_type_spans
                    .insert(id, DeclTypeSpan { spec_end, begin: decl_begin, end: decl_end });
            }
        }
    }

    fn with_written_locs_exp<R>(
        &self,
        key: WrittenKey,
        v: &[Loc],
        f: impl FnOnce(&[(ExpOrderKey, Loc)]) -> R,
    ) -> R {
        {
            let cache = self.templ.written_locs_exp.borrow();
            if let Some((len, entries)) = cache.get(&key)
                && *len == v.len()
            {
                return f(entries);
            }
        }
        let sm = self.diags.sm();
        let mut entries: Vec<(ExpOrderKey, Loc)> =
            v.iter().map(|&l| (token_order_key(sm, l), l)).collect();
        entries.sort_unstable();
        let mut cache = self.templ.written_locs_exp.borrow_mut();
        let (_, stored) = cache.entry(key).insert_entry((v.len(), entries)).into_mut();
        f(stored)
    }

    /// Last recorded occurrence of `key` strictly before `before` in token
    /// expansion order (`O(log N)` via `written_locs_exp` when macros are
    /// present, direct binary search on `written_locs` otherwise).
    pub(crate) fn last_written_before(&self, key: WrittenKey, before: Loc) -> Option<Loc> {
        if !before.is_valid() {
            return None;
        }
        let v = self.templ.written_locs.get(&key)?;
        if v.last().is_some_and(|l| l.is_macro()) || before.is_macro() {
            let bound_key = token_order_key(self.diags.sm(), before);
            self.with_written_locs_exp(key, v, |entries| {
                entries
                    .partition_point(|(k, _)| k < &bound_key)
                    .checked_sub(1)
                    .map(|i| entries[i].1)
            })
        } else {
            v.partition_point(|&l| l < before).checked_sub(1).map(|i| v[i])
        }
    }

    /// First recorded occurrence of `key` in `(from..to)` (with configurable
    /// endpoint inclusivity; `to` invalid = unbounded) in token expansion order.
    /// Plain file intervals with no macro candidates binary-search `written_locs`
    /// directly with zero allocations; macro or cross-entry intervals binary-search
    /// the cached expansion-order index (`written_locs_exp`) in `O(log N)`.
    pub(crate) fn next_written_in(
        &self,
        key: WrittenKey,
        from: Loc,
        from_incl: bool,
        to: Loc,
        to_incl: bool,
    ) -> Option<Loc> {
        let v = self.templ.written_locs.get(&key)?;
        if v.is_empty() {
            return None;
        }
        let sm = self.diags.sm();
        let has_macro_candidates = v.last().is_some_and(|l| l.is_macro());
        if !has_macro_candidates
            && from.is_file()
            && let Some((lo, hi)) = sm.entry_bounds(from)
        {
            if to.is_file() && lo <= to && to <= hi && !sm.has_inclusion_or_embed_in(from, to) {
                let idx = v.partition_point(|&at| at < from || (!from_incl && at == from));
                return v.get(idx).copied().filter(|&at| at < to || (to_incl && at == to));
            }
            if !to.is_valid() {
                let idx = v.partition_point(|&at| at < from || (!from_incl && at == from));
                if let Some(&at) = v.get(idx).filter(|&&at| at <= hi)
                    && !sm.has_inclusion_or_embed_in(from, at)
                {
                    return Some(at);
                }
            }
        }
        let from_key = token_order_key(sm, from);
        let to_key = to.is_valid().then(|| token_order_key(sm, to));
        self.with_written_locs_exp(key, v, |entries| {
            let idx =
                entries.partition_point(|(k, _)| k < &from_key || (!from_incl && k == &from_key));
            let (cand_key, cand_loc) = entries.get(idx)?;
            if let Some(lim) = &to_key {
                match cand_key.cmp(lim) {
                    Ordering::Less => Some(*cand_loc),
                    Ordering::Equal if to_incl => Some(*cand_loc),
                    Ordering::Equal | Ordering::Greater => None,
                }
            } else {
                Some(*cand_loc)
            }
        })
    }

    /// The first occurrence in the given expansion-order interval.
    pub(crate) fn written_loc_in_expansion(
        &self,
        key: WrittenKey,
        scope: WrittenScope,
        after: Option<Loc>,
    ) -> Loc {
        let WrittenScope {
            anchor,
            bound,
            limit,
            side: WrittenSide::Expansion { include_end, or_nearest },
        } = scope
        else {
            unreachable!("an expansion-order scope");
        };
        let (from, from_incl) = match after {
            Some(p) => (p, false),
            None => (bound, true),
        };
        if let Some(at) = self.next_written_in(key, from, from_incl, limit, include_end) {
            return at;
        }
        if or_nearest && after.is_none() && !limit.is_valid() {
            return self.written_loc(key, anchor);
        }
        anchor
    }

    /// Occurrence scope for substituting non-type template parameter `pd`'s
    /// type: compares locations in expansion order (`WrittenSide::Expansion`)
    /// so macro-written occurrences across multiple parameters or within one
    /// parameter each map to their own written entry (WP-4433).
    pub(crate) fn nttp_written_scope(
        &self,
        pd: DeclId,
        next_pd: Option<DeclId>,
        anchor: Loc,
    ) -> WrittenScope {
        let decl_loc = self.ast.decls.get(pd).loc();
        if let Some(&begin) = self.ast.decls.cold.begin_loc.get(pd)
            && self.expansion_loc_order(begin) <= self.expansion_loc_order(decl_loc)
        {
            let limit = next_pd
                .and_then(|n| self.ast.decls.cold.begin_loc.get(n).copied())
                .filter(|&nb| self.expansion_loc_order(begin) < self.expansion_loc_order(nb))
                .unwrap_or(Loc::INVALID);
            return WrittenScope {
                anchor,
                side: WrittenSide::Expansion { include_end: false, or_nearest: false },
                bound: begin,
                limit,
            };
        }
        WrittenScope { side: WrittenSide::Before, bound: decl_loc, ..WrittenScope::after(anchor) }
    }

    /// The written location of `key` on `scope`'s side of its bound, or
    /// nearest to `anchor` when there is none there (or no scope applies
    /// to `anchor`).
    pub(crate) fn written_loc_in(
        &self,
        key: WrittenKey,
        anchor: Loc,
        scope: Option<WrittenScope>,
    ) -> Loc {
        if let Some(sc) = scope.filter(|sc| sc.anchor == anchor)
            && let Some(v) = self.templ.written_locs.get(&key)
        {
            let found = match sc.side {
                WrittenSide::Before | WrittenSide::Leading(_) => {
                    if v.last().is_some_and(|l| l.is_macro()) || sc.bound.is_macro() {
                        let bound_key = token_order_key(self.diags.sm(), sc.bound);
                        self.with_written_locs_exp(key, v, |entries| {
                            entries
                                .partition_point(|(k, _)| k <= &bound_key)
                                .checked_sub(1)
                                .map(|i| entries[i].1)
                        })
                    } else {
                        v.partition_point(|&l| l <= sc.bound)
                            .checked_sub(1)
                            .and_then(|i| v.get(i))
                            .copied()
                    }
                }
                WrittenSide::After => v
                    .get(v.partition_point(|&l| l < sc.bound))
                    .filter(|&&l| !sc.limit.is_valid() || l <= sc.limit)
                    .copied(),
                WrittenSide::Expansion { .. } => {
                    return self.written_loc_in_expansion(key, sc, None);
                }
                WrittenSide::Extent { spec_end, begin, .. } => {
                    let hit = self
                        .next_written_in(key, sc.bound, true, spec_end, false)
                        .or_else(|| self.next_written_in(key, begin, true, sc.limit, false));
                    if let Some(l) = hit {
                        return l;
                    }
                    let fallback =
                        WrittenScope { side: WrittenSide::After, limit: Loc::INVALID, ..sc };
                    return self.written_loc_in(key, anchor, Some(fallback));
                }
            };
            if let Some(l) = found {
                return l;
            }
            if sc.limit.is_valid() {
                return anchor;
            }
        }
        self.written_loc(key, anchor)
    }

    /// The written location of `key` nearest to `anchor` (the location a
    /// substitution was given: the declarator, expression or use being
    /// instantiated), or `anchor` when none was recorded.
    pub(crate) fn written_loc(&self, key: WrittenKey, anchor: Loc) -> Loc {
        let Some(v) = self.templ.written_locs.get(&key) else { return anchor };
        let i = v.partition_point(|&l| l <= anchor);
        let before = i.checked_sub(1).and_then(|j| v.get(j)).copied();
        let after = v.get(i).copied();
        let dist = |l: Loc| l.to_raw().abs_diff(anchor.to_raw());
        match (before, after) {
            (Some(b), Some(a)) => {
                if dist(a) < dist(b) {
                    a
                } else {
                    b
                }
            }
            (Some(l), None) | (None, Some(l)) => l,
            (None, None) => anchor,
        }
    }
}
