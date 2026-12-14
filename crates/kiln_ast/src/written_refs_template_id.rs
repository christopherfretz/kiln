//! Per-written template-id recognition records (spec/ast.md §18.18).
//!
//! Recorded only when written-reference substitution keys are enabled
//! (`WrittenRefs::subst_keys_on()`); when off, every recording site checks one
//! boolean and nothing is allocated.

use std::num::NonZeroU32;

use kiln_source::fx::FxHashMap;
use kiln_source::{Loc, Span};

use super::{RefMark, Route, RouteSetId, RouteState, WrittenRefId, WrittenRefs};
use crate::ids::DeclId;
use crate::mem::MemRow;
use crate::names::DeclName;

/// Index + 1 of a [`TemplateIdRecognition`] in [`WrittenRefs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub struct TemplateIdRecognitionId(NonZeroU32);

impl TemplateIdRecognitionId {
    /// Zero-based index into [`WrittenRefs::template_id_recognitions`].
    #[inline]
    #[must_use]
    pub const fn index(self) -> usize {
        (self.0.get() - 1) as usize
    }

    pub(crate) fn from_index(i: usize) -> Self {
        let n = u32::try_from(i + 1).expect("template-id recognition table exhausted");
        Self(NonZeroU32::new(n).expect("index + 1 is never 0"))
    }
}

/// Syntactic context in which a written template-id was parsed
/// (`spec/ast.md` §18.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
#[repr(u8)]
pub enum TemplateIdContext {
    /// Id-expression (`f<int>(x)`, `ns::f<int>(x)`, `v<int>`, `C<int>`,
    /// `operator+<int>(a, b)`).
    Expr = 0,
    /// Explicit class member access (`x.f<int>()`, `p->template f<int>()`,
    /// `p->~C<int>()`).
    MemberAccess = 1,
    /// Type-specifier, elaborated-type-specifier, base-specifier,
    /// mem-initializer-id, or typename-specifier (`A<int>`, `ns::A<int>`,
    /// `typename T::template M<int>`).
    Type = 2,
    /// Nested-name-specifier component (`A<int>::x`, `ns::A<int>::x`,
    /// `T::template M<int>::x`).
    NestedName = 3,
    /// Type-constraint concept-id (`C<int> auto x`, `template<C<int> T>`).
    TypeConstraint = 4,
    /// Declarator-id or class-head-name of an explicit specialization,
    /// partial specialization, explicit instantiation, friend template
    /// specialization, or injected-class-name constructor/destructor.
    Declarator = 5,
    /// Reflection operand (`^^f<int>`, `^^ns::A<int>`) or splice template-id
    /// (`[: r :]<int>`, `template [: r :]<int>`).
    Reflection = 6,
}

impl TemplateIdContext {
    /// Decodes a wire discriminant.
    #[must_use]
    pub const fn from_u8(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::Expr),
            1 => Some(Self::MemberAccess),
            2 => Some(Self::Type),
            3 => Some(Self::NestedName),
            4 => Some(Self::TypeConstraint),
            5 => Some(Self::Declarator),
            6 => Some(Self::Reflection),
            _ => None,
        }
    }
}

/// What ordinary lookup found when `[temp.names]/3` (P0846) assumed an
/// unqualified name followed by `<` to be a function template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
#[repr(u8)]
pub enum AssumedTemplateLookup {
    /// Ordinary lookup found no declarations.
    Empty = 0,
    /// Ordinary lookup found only non-template function declarations.
    FunctionsOnly = 1,
}

impl AssumedTemplateLookup {
    /// Decodes a wire discriminant.
    #[must_use]
    pub const fn from_u8(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::Empty),
            1 => Some(Self::FunctionsOnly),
            _ => None,
        }
    }
}

/// Kind of template declaration found by parse-time lookup for a written
/// template-id (`spec/ast.md` §18.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
#[repr(u8)]
pub enum TemplateDeclKind {
    /// Class template or builtin type template.
    Class = 0,
    /// Type alias template.
    TypeAlias = 1,
    /// Function template (including operator and literal-operator templates).
    Function = 2,
    /// Variable template.
    Variable = 3,
    /// Concept.
    Concept = 4,
    /// Template template parameter.
    TemplateTemplateParam = 5,
}

impl TemplateDeclKind {
    /// Decodes a wire discriminant.
    #[must_use]
    pub const fn from_u8(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::Class),
            1 => Some(Self::TypeAlias),
            2 => Some(Self::Function),
            3 => Some(Self::Variable),
            4 => Some(Self::Concept),
            5 => Some(Self::TemplateTemplateParam),
            _ => None,
        }
    }
}

/// Why the parser recognized a `<` following a written name as opening a
/// template-argument-list (`spec/ast.md` §18.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum TemplateIdRecognitionBasis {
    /// Explicitly disambiguated by a preceding `template` keyword
    /// (`[temp.names]/5`, e.g. `x.template f<int>()`, `T::template M<int>`,
    /// `ns::template f<int>()`, `template [: r :]<int>`).
    ExplicitTemplateKeyword {
        /// Source location of the `template` keyword token.
        keyword_loc: Loc,
    },
    /// Unqualified name in an expression assumed to name a function template
    /// under `[temp.names]/3` (P0846).
    AssumedTemplate {
        /// Whether ordinary lookup was empty or found only non-template
        /// functions.
        lookup: AssumedTemplateLookup,
        /// Ordinary-lookup routes of the declarations found at parse time
        /// (empty complete route set for `Empty`, or routes of the found
        /// non-template functions for `FunctionsOnly`), using the same
        /// [`RouteSetId`] vocabulary as §18.16.
        routes: Option<RouteSetId>,
    },
    /// Ordinary or qualified lookup in a namespace, translation-unit, or
    /// template-parameter scope found one or more template declarations.
    LookupFoundTemplate {
        /// Kind of the template(s) found.
        kind: TemplateDeclKind,
        /// Visibility routes of the found template declarations using the same
        /// [`RouteSetId`] vocabulary as §18.16.
        routes: Option<RouteSetId>,
        /// Start index in `WrittenRefs::template_id_decls`.
        templates_start: u32,
        /// Number of found template declarations in `WrittenRefs::template_id_decls`.
        templates_len: u16,
    },
    /// Member template found in a non-dependent class scope (unqualified in an
    /// enclosing class, explicit `x.f<>`/`p->f<>` member access, or
    /// class-qualified `S::f<>`).
    ClassMemberTemplate {
        /// First declaration of the class in which lookup found the member
        /// template.
        class: DeclId,
        /// Kind of the member template(s) found.
        kind: TemplateDeclKind,
        /// Visibility routes using the [`RouteSetId`] vocabulary of §18.16.
        routes: Option<RouteSetId>,
        /// Start index in `WrittenRefs::template_id_decls`.
        templates_start: u32,
        /// Number of found template declarations in `WrittenRefs::template_id_decls`.
        templates_len: u16,
    },
    /// Injected-class-name of an enclosing class template or a base class
    /// template specialization (`[temp.local]/1`).
    InjectedClassName {
        /// First declaration of the class template whose injected-class-name
        /// was found.
        class_template: DeclId,
    },
    /// Member template of a known uninstantiated class or alias template
    /// specialization, or of a current instantiation / dependent-base
    /// inheritance path (`X<int>::M<U>`, `D::f<int>` beside `using T::f;`).
    QualifiedMemberOfKnownTemplate {
        /// First declaration of the owning template or uninstantiated class.
        owner_template: DeclId,
        /// Kind of member template classified in the template pattern.
        kind: TemplateDeclKind,
    },
    /// Member template of a dependent scope or object recognized without an
    /// explicit `template` keyword (for example `this->f<int>()` on the
    /// current instantiation, `p->~X<T>()` on a dependent object, or a
    /// dependent type-only qualifier `typename T::X<int>`).
    DependentMember,
    /// C++26 reflection splice template-id without an explicit `template`
    /// keyword (`[: r :]<int>` in a type-only context or `typename [: r :]<int>`).
    SpliceTemplate,
    /// Ill-formed template-id parsed only for diagnostic recovery.
    ErrorRecovery,
}

/// Bitmask flags on [`TemplateIdRecognition::flags`].
pub const TID_QUALIFIED: u8 = 1 << 0;
/// Matching `>` is immediately followed by `(`.
pub const TID_FOLLOWED_BY_LPAREN: u8 = 1 << 1;
/// Parsed inside an enclosing template-argument-list (`!greater_is_op`).
pub const TID_IN_TEMPLATE_ARG: u8 = 1 << 2;
/// The template name is an `operator-function-id` or `literal-operator-id`.
pub const TID_OPERATOR_NAME: u8 = 1 << 3;
/// Valid mask of all [`TemplateIdRecognition::flags`] bits.
pub const TID_FLAGS_MASK: u8 =
    TID_QUALIFIED | TID_FOLLOWED_BY_LPAREN | TID_IN_TEMPLATE_ARG | TID_OPERATOR_NAME;

/// One written template-id's parse-time recognition record (`spec/ast.md`
/// §18.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct TemplateIdRecognition {
    /// Linked written-reference table entry for the template-id's name, when
    /// one exists.
    pub entry: Option<WrittenRefId>,
    /// Written template name (`None` for splice template-ids).
    pub name: Option<DeclName>,
    /// Written source span of the template name token(s).
    pub name_span: Span,
    /// Source location of the opening `<`.
    pub langle: Loc,
    /// Source location of the matching closing `>`.
    pub rangle: Loc,
    /// Syntactic context in which the template-id was parsed.
    pub context: TemplateIdContext,
    /// Bitflags (`TID_*`).
    pub flags: u8,
    /// Enclosing declaration scope at parse time (updated by claims).
    pub enclosing: Option<DeclId>,
    /// Parse-time recognition basis.
    pub basis: TemplateIdRecognitionBasis,
}

impl TemplateIdRecognition {
    /// Whether the template-id was written with a nested-name-specifier.
    #[inline]
    #[must_use]
    pub const fn is_qualified(&self) -> bool {
        self.flags & TID_QUALIFIED != 0
    }

    /// Whether the closing `>` was immediately followed by `(`.
    #[inline]
    #[must_use]
    pub const fn is_followed_by_lparen(&self) -> bool {
        self.flags & TID_FOLLOWED_BY_LPAREN != 0
    }

    /// Whether the template-id was parsed inside an enclosing
    /// template-argument-list.
    #[inline]
    #[must_use]
    pub const fn is_in_template_arg(&self) -> bool {
        self.flags & TID_IN_TEMPLATE_ARG != 0
    }

    /// Whether the template name is an operator-function-id or
    /// literal-operator-id.
    #[inline]
    #[must_use]
    pub const fn is_operator_name(&self) -> bool {
        self.flags & TID_OPERATOR_NAME != 0
    }

    /// Route set recorded on this recognition basis, if any.
    #[inline]
    #[must_use]
    pub const fn route_set(&self) -> Option<RouteSetId> {
        match self.basis {
            TemplateIdRecognitionBasis::AssumedTemplate { routes, .. }
            | TemplateIdRecognitionBasis::LookupFoundTemplate { routes, .. }
            | TemplateIdRecognitionBasis::ClassMemberTemplate { routes, .. } => routes,
            TemplateIdRecognitionBasis::ExplicitTemplateKeyword { .. }
            | TemplateIdRecognitionBasis::InjectedClassName { .. }
            | TemplateIdRecognitionBasis::QualifiedMemberOfKnownTemplate { .. }
            | TemplateIdRecognitionBasis::DependentMember
            | TemplateIdRecognitionBasis::SpliceTemplate
            | TemplateIdRecognitionBasis::ErrorRecovery => None,
        }
    }

    /// Pool range `(start, len)` in `WrittenRefs::template_id_decls`, if any.
    #[inline]
    #[must_use]
    pub const fn found_templates_range(&self) -> Option<(u32, u16)> {
        match self.basis {
            TemplateIdRecognitionBasis::LookupFoundTemplate {
                templates_start,
                templates_len,
                ..
            }
            | TemplateIdRecognitionBasis::ClassMemberTemplate {
                templates_start,
                templates_len,
                ..
            } => Some((templates_start, templates_len)),
            TemplateIdRecognitionBasis::ExplicitTemplateKeyword { .. }
            | TemplateIdRecognitionBasis::AssumedTemplate { .. }
            | TemplateIdRecognitionBasis::InjectedClassName { .. }
            | TemplateIdRecognitionBasis::QualifiedMemberOfKnownTemplate { .. }
            | TemplateIdRecognitionBasis::DependentMember
            | TemplateIdRecognitionBasis::SpliceTemplate
            | TemplateIdRecognitionBasis::ErrorRecovery => None,
        }
    }
}

/// Keys-only storage for written template-id recognition records.
#[derive(Clone, Debug, Default)]
pub(super) struct TemplateIdTable {
    pub(super) recs: Vec<TemplateIdRecognition>,
    pub(super) decls: Vec<DeclId>,
    /// Transient parse-time `entries.len()` when each record was pushed, for
    /// exact rollback in [`WrittenRefs::truncate`]. Never serialized.
    pub(super) entry_marks: Vec<u32>,
    /// Lookup index by linked `WrittenRefId`. Rebuilt on restore.
    pub(super) by_entry: FxHashMap<WrittenRefId, TemplateIdRecognitionId>,
    /// Lookup index by `name_span.lo`. Rebuilt on restore.
    pub(super) by_loc: FxHashMap<Loc, TemplateIdRecognitionId>,
}

impl TemplateIdTable {
    pub(super) fn clear(&mut self) {
        self.recs.clear();
        self.decls.clear();
        self.entry_marks.clear();
        self.by_entry.clear();
        self.by_loc.clear();
    }

    pub(super) fn rebuild_indices(&mut self) {
        self.by_entry.clear();
        self.by_loc.clear();
        self.entry_marks.clear();
        for (i, r) in self.recs.iter().enumerate() {
            let id = TemplateIdRecognitionId::from_index(i);
            if let Some(e) = r.entry {
                self.by_entry.insert(e, id);
            }
            if r.name_span.lo.is_valid() {
                self.by_loc.entry(r.name_span.lo).or_insert(id);
            }
        }
    }
}

impl WrittenRefs {
    /// Records one written template-id recognition record and its minimal set
    /// of found template declarations. Returns `None` without allocating when
    /// written-reference substitution keys are off.
    pub fn record_template_id(
        &mut self,
        mut rec: TemplateIdRecognition,
        found_templates: &[DeclId],
    ) -> Option<TemplateIdRecognitionId> {
        if !self.subst_keys_on() {
            return None;
        }
        let start =
            u32::try_from(self.template_ids.decls.len()).expect("template-id decl pool exhausted");
        let len = u16::try_from(found_templates.len()).unwrap_or(u16::MAX);
        match &mut rec.basis {
            TemplateIdRecognitionBasis::LookupFoundTemplate {
                templates_start,
                templates_len,
                ..
            }
            | TemplateIdRecognitionBasis::ClassMemberTemplate {
                templates_start,
                templates_len,
                ..
            } => {
                *templates_start = start;
                *templates_len = len;
                self.template_ids.decls.extend_from_slice(&found_templates[..usize::from(len)]);
            }
            _ => {}
        }
        let id = TemplateIdRecognitionId::from_index(self.template_ids.recs.len());
        let entry_mark = self.entries.len() as u32;
        if let Some(e) = rec.entry {
            self.template_ids.by_entry.insert(e, id);
        }
        if rec.name_span.lo.is_valid() {
            self.template_ids.by_loc.entry(rec.name_span.lo).or_insert(id);
        }
        self.template_ids.recs.push(rec);
        self.template_ids.entry_marks.push(entry_mark);
        Some(id)
    }

    /// Links a previously recorded template-id recognition record to its
    /// [`WrittenRefId`] entry once the entry is created.
    pub fn link_template_id_entry(&mut self, id: TemplateIdRecognitionId, entry: WrittenRefId) {
        if !self.subst_keys_on() {
            return;
        }
        let Some(rec) = self.template_ids.recs.get_mut(id.index()) else {
            return;
        };
        if let Some(prev) = rec.entry {
            if prev == entry {
                return;
            }
            self.template_ids.by_entry.remove(&prev);
        }
        rec.entry = Some(entry);
        if rec.enclosing.is_none()
            && let Some(row) = self.entries.get(entry.index())
        {
            rec.enclosing = row.enclosing;
        }
        self.template_ids.by_entry.insert(entry, id);
    }

    /// All recorded written template-id recognition records, in parse order.
    #[inline]
    #[must_use]
    pub fn template_id_recognitions(&self) -> &[TemplateIdRecognition] {
        &self.template_ids.recs
    }

    /// Recognition record for written reference `id`, if it names a written
    /// template-id and keys were recorded.
    #[inline]
    #[must_use]
    pub fn template_id_recognition(&self, id: WrittenRefId) -> Option<&TemplateIdRecognition> {
        let tid = *self.template_ids.by_entry.get(&id)?;
        self.template_ids.recs.get(tid.index())
    }

    /// Recognition record whose template name starts at `loc`, if any.
    #[inline]
    #[must_use]
    pub fn template_id_recognition_at(&self, loc: Loc) -> Option<&TemplateIdRecognition> {
        let tid = *self.template_ids.by_loc.get(&loc)?;
        self.template_ids.recs.get(tid.index())
    }

    /// Recognition record by [`TemplateIdRecognitionId`].
    #[inline]
    #[must_use]
    pub fn template_id_recognition_by_id(
        &self,
        id: TemplateIdRecognitionId,
    ) -> Option<&TemplateIdRecognition> {
        self.template_ids.recs.get(id.index())
    }

    /// Minimal set of template declarations found by parse-time lookup for
    /// `rec`. Empty for bases that do not record found templates.
    #[inline]
    #[must_use]
    pub fn template_id_found_templates(&self, rec: &TemplateIdRecognition) -> &[DeclId] {
        let Some((start, len)) = rec.found_templates_range() else {
            return &[];
        };
        let lo = start as usize;
        let hi = lo.saturating_add(usize::from(len));
        self.template_ids.decls.get(lo..hi).unwrap_or(&[])
    }

    /// Updates the route set stored directly on template-id record `id` when
    /// its basis carries routes and does not already store one.
    pub fn set_template_id_routes(&mut self, id: TemplateIdRecognitionId, set: RouteSetId) {
        let Some(rec) = self.template_ids.recs.get_mut(id.index()) else {
            return;
        };
        match &mut rec.basis {
            TemplateIdRecognitionBasis::AssumedTemplate { routes, .. }
            | TemplateIdRecognitionBasis::LookupFoundTemplate { routes, .. }
            | TemplateIdRecognitionBasis::ClassMemberTemplate { routes, .. }
                if routes.is_none() =>
            {
                *routes = Some(set);
            }
            _ => {}
        }
    }

    /// Upgrades a class-template lookup/member basis to `InjectedClassName`
    /// once its linked written reference reports `RefLookup::Injected`.
    pub fn upgrade_template_id_injected(
        &mut self,
        id: TemplateIdRecognitionId,
        class_template: DeclId,
    ) {
        let Some(rec) = self.template_ids.recs.get_mut(id.index()) else {
            return;
        };
        if matches!(
            rec.basis,
            TemplateIdRecognitionBasis::LookupFoundTemplate { kind: TemplateDeclKind::Class, .. }
                | TemplateIdRecognitionBasis::ClassMemberTemplate {
                    kind: TemplateDeclKind::Class,
                    ..
                }
        ) {
            rec.basis = TemplateIdRecognitionBasis::InjectedClassName { class_template };
        }
    }

    /// Appends additional deduplicated found template first-declarations to a
    /// `LookupFoundTemplate` or `ClassMemberTemplate` record.
    pub fn append_template_id_found_templates(
        &mut self,
        id: TemplateIdRecognitionId,
        extra: &[DeclId],
    ) {
        if extra.is_empty() {
            return;
        }
        let Some(rec) = self.template_ids.recs.get(id.index()) else {
            return;
        };
        let Some((start, len)) = rec.found_templates_range() else {
            return;
        };
        let lo = start as usize;
        let hi = lo.saturating_add(usize::from(len));
        let existing = self.template_ids.decls.get(lo..hi).unwrap_or(&[]);
        let mut to_add = Vec::new();
        for &d in extra {
            if !existing.contains(&d) && !to_add.contains(&d) {
                to_add.push(d);
            }
        }
        if to_add.is_empty() {
            return;
        }
        let new_start;
        let new_len;
        if hi == self.template_ids.decls.len() {
            new_start = start;
            self.template_ids.decls.extend_from_slice(&to_add);
            new_len = u16::try_from(usize::from(len) + to_add.len()).unwrap_or(u16::MAX);
        } else {
            let cur: Vec<DeclId> = existing.to_vec();
            new_start = u32::try_from(self.template_ids.decls.len())
                .expect("template-id decl pool exhausted");
            self.template_ids.decls.extend_from_slice(&cur);
            self.template_ids.decls.extend_from_slice(&to_add);
            new_len = u16::try_from(cur.len() + to_add.len()).unwrap_or(u16::MAX);
        }
        if let Some(rec) = self.template_ids.recs.get_mut(id.index()) {
            match &mut rec.basis {
                TemplateIdRecognitionBasis::LookupFoundTemplate {
                    templates_start,
                    templates_len,
                    ..
                }
                | TemplateIdRecognitionBasis::ClassMemberTemplate {
                    templates_start,
                    templates_len,
                    ..
                } => {
                    *templates_start = new_start;
                    *templates_len = new_len;
                }
                _ => {}
            }
        }
    }

    /// Effective interned route-set id for `rec` (§18.16): returns the route
    /// set stored on `rec`, or falls back to the linked written reference's
    /// route set for route-carrying bases.
    #[inline]
    #[must_use]
    pub fn template_id_route_set(&self, rec: &TemplateIdRecognition) -> Option<RouteSetId> {
        match rec.basis {
            TemplateIdRecognitionBasis::AssumedTemplate { routes, .. }
            | TemplateIdRecognitionBasis::LookupFoundTemplate { routes, .. }
            | TemplateIdRecognitionBasis::ClassMemberTemplate { routes, .. } => {
                routes.or_else(|| rec.entry.and_then(|e| self.route_set_id(e)))
            }
            _ => None,
        }
    }

    /// Lookup routes recorded for `rec`, using the same [`Route`] vocabulary
    /// as ordinary-lookup records (§18.16).
    #[inline]
    #[must_use]
    pub fn template_id_routes(&self, rec: &TemplateIdRecognition) -> &[Route] {
        self.template_id_route_set(rec).map_or(&[], |set| self.routes_of(set))
    }

    /// Completeness state of the lookup routes recorded for `rec`.
    #[inline]
    #[must_use]
    pub fn template_id_route_state(&self, rec: &TemplateIdRecognition) -> RouteState {
        match self.template_id_route_set(rec) {
            None => RouteState::NotInScope,
            Some(set) => {
                if self.route_flags_of(set) & super::ROUTES_COMPLETE != 0 {
                    RouteState::Complete
                } else {
                    RouteState::Incomplete
                }
            }
        }
    }

    /// Raw route-set flags (`ROUTES_COMPLETE`, `ROUTES_AMBIGUOUS`) recorded
    /// for `rec`.
    #[inline]
    #[must_use]
    pub fn template_id_route_flags(&self, rec: &TemplateIdRecognition) -> u8 {
        self.template_id_route_set(rec).map_or(0, |set| self.route_flags_of(set))
    }

    /// Updates `enclosing` on template-id recognition records claimed by `d`.
    pub(super) fn claim_template_ids(
        &mut self,
        entries: std::ops::Range<usize>,
        decls: u32,
        d: DeclId,
    ) {
        if self.template_ids.recs.is_empty() {
            return;
        }
        // Linked records whose written reference lies in `entries`: O(|entries|).
        for idx in entries.start..entries.end {
            let wid = WrittenRefId::from_index(idx);
            if let Some(&tid) = self.template_ids.by_entry.get(&wid)
                && let Some(rec) = self.template_ids.recs.get_mut(tid.index())
                && rec.enclosing.is_none_or(|e| e.index() <= decls)
            {
                rec.enclosing = Some(d);
            }
        }
        // Unlinked records whose parse-time entry mark lies in `entries.start..=entries.end`:
        // `entry_marks` is monotonically non-decreasing, so binary-search in O(log N + k).
        let marks = &self.template_ids.entry_marks;
        let lo = marks.partition_point(|&m| (m as usize) < entries.start);
        for (i, &mark) in marks[lo..].iter().enumerate() {
            if (mark as usize) > entries.end {
                break;
            }
            let rec_idx = lo + i;
            if let Some(rec) = self.template_ids.recs.get_mut(rec_idx)
                && rec.entry.is_none()
                && rec.enclosing.is_none_or(|e| e.index() <= decls)
            {
                rec.enclosing = Some(d);
            }
        }
    }

    /// Drops template-id recognition records pushed after rollback mark `m`.
    pub(super) fn truncate_template_ids(&mut self, m: RefMark, old_entries_len: usize) {
        if self.template_ids.recs.is_empty() {
            return;
        }
        let n = m.entries as usize;
        let entries_shrunk = n < old_entries_len;
        // Scan backwards from the tail so no-op rollbacks exit in O(1).
        let mut keep = self.template_ids.recs.len();
        while keep > 0 {
            let i = keep - 1;
            let rec = &self.template_ids.recs[i];
            let drop = if let Some(e) = rec.entry {
                e.index() >= n
            } else if entries_shrunk {
                self.template_ids.entry_marks.get(i).is_some_and(|&mark| (mark as usize) >= n)
            } else {
                false
            };
            if !drop {
                break;
            }
            keep -= 1;
        }
        if keep == self.template_ids.recs.len() {
            return;
        }
        for rec in &self.template_ids.recs[keep..] {
            if let Some(e) = rec.entry {
                self.template_ids.by_entry.remove(&e);
            }
            if rec.name_span.lo.is_valid() {
                self.template_ids.by_loc.remove(&rec.name_span.lo);
            }
        }
        self.template_ids.recs.truncate(keep);
        self.template_ids.entry_marks.truncate(keep);
        let decl_end = self
            .template_ids
            .recs
            .iter()
            .filter_map(|r| r.found_templates_range().map(|(s, l)| s as usize + usize::from(l)))
            .max()
            .unwrap_or(0);
        self.template_ids.decls.truncate(decl_end);
        // Re-insert any earlier record at the same location whose `by_loc` entry
        // was removed if two records shared a location.
        for (i, rec) in self.template_ids.recs.iter().enumerate() {
            if rec.name_span.lo.is_valid() {
                self.template_ids
                    .by_loc
                    .entry(rec.name_span.lo)
                    .or_insert_with(|| TemplateIdRecognitionId::from_index(i));
            }
        }
    }

    /// Memory report row for template-id recognition records (`None` when
    /// substitution keys are off).
    #[must_use]
    pub fn template_ids_mem_row(&self) -> Option<MemRow> {
        if !self.subst_keys_on() {
            return None;
        }
        let t = &self.template_ids;
        let rec = size_of::<TemplateIdRecognition>() as u64;
        let decl = size_of::<DeclId>() as u64;
        let mark = size_of::<u32>() as u64;
        let by_e = size_of::<(WrittenRefId, TemplateIdRecognitionId)>() as u64;
        let by_l = size_of::<(Loc, TemplateIdRecognitionId)>() as u64;
        let live = t.recs.len() as u64 * rec
            + t.decls.len() as u64 * decl
            + t.entry_marks.len() as u64 * mark
            + t.by_entry.len() as u64 * by_e
            + t.by_loc.len() as u64 * by_l;
        let reserved = t.recs.capacity() as u64 * rec
            + t.decls.capacity() as u64 * decl
            + t.entry_marks.capacity() as u64 * mark
            + t.by_entry.capacity() as u64 * by_e
            + t.by_loc.capacity() as u64 * by_l;
        Some(MemRow::new("written_refs.template_ids", t.recs.len() as u64, live, reserved))
    }
}
