//! What an instantiation finds in the object's class for the first name of
//! a member-access qualifier (spec/ast.md §18.16.10, WP-5770).
//!
//! `t.legacy::B::m()` looks `legacy` up in the class of `t` first
//! ([basic.lookup.qual.general]/2). Where a specialization can find
//! something else there than the definition context did, the entry is a
//! *site* here ([`ObjectSite`]) and each lookup a specialization makes is a
//! row of it ([`ObjectLookup`]). The rows are made from the lookup the
//! instantiation itself runs, never from the definition's routes, and the
//! recorder looks nothing up of its own: what is not known is a gap
//! ([`ObjectLookupGaps`]), never "not found".

use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use super::{
    DefOnlyObject, DefOnlySite, DependentBaseAnswer, QualLink, RefRole, WrittenRefId, WrittenRefs,
};
use crate::Ast;
use crate::ids::{ArgListId, DeclId};
use crate::linkage::Linkage;

/// How the first component of the qualifier is written (spec/ast.md
/// §18.16.10, WP-5770).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, kiln_snap::Snap)]
pub enum ObjectSiteForm {
    /// A name (`t.legacy::B::m()`).
    #[default]
    Name,
    /// A template-id without `template` (`t.X<int>::m()`).
    TemplateId,
    /// A template-id behind `template` (`t.template X<int>::m()`).
    TemplateKeyword,
    /// Any component behind the leading `::` (`t.::legacy::B::m()`): the
    /// object's class is recorded, and nothing is looked up in it.
    Rooted,
}

impl ObjectSiteForm {
    /// Every form, in the order of the stored value.
    pub const ALL: [Self; 4] = [Self::Name, Self::TemplateId, Self::TemplateKeyword, Self::Rooted];

    /// The form's name in the dump (§18.7.5).
    pub fn name(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::TemplateId => "template-id",
            Self::TemplateKeyword => "template-kw",
            Self::Rooted => "rooted",
        }
    }
}

/// What a specialization's lookup of the first component in the object's
/// class found (spec/ast.md §18.16.10, WP-5770). Access is not part of it: a
/// member that is private counts as found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, kiln_snap::Snap)]
pub enum ObjectLookupOutcome {
    /// The class has no such member, or the object is no class: the
    /// definition context's answer holds.
    NotFound,
    /// The class's member names what the definition context found.
    Same,
    /// The class's member names something else, or the definition context
    /// found nothing.
    Different,
    /// The class has such a member, and whether it names what the
    /// definition context found is not known.
    Undecided,
    /// The lookup in the class is ambiguous ([class.member.lookup]/6).
    Ambiguous,
    /// The qualifier starts with `::` ([`ObjectSiteForm::Rooted`]): nothing
    /// is looked up in the class.
    NotLookedUp,
}

impl ObjectLookupOutcome {
    /// Every outcome, in the order of the stored value.
    pub const ALL: [Self; 6] = [
        Self::NotFound,
        Self::Same,
        Self::Different,
        Self::Undecided,
        Self::Ambiguous,
        Self::NotLookedUp,
    ];

    /// The outcome's name in the dump (§18.7.5).
    pub fn name(self) -> &'static str {
        match self {
            Self::NotFound => "not-found",
            Self::Same => "same",
            Self::Different => "different",
            Self::Undecided => "undecided",
            Self::Ambiguous => "ambiguous",
            Self::NotLookedUp => "not-looked-up",
        }
    }

    /// Whether the definition context's answer is proven to hold for the
    /// specialization.
    pub fn keeps_definition(self) -> bool {
        matches!(self, Self::NotFound | Self::Same | Self::NotLookedUp)
    }
}

/// Why the rows of a site do not say everything the unit's instantiations
/// did (spec/ast.md §18.16.10, WP-5770).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct ObjectLookupGaps(u8);

impl ObjectLookupGaps {
    /// A specialization was instantiated for which the answer of the
    /// object's class is not known: the class is incomplete, the object is
    /// reached through `operator->`, or the name is no plain identifier.
    pub const NOT_KNOWN: Self = Self(1);
    /// A lookup ran where no single specialization can be named.
    pub const NO_SPECIALIZATION: Self = Self(2);
    /// The member access of the site is not known, so a lookup for it could
    /// not have been recorded.
    pub const NO_ACCESS: Self = Self(4);
    /// A module image or its importer lacks a declaration of a row.
    pub const NOT_CARRIED: Self = Self(8);

    /// Every gap with its name in the dump (§18.7.5), in bit order.
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::NOT_KNOWN, "not-known"),
        (Self::NO_SPECIALIZATION, "no-specialization"),
        (Self::NO_ACCESS, "no-access"),
        (Self::NOT_CARRIED, "not-carried"),
    ];

    /// No gap: every instantiation of the site in this unit has its row.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether each gap of `other` is one of these.
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The stored bits.
    pub fn bits(self) -> u8 {
        self.0
    }

    /// The gaps of stored bits, `None` for an unknown one.
    pub fn from_bits(bits: u8) -> Option<Self> {
        (bits < 16).then_some(Self(bits))
    }

    fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

/// The object of a member access whose qualifier's first name was looked up
/// (spec/ast.md §18.16.10, WP-5770).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum ObjectClass {
    /// Of this class, in which the name was looked up.
    Known(DeclId),
    /// Of no class: nothing is looked up in it.
    NoClass,
    /// Of a class that a module image does not carry (one declared in a
    /// function, a member class): what it has under another name is not
    /// known. A row that knows the class replaces this one.
    NotCarried,
}

/// One lookup of a site's name in the object's class (spec/ast.md §18.16.10,
/// WP-5770). The declaration ids are this unit's: a client that compares
/// units uses [`Ast::object_lookup_keys`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct ObjectLookup {
    /// The specialization the lookup ran for.
    pub spec: DeclId,
    /// The object's class. For [`ObjectClass::NoClass`] nothing is found.
    pub class: ObjectClass,
    /// What it found.
    pub outcome: ObjectLookupOutcome,
    /// What the found member names: `None` when nothing was found or the
    /// lookup is ambiguous.
    pub entity: Option<DeclId>,
}

impl ObjectLookup {
    fn well_formed(&self) -> bool {
        use ObjectLookupOutcome as O;
        self.entity.is_some() == matches!(self.outcome, O::Same | O::Different | O::Undecided)
            && (self.class != ObjectClass::NoClass
                || matches!(self.outcome, O::NotFound | O::NotLookedUp))
    }
}

/// The first component of a member-access qualifier that a specialization
/// can look up in the object's class (spec/ast.md §18.16.10, WP-5770), or
/// could without the `::` before it ([`ObjectSiteForm::Rooted`]).
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct ObjectSite {
    /// Why a specialization can look the name up again.
    pub site: DefOnlySite,
    /// Whether the object's class has a dependent base, as
    /// [`super::DefOnlyRoutes::object_dependent_base`].
    pub object_dependent_base: DependentBaseAnswer,
    /// Whether an explicit specialization can replace the object's class:
    /// true but for a class declared in a function ([temp.expl.spec]/2).
    pub replaceable: bool,
    /// How the component is written.
    pub form: ObjectSiteForm,
    gaps: ObjectLookupGaps,
    /// The member access behind the qualifier has its entry, through which
    /// an instantiation finds the site.
    linked: bool,
    rows: Vec<ObjectLookup>,
}

impl ObjectSite {
    /// A site without rows.
    pub fn new(object: DefOnlyObject, replaceable: bool, form: ObjectSiteForm) -> Self {
        Self {
            site: object.site,
            object_dependent_base: object.dependent_base,
            replaceable,
            form,
            gaps: ObjectLookupGaps::default(),
            linked: false,
            rows: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(super) fn with_rows(mut self, rows: Vec<ObjectLookup>) -> Self {
        self.rows = rows;
        self
    }

    /// The lookups this unit's specializations made, one row each, in no
    /// particular order. They are evidence only of these: a site with no
    /// row and no gap was not instantiated here, which proves nothing.
    pub fn rows(&self) -> &[ObjectLookup] {
        &self.rows
    }

    /// What the rows do not say. A site with a gap can have been
    /// instantiated with any result.
    pub fn gaps(&self) -> ObjectLookupGaps {
        let mut gaps = self.gaps;
        if !self.linked {
            gaps.insert(ObjectLookupGaps::NO_ACCESS);
        }
        gaps
    }

    /// Whether this unit's record shows a specialization for which the
    /// definition context's answer is not proven: a row with another
    /// result, or a gap.
    pub fn contradicts_definition(&self) -> bool {
        !self.gaps().is_empty() || self.rows.iter().any(|r| !r.outcome.keeps_definition())
    }

    /// Whether the site has a row or a gap, so that a dump line names it.
    fn has_evidence(&self) -> bool {
        !self.rows.is_empty() || !self.gaps().is_empty()
    }
}

/// The name of an [`ObjectLookup`] that is the same in every unit
/// (spec/ast.md §18.16.10, WP-5770).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectLookupKey {
    /// The file of the site's name, as the unit opened it.
    pub file: String,
    /// The byte offset of the site's name in `file`.
    pub offset: u32,
    /// The template arguments of the specialization, outermost template
    /// first, each list in its `<>`.
    pub args: String,
}

/// The sites, and how an instantiation finds one.
#[derive(Clone, Debug, Default)]
pub(super) struct ObjectLookupTable {
    pub(super) sites: FxHashMap<WrittenRefId, ObjectSite>,
    /// The site by the location of the member name behind the qualifier,
    /// which the member access keeps through every substitution. `None` for
    /// a location two sites claim.
    members: FxHashMap<Loc, Option<WrittenRefId>>,
    pub(super) seen: FxHashSet<(WrittenRefId, ObjectLookup)>,
}

impl ObjectLookupTable {
    /// The table of the stored `sites`. The links are made by
    /// [`WrittenRefs::relink_object_sites`].
    pub(super) fn from_sites(sites: Vec<(WrittenRefId, ObjectSite)>) -> Self {
        let seen = sites.iter().flat_map(|(id, s)| s.rows.iter().map(|&r| (*id, r))).collect();
        Self { sites: sites.into_iter().collect(), members: FxHashMap::default(), seen }
    }

    pub(super) fn truncate(&mut self, n: usize) {
        if self.sites.is_empty() {
            return;
        }
        self.sites.retain(|id, _| id.index() < n);
        self.members.retain(|_, id| id.is_none_or(|id| id.index() < n));
        self.seen.retain(|(id, _)| id.index() < n);
    }

    /// The live and the reserved bytes.
    pub(super) fn memory(&self) -> (u64, u64) {
        let site = (size_of::<(WrittenRefId, ObjectSite)>() * 2) as u64;
        let member = (size_of::<(Loc, Option<WrittenRefId>)>() * 2) as u64;
        let seen = (size_of::<(WrittenRefId, ObjectLookup)>() * 2) as u64;
        let row = size_of::<ObjectLookup>() as u64;
        let sum = |f: &dyn Fn(&ObjectSite) -> usize| {
            self.sites.values().map(|s| f(s) as u64 * row).sum::<u64>()
        };
        let live = self.sites.len() as u64 * site
            + self.members.len() as u64 * member
            + self.seen.len() as u64 * seen
            + sum(&|s| s.rows.len());
        let reserved = self.sites.capacity() as u64 * site
            + self.members.capacity() as u64 * member
            + self.seen.capacity() as u64 * seen
            + sum(&|s| s.rows.capacity());
        (live, reserved)
    }
}

impl WrittenRefs {
    /// The site entry `id` is (§18.16.10, WP-5770), `None` for an entry that
    /// no specialization looks up in the object's class again. Only the
    /// first component of a qualifier is a site.
    #[inline]
    pub fn object_site(&self, id: WrittenRefId) -> Option<&ObjectSite> {
        if self.object_lookups.sites.is_empty() {
            return None;
        }
        self.object_lookups.sites.get(&id)
    }

    /// The sites in entry order.
    pub fn object_sites(&self) -> impl Iterator<Item = (WrittenRefId, &ObjectSite)> {
        let mut ids: Vec<WrittenRefId> = self.object_lookups.sites.keys().copied().collect();
        ids.sort_unstable();
        ids.into_iter().map(|id| (id, &self.object_lookups.sites[&id]))
    }

    /// The site the qualifier that ends in entry `id` starts with, `id`
    /// itself included. `None` for a qualifier that is no site.
    pub fn object_site_root(&self, id: WrittenRefId) -> Option<WrittenRefId> {
        if self.object_lookups.sites.is_empty() {
            return None;
        }
        let mut root = id;
        loop {
            match self.get(root).qualifier.link() {
                QualLink::None | QualLink::Global => break,
                QualLink::Entry(q) if q.index() < root.index() => root = q,
                QualLink::Specifier | QualLink::Entry(_) => return None,
            }
        }
        self.object_lookups.sites.contains_key(&root).then_some(root)
    }

    /// Makes entry `id` a site. Nothing when off.
    pub fn note_object_site(&mut self, id: WrittenRefId, site: ObjectSite) {
        if self.on {
            self.object_lookups.seen.extend(site.rows.iter().map(|&r| (id, r)));
            self.object_lookups.sites.insert(id, site);
        }
    }

    /// Links entry `id`, if it is the name behind the qualifier of a site,
    /// to the site by where the member access has it.
    pub fn link_object_site(&mut self, id: WrittenRefId) {
        if self.object_lookups.sites.is_empty() || self.get(id).role == RefRole::Nns {
            return;
        }
        let Some(root) = self.object_site_root(id).filter(|&root| root != id) else { return };
        // A destructor's access has its `~` or the name behind it.
        let tilde = self.tilde(id);
        let name = self.expr_lo(id).unwrap_or(self.get(id).range.lo);
        let named = self.claim_member_name(root, name);
        let linked = tilde.is_none_or(|at| self.claim_member_name(root, at)) && named;
        if let Some(site) = self.object_lookups.sites.get_mut(&root) {
            site.linked = linked;
        }
    }

    /// Makes `at` the member name of site `root`; false if another site has
    /// it.
    fn claim_member_name(&mut self, root: WrittenRefId, at: Loc) -> bool {
        let table = &mut self.object_lookups;
        let claimed = *table.members.entry(at).or_insert(Some(root));
        let linked = claimed == Some(root);
        if !linked {
            // Two sites at one location: no lookup says which one it is for.
            table.members.insert(at, None);
            if let Some(site) = claimed.and_then(|other| table.sites.get_mut(&other)) {
                site.linked = false;
            }
        }
        linked
    }

    /// Links the sites of a table read from a file: `ids` are its entries.
    pub fn relink_object_sites(&mut self, ids: impl Iterator<Item = WrittenRefId>) {
        if !self.object_lookups.sites.is_empty() {
            ids.for_each(|id| self.link_object_site(id));
        }
    }

    /// The site of the member access whose member name is at `at`.
    #[inline]
    pub fn object_site_at(&self, at: Loc) -> Option<WrittenRefId> {
        if self.object_lookups.members.is_empty() {
            return None;
        }
        self.object_lookups.members.get(&at).copied().flatten()
    }

    /// Records one lookup of site `id`; the same one again is no new row.
    pub fn note_object_lookup(&mut self, id: WrittenRefId, row: ObjectLookup) {
        debug_assert!(row.well_formed(), "{row:?}");
        let table = &mut self.object_lookups;
        if !self.on || table.seen.contains(&(id, row)) {
            return;
        }
        let Some(site) = table.sites.get_mut(&id) else { return };
        table.seen.insert((id, row));
        let lost = ObjectClass::NotCarried;
        let same = |r: &&mut ObjectLookup| {
            (r.class == lost || row.class == lost)
                && ObjectLookup { class: row.class, ..**r } == row
        };
        match site.rows.iter_mut().find(same) {
            Some(r) if r.class == lost => *r = row,
            Some(_) => {}
            None => site.rows.push(row),
        }
    }

    /// Records that the rows of site `id` do not say everything.
    pub fn note_object_lookup_gap(&mut self, id: WrittenRefId, gap: ObjectLookupGaps) {
        if self.on
            && let Some(site) = self.object_lookups.sites.get_mut(&id)
        {
            site.gaps.insert(gap);
        }
    }

    /// Whether stored site `id` is one the recorder makes: a component
    /// without another before it, whose rows are well formed and distinct
    /// and fit its form.
    pub(super) fn object_site_well_formed(entry: &super::WrittenRef, site: &ObjectSite) -> bool {
        let mut seen = FxHashSet::default();
        let rooted = site.form == ObjectSiteForm::Rooted;
        let root = if rooted { QualLink::Global } else { QualLink::None };
        entry.role == RefRole::Nns
            && entry.qualifier.link() == root
            && ObjectLookupGaps::from_bits(site.gaps.0).is_some()
            && site.rows.iter().all(|r| {
                r.well_formed()
                    && (r.outcome == ObjectLookupOutcome::NotLookedUp) == rooted
                    && seen.insert(*r)
            })
    }

    /// The dump's `obj-lookup=` field (§18.7.5), nothing for a site without
    /// evidence: nothing in it depends on the unit but which
    /// specializations it has.
    pub(super) fn dump_object_site(site: &ObjectSite, ast: &Ast, out: &mut String) {
        if !site.has_evidence() {
            return;
        }
        out.push_str(" obj-lookup=");
        out.push_str(site.site.name());
        out.push_str(",base=");
        out.push_str(site.object_dependent_base.name());
        out.push(',');
        out.push_str(site.form.name());
        if site.replaceable {
            out.push_str(",replaceable");
        }
        out.push(':');
        let gaps = site.gaps();
        let mut items: Vec<String> = ObjectLookupGaps::ALL
            .iter()
            .filter(|(g, _)| gaps.contains(*g))
            .map(|(_, name)| format!("incomplete({name})"))
            .collect();
        let mut rows: Vec<String> = site
            .rows
            .iter()
            .zip(ast.object_lookup_args(site))
            .map(|(r, args)| {
                let mut s = match args {
                    Some(args) => format!("{{{args}}}"),
                    None => "{no-key}".to_owned(),
                };
                s.push('=');
                s.push_str(r.outcome.name());
                if let Some(d) = r.entity {
                    s.push('(');
                    s.push_str(&crate::dump::AstNames::new(ast).decl_key(d));
                    s.push(')');
                }
                s
            })
            .collect();
        rows.sort();
        rows.dedup();
        items.extend(rows);
        out.push_str(&items.join(";"));
    }
}

impl Ast {
    /// The keys of the rows of site `id`, parallel to
    /// [`ObjectSite::rows`], each the same in every unit that makes the
    /// same specialization of the same text (spec/ast.md §18.16.10,
    /// WP-5770): where the site's name is written, and the specialization's
    /// printed arguments. `None` when no such name exists: the site is in a
    /// macro expansion, an argument names something another unit can have
    /// under the same spelling (a closure, an unnamed or internal type), or
    /// two specializations of the site print alike. A row without a key
    /// still counts: it can only not be compared between units.
    #[expect(clippy::disallowed_methods, reason = "position: object-lookup row key")]
    pub fn object_lookup_keys(
        &self,
        sm: &SourceManager,
        id: WrittenRefId,
    ) -> Vec<Option<ObjectLookupKey>> {
        let Some(site) = self.written_refs.object_site(id) else { return Vec::new() };
        let at = self.written_refs.get(id).range.lo;
        let place = if at.is_macro() { None } else { sm.offset_of(at) };
        self.object_lookup_args(site)
            .into_iter()
            .map(|args| {
                let (file, offset) = place?;
                Some(ObjectLookupKey { file: sm.file_name(file).to_owned(), offset, args: args? })
            })
            .collect()
    }

    /// The `args` of [`Self::object_lookup_keys`].
    fn object_lookup_args(&self, site: &ObjectSite) -> Vec<Option<String>> {
        let mut specs: FxHashMap<DeclId, Option<String>> = FxHashMap::default();
        let mut users: FxHashMap<String, u32> = FxHashMap::default();
        for r in &site.rows {
            let spec = self.first(r.spec);
            specs.entry(spec).or_insert_with(|| {
                let args = self.stable_spec_args(r.spec);
                if let Some(args) = &args {
                    *users.entry(args.clone()).or_default() += 1;
                }
                args
            });
        }
        let unique = |args: &String| users.get(args) == Some(&1);
        site.rows.iter().map(|r| specs[&self.first(r.spec)].clone().filter(unique)).collect()
    }

    /// The canonical template arguments of specialization `d` and of every
    /// specialization it is in, outermost first, or `None` where another
    /// unit can print a different specialization the same way.
    fn stable_spec_args(&self, d: DeclId) -> Option<String> {
        const MAX_CTX: usize = 1024;
        let names = crate::dump::AstNames {
            key: true,
            exact_floats: true,
            ..crate::dump::AstNames::new(self)
        };
        let mut lists: Vec<(DeclId, ArgListId)> = Vec::new();
        let mut cur = Some(d);
        for _ in 0..MAX_CTX {
            let Some(c) = cur else { break };
            if let Some((_, info)) = self.spec_info(c) {
                lists.push((c, self.types.canonical_args(info.args)));
            }
            let pattern = self.spec_info(c).map_or(c, |(_, info)| info.template);
            cur = self
                .closure_owner(c)
                .or_else(|| names.subst_friend_origin(pattern).map(|(_, owner)| owner))
                .or_else(|| self.decls.get(c).ctx());
        }
        if cur.is_some() || lists.is_empty() {
            return None;
        }
        let mut out = String::new();
        for &(c, l) in lists.iter().rev() {
            let flags = self.types.arg_list_flags(l);
            if flags.intersects(crate::types::TypeFlags::DEPENDENT)
                || flags.intersects(crate::types::TypeFlags::INSTANTIATION_DEPENDENT)
                || !matches!(self.args_linkage(l), Linkage::External | Linkage::Module)
            {
                return None;
            }
            crate::types::write_arg_list_scoped_of(&self.types, &names, c, l, &mut out);
        }
        // A closure or an unnamed class in an inline function has linkage
        // but no name: its location would be the unit's path to the file.
        let unnamed = ["(lambda", "(unnamed", "(anonymous"];
        (!unnamed.iter().any(|u| out.contains(u))).then_some(out)
    }
}
