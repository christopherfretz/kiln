//! The spellings of a substitution key's converted arguments and of the
//! `decltype` types in its root (spec/ast.md §18.14.13, WP-5118).
//!
//! A key names its substitution by canonical arguments (§18.14.1) and its
//! root can hold canonical types (§18.14.10). A tooling client that checks
//! an edit against a key needs, for each converted argument and each
//! `decltype` type the key shows, the written form it came from, or to
//! know that there is none. The table keeps one small record per key whose
//! opening site converted a template-id ([`KeySpelling`]: the sugared
//! converted arguments, how many came from written arguments, whether the
//! template-id was written or formed, and the root before it was
//! canonicalized); [`WrittenRefs::subst_spellings`] classifies every item
//! on demand, so a key that nobody queries costs one map entry.

use std::fmt::Write as _;

use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::ids::{ArgListId, QualType, TypeId};
use crate::types::{ArgView, Nns, TypeContext, TypeOfOperand, TypeView};

use super::named::Named;
use super::{RootTag, SubstKeyId, SubstKind, WrittenRefs};

/// What a key's opening site knew of the template-id it converted
/// (§18.14.13): kept per committed key that has one, never for others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct KeySpelling {
    /// The converted arguments as the key's first completed run converted
    /// them, sugared (one per template parameter, a trailing pack one
    /// `Pack`, aligned with the key's canonical `args`).
    pub args: ArgListId,
    /// How many leading positions of `args` were converted from arguments
    /// of the template-id; [`rest`](Self::rest) says where the others
    /// came from.
    pub written: u16,
    /// Where the positions from [`written`](Self::written) on came from.
    pub rest: SpellingRest,
    /// The template-id was formed by the compiler (substituting an
    /// enclosing pattern, or an implicit use), not written in the source:
    /// its arguments are the substituted forms of the arguments the
    /// enclosing pattern wrote.
    pub formed: bool,
    /// The root's type as the run built it, before a definition-time root
    /// was canonicalized (§18.14.10), when that changed it.
    pub root: Option<QualType>,
    /// The number of keys committed before the key's run opened: the keys
    /// its run committed (the records it made) are those from this index
    /// up to the key itself. A delegated key's record is borrowed only
    /// when it was made in this run.
    pub run_start: u32,
    /// A later run of the key converted a template-id whose sugar differs
    /// from the record's in more than the names of template parameters, or
    /// names another declaration by the same text: the
    /// record holds the sugar of whichever run formed the key first, which
    /// depends on instantiation order.
    pub order_dependent: bool,
}

// §18.14.13 Cost: a record is 20 bytes (24 with its key in the table).
const _: () = assert!(size_of::<KeySpelling>() == 20);

impl KeySpelling {
    /// Whether `other`, another run's record of the same key, spells the
    /// key as this record does: sugared arguments and root that
    ///
    /// - print the same when a template parameter counts by its position
    ///   (depth, index, pack-ness, and a constant parameter's type), or by
    ///   where it is written, and not by its name;
    /// - have their `decltype` operands at the same source positions;
    /// - name the same ([`Named`]): a text does not say which `h` a call
    ///   finds, nor what a `...` stands for.
    ///
    /// The key fixes the canonical arguments, so nothing a run makes can
    /// depend on a parameter's name (WP-5693). How the arguments were
    /// obtained (written positions, rest, formed) is not compared: a
    /// definition writes a template-id that each substitution of it then
    /// forms again, with the same forms.
    pub fn spells_as(&self, ast: &crate::Ast, other: &KeySpelling) -> bool {
        if self.args == other.args && self.root == other.root {
            return true;
        }
        let ((a, at), (b, bt)) = (printed(ast, self), printed(ast, other));
        at == bt
            && crate::types::same_but_parm_names(&a, &b, |p, q| ast.same_written_parm(p, q))
            && Named::of(ast, self.args, self.root)
                .same_as(ast, &Named::of(ast, other.args, other.root))
    }
}

/// A record's sugared arguments and root as [`KeySpelling::spells_as`]
/// compares them: their text, template parameters by position, and the
/// source positions of their `decltype` types' operands.
fn printed(ast: &crate::Ast, s: &KeySpelling) -> (String, Vec<kiln_source::Loc>) {
    let names = crate::diag_names::DiagNames::new(ast, None, 22).with_param_positions();
    let mut out = String::new();
    for &x in ast.types.args(s.args) {
        crate::types::write_template_arg(&ast.types, &names, x, &mut out);
        out.push('\0');
    }
    let mut items = vec![Item::Args(s.args)];
    if let Some(q) = s.root {
        out.push('\u{1}');
        crate::types::write_type(
            &ast.types,
            &names,
            q,
            crate::types::PrintOptions::default(),
            &mut out,
        );
        items.push(Item::Ty(q));
    }
    let at = decltypes_of(&ast.types, &items, false)
        .into_iter()
        .filter_map(|q| match ast.types.view(q.ty()) {
            TypeView::Decltype { expr, .. } => Some(ast.begin_loc(expr)),
            _ => None,
        })
        .collect();
    (out, at)
}

/// Where a [`KeySpelling`]'s positions past its written ones came from
/// (§18.14.13).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, kiln_snap::Snap)]
#[repr(u8)]
pub enum SpellingRest {
    /// The parameters' default template arguments, formed during the
    /// conversion ([temp.arg.general]/9).
    #[default]
    Default = 0,
    /// Deduction (a function template's or a partial specialization's
    /// arguments, the explicitly specified ones included).
    Deduced = 1,
    /// A specialization's arguments (the constraints of a member of a
    /// class template specialization).
    Specialization = 2,
}

impl SpellingRest {
    /// The reason of an item at such a position.
    pub fn reason(self) -> CanonicalOnly {
        match self {
            SpellingRest::Default => CanonicalOnly::Default,
            SpellingRest::Deduced => CanonicalOnly::Deduced,
            SpellingRest::Specialization => CanonicalOnly::Specialization,
        }
    }

    /// The rest from its [`SpellingRest as u8`](Self) value.
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(SpellingRest::Default),
            1 => Some(SpellingRest::Deduced),
            2 => Some(SpellingRest::Specialization),
            _ => None,
        }
    }
}

/// One item of a key that has a spelling (§18.14.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpellingSite {
    /// Converted argument `index` of the key's `args` (one per template
    /// parameter); `elem` is the element of a pack.
    Arg {
        /// The position in `args`.
        index: u16,
        /// The element of a pack argument.
        elem: Option<u16>,
    },
    /// Argument `index` of a `PartialMatch` key's deduced list.
    Deduced {
        /// The position in the deduced list.
        index: u16,
        /// The element of a pack argument.
        elem: Option<u16>,
    },
    /// The `ordinal`-th distinct `decltype` type in converted argument
    /// `index` of the key's canonical `args`, in print order.
    ArgDecltype {
        /// The position in `args`.
        index: u16,
        /// The type's ordinal in the argument.
        ordinal: u16,
    },
    /// The `ordinal`-th distinct `decltype` type in root slot `slot`, in
    /// print order.
    Decltype {
        /// The root slot.
        slot: u16,
        /// The type's ordinal in the slot.
        ordinal: u16,
    },
}

/// The written form of an item (§18.14.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpellingForm {
    /// A converted argument, sugared.
    Arg(crate::types::TemplateArg),
    /// A `decltype` type that carries its own operand expression.
    Type(QualType),
}

/// Why an item has no written form (§18.14.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CanonicalOnly {
    /// The argument was formed from its parameter's default template
    /// argument during the conversion: no use wrote it. The default is
    /// written in the template head; its substitution has its own
    /// `DefaultArg` key or delegation.
    Default,
    /// The key's arguments are a specialization's canonical arguments
    /// (`PartialMatch`, `BaseClause`, `VarInit`, `ConstexprBody`): the
    /// template-ids at the key's places spell them, not the key.
    Specialization,
    /// The argument was deduced (`Deduction` keys, a `PartialMatch` key's
    /// deduced list).
    Deduced,
    /// The key's run recorded no spelling (a `Satisfaction` key, a
    /// substitution its site did not convert from a template-id, a key
    /// carried from a module image whose spelling the importer could not
    /// build).
    NotRecorded,
    /// The `decltype` type exists only canonically: neither the key's
    /// sugared arguments nor its root as built, nor those of the keys it
    /// delegates to, hold a `decltype` with an operand of its profile
    /// (the dump prints the profile's first spelling in the unit, which
    /// need not be this key's).
    ProfileOnly,
    /// The parameter's argument failed to substitute: a partial mapping's
    /// failed slot (the key's `(no value)`, §18.14.11) has no converted
    /// argument to spell.
    Failed,
    /// The `decltype` type's written form is only in the record of a key
    /// the key delegates to that an earlier run made (a key shared with
    /// another template's substitution): that record carries the earlier
    /// run's sugar, which can name another template's parameters.
    SharedDelegation,
}

/// An item's spelling (§18.14.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Spelling {
    /// As written in the source: an argument of a written template-id, or
    /// a `decltype` type with its operand.
    Written(SpellingForm),
    /// An argument of a template-id the compiler formed by substitution:
    /// the substituted form of the argument the enclosing pattern wrote.
    Formed(SpellingForm),
    /// No written form, and why.
    CanonicalOnly(CanonicalOnly),
}

impl CanonicalOnly {
    /// The dump's spelling of the reason.
    pub fn spelling(self) -> String {
        match self {
            CanonicalOnly::Default => "default".to_owned(),
            CanonicalOnly::Specialization => "specialization".to_owned(),
            CanonicalOnly::Deduced => "deduced".to_owned(),
            CanonicalOnly::NotRecorded => "not-recorded".to_owned(),
            CanonicalOnly::ProfileOnly => "profile-only".to_owned(),
            CanonicalOnly::Failed => "failed".to_owned(),
            CanonicalOnly::SharedDelegation => "shared-delegation".to_owned(),
        }
    }
}

impl WrittenRefs {
    /// Records key `id`'s spelling (§18.14.13). Nothing when keys are off.
    pub fn set_subst_spelling(&mut self, id: SubstKeyId, s: KeySpelling) {
        if self.subst_keys_on() {
            self.subst.key_spelling.insert(id, s);
        }
    }

    /// Whether `s`, another run of committed key `id`, spells the key
    /// differently from its record (§18.14.13): [`KeySpelling::spells_as`]
    /// fails, or `s` is order-dependent itself (a module's record). False
    /// for a key without a record.
    pub fn subst_spelling_differs(
        &self,
        ast: &crate::Ast,
        id: SubstKeyId,
        s: &KeySpelling,
    ) -> bool {
        self.subst_spelling(id).is_some_and(|r| s.order_dependent || !r.spells_as(ast, s))
    }

    /// Marks key `id`'s record order-dependent (§18.14.13): another run
    /// spelled the key differently ([`Self::subst_spelling_differs`]).
    pub fn mark_subst_spelling_order_dependent(&mut self, id: SubstKeyId) {
        if let Some(r) = self.subst.key_spelling.get_mut(&id) {
            r.order_dependent = true;
        }
    }

    /// Key `id`'s recorded spelling (§18.14.13), if its site recorded one.
    pub fn subst_spelling(&self, id: SubstKeyId) -> Option<&KeySpelling> {
        self.subst.key_spelling.get(&id)
    }

    /// The faults of the recorded spellings (§18.14.13), for
    /// `KILN_VERIFY_WRITTEN_REFS`: a record whose arguments are not its
    /// key's canonical arguments, more written positions than arguments,
    /// or a root type for a key whose root is no single type.
    pub fn subst_spelling_faults(&self, types: &TypeContext) -> Vec<String> {
        let mut ids: Vec<_> = self.subst.key_spelling.keys().copied().collect();
        ids.sort_unstable();
        let mut out = Vec::new();
        for id in ids {
            let s = self.subst.key_spelling[&id];
            let n = types.args(s.args).len();
            let fault = if id.index() >= self.subst.keys.len() {
                Some("names no key")
            } else if types.canonical_args(s.args) != self.subst_key(id).args {
                Some("has arguments that are not the key's canonical arguments")
            } else if usize::from(s.written) > n {
                Some("has more written positions than arguments")
            } else if s.run_start as usize > id.index() {
                Some("has a run that starts after its key")
            } else if s.root.is_some()
                && !matches!(self.subst_root(id), [x] if x.tag == RootTag::Type)
            {
                Some("has a root type but the key's root is no single type")
            } else {
                None
            };
            if let Some(f) = fault {
                out.push(format!("substitution key {}'s spelling {f}", id.index()));
            }
        }
        out
    }

    /// Every converted argument and every `decltype` type of key `id`'s
    /// root, each with its spelling (§18.14.13), in order: the arguments
    /// by position (a pack's elements each), a `PartialMatch` key's deduced
    /// arguments, then each root slot's distinct `decltype` types in print
    /// order. Computed on demand from the key and its [`KeySpelling`].
    pub fn subst_spellings(
        &self,
        ast: &crate::Ast,
        id: SubstKeyId,
    ) -> Vec<(SpellingSite, Spelling)> {
        let types = &ast.types;
        let k = self.subst_key(id);
        let canon = types.args(k.args);
        let rec = self.subst_spelling(id).copied().filter(|s| aligned(types, s.args, k.args));
        let fallback = match k.kind {
            SubstKind::PartialMatch
            | SubstKind::BaseClause
            | SubstKind::VarInit
            | SubstKind::ConstexprBody => CanonicalOnly::Specialization,
            SubstKind::Deduction => CanonicalOnly::Deduced,
            _ => CanonicalOnly::NotRecorded,
        };
        let mut out = Vec::new();
        let sugared = rec.map(|s| types.args(s.args));
        for (i, &c) in canon.iter().enumerate() {
            let index = u16::try_from(i).unwrap_or(u16::MAX);
            let of = |a: Option<crate::types::TemplateArg>| match (rec, a) {
                (Some(s), Some(a)) if i < usize::from(s.written) => {
                    if s.formed {
                        Spelling::Formed(SpellingForm::Arg(a))
                    } else {
                        Spelling::Written(SpellingForm::Arg(a))
                    }
                }
                (Some(s), Some(_)) => Spelling::CanonicalOnly(s.rest.reason()),
                _ => Spelling::CanonicalOnly(fallback),
            };
            let s = sugared.map(|l| l[i]);
            match c.view() {
                // A failed parameter slot of a partial mapping
                // (§18.14.11): no converted argument exists.
                ArgView::Null => out.push((
                    SpellingSite::Arg { index, elem: None },
                    Spelling::CanonicalOnly(CanonicalOnly::Failed),
                )),
                ArgView::Pack(l) => {
                    let elems = types.args(l);
                    let sug = s.and_then(|s| match s.view() {
                        ArgView::Pack(sl) => Some(types.args(sl)),
                        _ => None,
                    });
                    for j in 0..elems.len() {
                        let elem = Some(u16::try_from(j).unwrap_or(u16::MAX));
                        out.push((SpellingSite::Arg { index, elem }, of(sug.map(|x| x[j]))));
                    }
                }
                _ => out.push((SpellingSite::Arg { index, elem: None }, of(s))),
            }
        }
        if let Some(d) = k.deduced() {
            for (i, &c) in types.args(d).iter().enumerate() {
                let index = u16::try_from(i).unwrap_or(u16::MAX);
                let deduced = Spelling::CanonicalOnly(CanonicalOnly::Deduced);
                match c.view() {
                    ArgView::Pack(l) => {
                        for j in 0..types.args(l).len() {
                            let elem = Some(u16::try_from(j).unwrap_or(u16::MAX));
                            out.push((SpellingSite::Deduced { index, elem }, deduced));
                        }
                    }
                    _ => out.push((SpellingSite::Deduced { index, elem: None }, deduced)),
                }
            }
        }
        self.push_decltype_spellings(ast, id, rec, &mut out);
        out
    }

    /// The `ArgDecltype` and `Decltype` items of key `id` (§18.14.13),
    /// appended to `out`.
    fn push_decltype_spellings(
        &self,
        ast: &crate::Ast,
        id: SubstKeyId,
        rec: Option<KeySpelling>,
        out: &mut Vec<(SpellingSite, Spelling)>,
    ) {
        let types = &ast.types;
        let canon = types.args(self.subst_key(id).args);
        let slots = self.subst_root(id);
        let mut items: Vec<(SpellingSite, QualType)> = Vec::new();
        for (i, &c) in canon.iter().enumerate() {
            let index = u16::try_from(i).unwrap_or(u16::MAX);
            for (n, q) in decltypes_of_arg(types, c).into_iter().enumerate() {
                let ordinal = u16::try_from(n).unwrap_or(u16::MAX);
                items.push((SpellingSite::ArgDecltype { index, ordinal }, q));
            }
        }
        for (slot, x) in slots.iter().enumerate() {
            let slot_no = u16::try_from(slot).unwrap_or(u16::MAX);
            for (n, q) in decltypes_of(types, &slot_items(x), false).into_iter().enumerate() {
                let ordinal = u16::try_from(n).unwrap_or(u16::MAX);
                items.push((SpellingSite::Decltype { slot: slot_no, ordinal }, q));
            }
        }
        // The canonical types of the items no written `decltype` spells.
        let mut open: FxHashSet<TypeId> = items
            .iter()
            .filter(|(_, q)| !matches!(types.view(q.ty()), TypeView::Decltype { .. }))
            .map(|(_, q)| types.canonical(*q).ty())
            .collect();
        let mut written_of: FxHashMap<TypeId, QualType> = FxHashMap::default();
        let mut shared: FxHashSet<TypeId> = FxHashSet::default();
        if !open.is_empty() {
            self.find_written_decltypes(ast, id, rec, &mut open, &mut written_of, &mut shared);
        }
        for (site, q) in items {
            let c = types.canonical(q).ty();
            let s = if let TypeView::Decltype { .. } = types.view(q.ty()) {
                Spelling::Written(SpellingForm::Type(q))
            } else if let Some(&w) = written_of.get(&c) {
                Spelling::Written(SpellingForm::Type(w))
            } else if shared.contains(&c) {
                Spelling::CanonicalOnly(CanonicalOnly::SharedDelegation)
            } else {
                Spelling::CanonicalOnly(CanonicalOnly::ProfileOnly)
            };
            out.push((site, s));
        }
    }

    /// Fills `written_of` with a written `decltype` for each canonical
    /// type of `open` that the sugared forms of key `id` reach
    /// (§18.14.13): its sugared arguments (defaults included), its root
    /// as built and its root slots, each through its aliases' and
    /// typedefs' underlying types; then, for what is still open, the same
    /// forms of the keys its delegations name (the defaults and aliases it
    /// substituted), breadth first, each key once. A delegated key counts
    /// when key `id`'s own run made it ([`KeySpelling::run_start`]), or
    /// when its record is anchored to key `id` already: every template
    /// parameter its sugared arguments name is one of key `id`'s
    /// template's (the template's own definition made it; see
    /// [`anchored`]). Any other (an earlier run made it for another
    /// template, its record carrying that run's sugar) only adds what it
    /// would spell to `shared`. Removes what it finds from `open`.
    fn find_written_decltypes(
        &self,
        ast: &crate::Ast,
        id: SubstKeyId,
        rec: Option<KeySpelling>,
        open: &mut FxHashSet<TypeId>,
        written_of: &mut FxHashMap<TypeId, QualType>,
        shared: &mut FxHashSet<TypeId>,
    ) {
        let types = &ast.types;
        let own_run = rec.map_or(id.index(), |s| s.run_start as usize)..id.index();
        let template = self.subst_key(id).template;
        let mut own_params: Option<Vec<crate::ids::DeclId>> = None;
        let mut seen: FxHashSet<SubstKeyId> = FxHashSet::default();
        seen.insert(id);
        let mut queue = std::collections::VecDeque::from([(id, rec)]);
        while let Some((k, rec)) = queue.pop_front() {
            let owned = k == id
                || own_run.contains(&k.index())
                || rec.is_some_and(|s| {
                    let own = own_params.get_or_insert_with(|| template_params(ast, template));
                    anchored(ast, own, s.args)
                });
            let mut sources = Vec::new();
            if let Some(s) = rec {
                sources.push(Item::Args(s.args));
                sources.extend(s.root.map(Item::Ty));
            }
            for x in self.subst_root(k) {
                sources.extend(slot_items(x));
            }
            for q in decltypes_of(types, &sources, true) {
                if matches!(types.view(q.ty()), TypeView::Decltype { .. }) {
                    let c = types.canonical(q).ty();
                    if owned && open.remove(&c) {
                        written_of.insert(c, q);
                    } else if !owned && open.contains(&c) {
                        shared.insert(c);
                    }
                }
            }
            if open.is_empty() {
                return;
            }
            for &d in self.subst_delegations(k) {
                if let Some(t) = self.subst_delegation_key(d)
                    && seen.insert(t)
                {
                    queue.push_back((t, self.subst_spelling(t).copied()));
                }
            }
        }
    }

    /// The `keys  key=<header> spelling ...` lines of key `id`
    /// (§18.14.13), printed with `-fkiln-dump-written-ref-spellings`.
    pub(super) fn dump_spelling_lines(
        &self,
        id: SubstKeyId,
        key: &str,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(kiln_source::Loc) -> String,
        out: &mut String,
    ) {
        let types = &ast.types;
        let flag = if self.subst_spelling(id).is_some_and(|s| s.order_dependent) {
            "order-dependent "
        } else {
            ""
        };
        for (site, s) in self.subst_spellings(ast, id) {
            let _ = write!(out, "keys  {key} spelling {flag}");
            match site {
                SpellingSite::Arg { index, elem } => {
                    let _ = write!(out, "arg[{index}");
                    if let Some(j) = elem {
                        let _ = write!(out, ".{j}");
                    }
                }
                SpellingSite::Deduced { index, elem } => {
                    let _ = write!(out, "deduced[{index}");
                    if let Some(j) = elem {
                        let _ = write!(out, ".{j}");
                    }
                }
                SpellingSite::ArgDecltype { index, ordinal } => {
                    let _ = write!(out, "arg-decltype[{index}.{ordinal}");
                }
                SpellingSite::Decltype { slot, ordinal } => {
                    let _ = write!(out, "decltype[{slot}.{ordinal}");
                }
            }
            out.push_str("]=");
            let form = |f: SpellingForm, out: &mut String| match f {
                SpellingForm::Arg(a) => crate::types::write_template_arg(types, names, a, out),
                SpellingForm::Type(q) => {
                    crate::types::write_type(
                        types,
                        names,
                        q,
                        crate::types::PrintOptions::default(),
                        out,
                    );
                    if let TypeView::Decltype { expr, .. } = types.view(q.ty()) {
                        let at = ast.begin_loc(expr);
                        if at.is_valid() {
                            let _ = write!(out, " @{}", pos(at));
                        }
                    }
                }
            };
            match s {
                Spelling::Written(f) => {
                    out.push_str("written:");
                    form(f, out);
                }
                Spelling::Formed(f) => {
                    out.push_str("formed:");
                    form(f, out);
                }
                Spelling::CanonicalOnly(r) => {
                    out.push_str("canonical-only:");
                    out.push_str(&r.spelling());
                }
            }
            out.push('\n');
        }
    }
}

/// Whether sugared list `s` lines up with canonical list `c`: as many
/// positions, and a pack where the other has one, of the same length.
fn aligned(types: &TypeContext, s: ArgListId, c: ArgListId) -> bool {
    let (s, c) = (types.args(s), types.args(c));
    s.len() == c.len()
        && s.iter().zip(c).all(|(a, b)| match (a.view(), b.view()) {
            (ArgView::Pack(x), ArgView::Pack(y)) => types.args(x).len() == types.args(y).len(),
            (ArgView::Pack(_), _) | (_, ArgView::Pack(_)) => false,
            _ => true,
        })
}

/// The parameters of template `d` (none for a declaration that is no
/// template).
fn template_params(ast: &crate::Ast, d: crate::ids::DeclId) -> Vec<crate::ids::DeclId> {
    ast.template_info(d).map_or_else(Vec::new, |info| {
        ast.lists.iter::<crate::ids::DeclId>(ast.templates.param_list(info.params).params).collect()
    })
}

/// Whether sugared arguments `args`, a record another run made, are
/// anchored to a key whose template has parameters `own` (§18.14.13):
/// they name at least one template parameter (a type parameter, through
/// sugar but not into a `decltype`'s operand, whose substitution follows
/// the arguments before it; a non-type parameter as a dependent
/// argument; a template template parameter), and every one they name is
/// in `own`. A canonical parameter, or a dependent argument that names no
/// single parameter, is not anchored.
fn anchored(ast: &crate::Ast, own: &[crate::ids::DeclId], args: ArgListId) -> bool {
    use crate::types::TemplateName;
    let types = &ast.types;
    let mut named = false;
    let mut param = |d: crate::ids::DeclId| {
        named = true;
        own.contains(&d)
    };
    let mut seen_ty: FxHashSet<TypeId> = FxHashSet::default();
    let mut stack: Vec<Item> = vec![Item::Args(args)];
    while let Some(it) = stack.pop() {
        match it {
            Item::Args(l) => {
                for &a in types.args(l) {
                    match a.view() {
                        ArgView::Type(q) => stack.push(Item::Ty(q)),
                        ArgView::Pack(p) => stack.push(Item::Args(p)),
                        ArgView::Expr { profile: Some(_), expr } => {
                            let e = ast.exprs.get(expr);
                            if e.kind() != crate::expr::ExprKind::DeclRefExpr
                                || !param(ast.exprs.decl(expr))
                            {
                                return false;
                            }
                        }
                        ArgView::Profile(_) => return false,
                        ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                            if let TemplateName::Template(d) = types.template_name_view(n)
                                && ast.template_parm(d).is_some()
                                && !param(d)
                            {
                                return false;
                            }
                        }
                        _ => {}
                    }
                }
            }
            Item::Nns(n) => {
                if let Some(p) = types.nns_prefix(n) {
                    stack.push(Item::Nns(p));
                }
                if let Nns::Type { ty, .. } = types.nns_view(n) {
                    stack.push(Item::Ty(ty));
                }
            }
            Item::Ty(q) => {
                if !seen_ty.insert(q.ty()) {
                    continue;
                }
                match types.view(q.ty()) {
                    TypeView::TemplateTypeParm(d) => {
                        if !param(d) {
                            return false;
                        }
                    }
                    TypeView::CanonTemplateTypeParm { .. } => return false,
                    _ => push_type_parts(types, q, &mut stack),
                }
            }
        }
    }
    named
}

/// Pushes the parts of type `q` [`anchored`] walks: its element, pointee,
/// sugar, nested name and template arguments (not a `decltype`'s operand).
fn push_type_parts(types: &TypeContext, q: QualType, stack: &mut Vec<Item>) {
    match types.view(q.ty()) {
        TypeView::Pointer(t)
        | TypeView::LValueRef(t)
        | TypeView::RValueRef(t)
        | TypeView::IncompleteArray(t)
        | TypeView::Paren(t)
        | TypeView::Complex(t)
        | TypeView::Atomic(t)
        | TypeView::ExtQual { base: t, .. }
        | TypeView::VariableArray { elem: t, .. }
        | TypeView::DependentSizedArray { elem: t, .. }
        | TypeView::Vector { elem: t, .. }
        | TypeView::DependentVector { elem: t, .. }
        | TypeView::DependentAddrSpace { pointee: t, .. }
        | TypeView::SubstTemplateTypeParm { replacement: t, .. }
        | TypeView::PackExpansion { pattern: t, .. }
        | TypeView::PackIndexing { pattern: t, .. }
        | TypeView::Attributed { modified: t, .. }
        | TypeView::Decayed { original: t, .. }
        | TypeView::UnaryTransform { base: t, .. }
        | TypeView::TypeOf { operand: TypeOfOperand::Type(t), .. } => {
            stack.push(Item::Ty(t));
        }
        TypeView::SubstTemplateTypeParmPack { pack, .. } => {
            stack.push(Item::Args(pack));
        }
        TypeView::ConstantArray(a) => stack.push(Item::Ty(a.elem)),
        TypeView::QualifiedArray { base, .. } => {
            stack.push(Item::Ty(QualType::unqual(base)));
        }
        TypeView::MemberPointer { pointee, class } => {
            stack.push(Item::Ty(QualType::unqual(class)));
            stack.push(Item::Ty(pointee));
        }
        TypeView::Function(p) => {
            stack.push(Item::Ty(p.ret()));
            stack.extend(types.params(&p).iter().map(|&t| Item::Ty(t)));
        }
        TypeView::Elaborated { nns, named, .. } => {
            stack.extend(nns.map(Item::Nns));
            stack.push(Item::Ty(named));
        }
        TypeView::DependentName { nns, .. } => stack.push(Item::Nns(nns)),
        TypeView::DependentTemplateSpecialization { nns, args, .. } => {
            stack.push(Item::Nns(nns));
            stack.push(Item::Args(args));
        }
        TypeView::TemplateSpecialization { args, .. } => stack.push(Item::Args(args)),
        _ => {}
    }
}

/// The walk items of root slot `x`: its type or its argument list.
fn slot_items(x: &super::RootSlot) -> Vec<Item> {
    match x.tag {
        RootTag::Type => x.as_type().map(Item::Ty).into_iter().collect(),
        RootTag::Args => x.as_args().map(Item::Args).into_iter().collect(),
        _ => Vec::new(),
    }
}

#[derive(Clone, Copy)]
enum Item {
    Ty(QualType),
    Nns(crate::ids::NnsId),
    Args(ArgListId),
}

fn decltypes_of_arg(types: &TypeContext, a: crate::types::TemplateArg) -> Vec<QualType> {
    match a.view() {
        ArgView::Type(q) => decltypes_of(types, &[Item::Ty(q)], false),
        ArgView::Pack(l) => decltypes_of(types, &[Item::Args(l)], false),
        _ => Vec::new(),
    }
}

/// The distinct `decltype` types (`Decltype` with its operand, or the
/// canonical `DependentDecltype`) the printed form of `start` shows, in
/// print order: a `decltype`'s operand and an expression are not walked,
/// nor, unless `deep`, a typedef's or alias specialization's underlying
/// type (they print as written). Iterative, each node once.
fn decltypes_of(types: &TypeContext, start: &[Item], deep: bool) -> Vec<QualType> {
    let mut out = Vec::new();
    let mut seen_ty: FxHashSet<TypeId> = FxHashSet::default();
    let mut seen_nns: FxHashSet<crate::ids::NnsId> = FxHashSet::default();
    let mut seen_args: FxHashSet<ArgListId> = FxHashSet::default();
    let mut stack: Vec<Item> = start.iter().rev().copied().collect();
    while let Some(it) = stack.pop() {
        // Children are pushed in reverse so they pop in print order.
        let mut kids: Vec<Item> = Vec::new();
        match it {
            Item::Args(l) => {
                if !seen_args.insert(l) {
                    continue;
                }
                for a in types.args(l) {
                    match a.view() {
                        ArgView::Type(q) => kids.push(Item::Ty(q)),
                        ArgView::Pack(p) => kids.push(Item::Args(p)),
                        _ => {}
                    }
                }
            }
            Item::Nns(n) => {
                if !seen_nns.insert(n) {
                    continue;
                }
                if let Some(p) = types.nns_prefix(n) {
                    kids.push(Item::Nns(p));
                }
                if let Nns::Type { ty, .. } = types.nns_view(n) {
                    kids.push(Item::Ty(ty));
                }
            }
            Item::Ty(q) => {
                if !seen_ty.insert(q.ty()) {
                    continue;
                }
                match types.view(q.ty()) {
                    TypeView::Decltype { .. } | TypeView::DependentDecltype(_) => {
                        out.push(QualType::unqual(q.ty()));
                    }
                    TypeView::Pointer(t)
                    | TypeView::LValueRef(t)
                    | TypeView::RValueRef(t)
                    | TypeView::IncompleteArray(t)
                    | TypeView::Paren(t)
                    | TypeView::Complex(t)
                    | TypeView::Atomic(t)
                    | TypeView::ExtQual { base: t, .. }
                    | TypeView::VariableArray { elem: t, .. }
                    | TypeView::DependentSizedArray { elem: t, .. }
                    | TypeView::Vector { elem: t, .. }
                    | TypeView::DependentVector { elem: t, .. }
                    | TypeView::DependentAddrSpace { pointee: t, .. }
                    | TypeView::SubstTemplateTypeParm { replacement: t, .. }
                    | TypeView::PackExpansion { pattern: t, .. }
                    | TypeView::PackIndexing { pattern: t, .. }
                    | TypeView::Attributed { modified: t, .. }
                    | TypeView::Decayed { original: t, .. }
                    | TypeView::UnaryTransform { base: t, .. }
                    | TypeView::TypeOf { operand: TypeOfOperand::Type(t), .. } => {
                        kids.push(Item::Ty(t));
                    }
                    TypeView::ConstantArray(a) => kids.push(Item::Ty(a.elem)),
                    TypeView::QualifiedArray { base, .. } => {
                        kids.push(Item::Ty(QualType::unqual(base)));
                    }
                    TypeView::MemberPointer { pointee, class } => {
                        kids.push(Item::Ty(QualType::unqual(class)));
                        kids.push(Item::Ty(pointee));
                    }
                    TypeView::Function(p) => {
                        kids.push(Item::Ty(p.ret()));
                        kids.extend(types.params(&p).iter().map(|&t| Item::Ty(t)));
                    }
                    TypeView::Elaborated { nns, named, .. } => {
                        kids.extend(nns.map(Item::Nns));
                        kids.push(Item::Ty(named));
                    }
                    TypeView::DependentName { nns, .. } => kids.push(Item::Nns(nns)),
                    TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                        kids.push(Item::Nns(nns));
                        kids.push(Item::Args(args));
                    }
                    TypeView::TemplateSpecialization { args, underlying, .. } => {
                        kids.push(Item::Args(args));
                        if deep {
                            kids.extend(underlying.map(Item::Ty));
                        }
                    }
                    TypeView::Typedef { underlying, .. } | TypeView::Using { underlying, .. }
                        if deep =>
                    {
                        kids.push(Item::Ty(underlying));
                    }
                    _ => {}
                }
            }
        }
        stack.extend(kids.into_iter().rev());
    }
    out
}
