//! Substitution-evidence classification for `Complete` selection coverage
//! answers (spec/ast.md §18.18 "Substitution evidence", WP-5165).
//!
//! Every dependent entry is classified by its innermost part (or site owner
//! when it has no part) into one of four evidence classes:
//! 1. *Keyed*: closed substitution-key account is the evidence.
//! 2. *Eager* (`Members`, or no part with a class owner): requires a live row
//!    for every complete concrete instantiation of the owning class pattern.
//! 3. *Lazy, trusted*: `(owner, part)` is in the closed trusted table.
//! 4. *Lazy, untrusted*: requires a live row for every concrete instantiation
//!    of the nearest enclosing instantiable pattern.

use kiln_source::SourceManager;
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::super::{REF_DEPENDENT, RegionPart, SPEC_DEAD, WrittenRefId, WrittenRefs};
use super::{PatternPart, entity_of, fn_of, is_template_parm, lift_parm};
use crate::Ast;
use crate::decl::{DeclFlags, DeclKind, DefinitionBits, FriendKind};
use crate::ids::DeclId;
use crate::templates::SpecKind;

/// Precomputed instantiation and live-row tables used by [`evidence_gap`].
#[derive(Clone, Debug, Default)]
pub(super) struct EvidenceIndex {
    /// Pattern first-declaration -> complete concrete class instantiations
    /// (stored as `ast.first(inst)`).
    class_insts: FxHashMap<DeclId, Vec<DeclId>>,
    /// Pattern first-declaration -> concrete instantiated function definitions
    /// (`body.is_some()`, stored as `ast.first(inst)`).
    fn_defs: FxHashMap<DeclId, Vec<DeclId>>,
    /// Pattern first-declaration -> all concrete function specializations
    /// (stored as `ast.first(inst)`).
    fn_specs: FxHashMap<DeclId, Vec<DeclId>>,
    /// Pattern first-declaration -> concrete variable instantiations
    /// (stored as `ast.first(inst)`).
    var_insts: FxHashMap<DeclId, Vec<DeclId>>,
    /// Entry -> raw `sr.spec` declarations of its live specialization rows.
    row_specs: FxHashMap<WrittenRefId, Vec<DeclId>>,
    /// Entries whose source declaration (up to the preceding `;`/`{`/`}`)
    /// carries the `friend` keyword (used to label dropped friend class
    /// template entries as `FriendTemplateDecl` when an eager check fails).
    friend_line: FxHashSet<WrittenRefId>,
}

impl EvidenceIndex {
    /// Approximate heap bytes owned by the evidence index.
    pub(super) fn heap_bytes(&self) -> usize {
        let map_vec = |m: &FxHashMap<DeclId, Vec<DeclId>>| -> usize {
            m.capacity() * size_of::<(DeclId, Vec<DeclId>)>()
                + m.values().map(|v| v.capacity() * size_of::<DeclId>()).sum::<usize>()
        };
        map_vec(&self.class_insts)
            + map_vec(&self.fn_defs)
            + map_vec(&self.fn_specs)
            + map_vec(&self.var_insts)
            + self.row_specs.capacity() * size_of::<(WrittenRefId, Vec<DeclId>)>()
            + self.row_specs.values().map(|v| v.capacity() * size_of::<DeclId>()).sum::<usize>()
            + self.friend_line.capacity() * size_of::<WrittenRefId>()
    }
}

/// Immediate pattern origin of `d`, walking through `instantiated_from` and
/// non-explicit `spec_info`.
fn origin_of(ast: &Ast, d: DeclId) -> Option<DeclId> {
    if let Some(p) = ast.instantiated_from(d)
        && p != d
    {
        return Some(p);
    }
    if let Some((_, info)) = ast.spec_info(d)
        && !matches!(info.kind, SpecKind::ExplicitSpecialization | SpecKind::Undeclared)
        && info.from != d
    {
        return Some(info.from);
    }
    None
}

/// Pushes `inst_first` into `map[entity_of(ast, p)]` for every pattern `p`
/// reachable along `d`'s `instantiated_from` chain (also checking `first(d)`
/// when the specialization link sits on the first redeclaration).
fn record_chain(
    ast: &Ast,
    d: DeclId,
    inst_first: DeclId,
    map: &mut FxHashMap<DeclId, Vec<DeclId>>,
) {
    let mut cur = origin_of(ast, d).or_else(|| {
        let f = ast.first(d);
        (f != d).then(|| origin_of(ast, f)).flatten()
    });
    let mut seen = 0u32;
    while let Some(p) = cur {
        seen += 1;
        if seen > 16 {
            break;
        }
        let key = entity_of(ast, p);
        let list = map.entry(key).or_default();
        if !list.contains(&inst_first) {
            list.push(inst_first);
        }
        cur = origin_of(ast, p);
    }
}

/// Whether `d` is itself a template pattern or invalid/failed specialization
/// and must be skipped from concrete instantiation lists.
fn skip_as_concrete_inst(ast: &Ast, d: DeclId) -> bool {
    let node = ast.decls.get(d);
    if node.has(DeclFlags::DEPENDENT_CTX)
        || node.has(DeclFlags::INVALID)
        || ast.described_template(d).is_some()
        || ast.decls.subst_failed(d).is_some()
    {
        return true;
    }
    let first = ast.first(d);
    for cand in [d, first] {
        if let Some((_, info)) = ast.spec_info(cand)
            && matches!(
                info.kind,
                SpecKind::ExplicitSpecialization
                    | SpecKind::Undeclared
                    | SpecKind::ExplicitInstantiationDeclaration
            )
        {
            return true;
        }
    }
    false
}

/// Builds the [`EvidenceIndex`] in one pass over `ast.decls.ids()` and
/// `refs.specs()`.
pub(super) fn build(refs: &WrittenRefs, ast: &Ast, sm: &SourceManager) -> EvidenceIndex {
    let mut ix = EvidenceIndex::default();
    for d in ast.decls.ids() {
        if skip_as_concrete_inst(ast, d) {
            continue;
        }
        let kind = ast.decls.get(d).kind();
        let inst_first = ast.first(d);
        if kind == DeclKind::CXXRecord {
            if ast.decls.record(d).is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE)) {
                record_chain(ast, d, inst_first, &mut ix.class_insts);
            }
        } else if kind.is_function() {
            record_chain(ast, d, inst_first, &mut ix.fn_specs);
            if ast.decls.function(d).is_some_and(|f| f.body.is_some()) {
                record_chain(ast, d, inst_first, &mut ix.fn_defs);
            }
        } else if kind == DeclKind::Var {
            record_chain(ast, d, inst_first, &mut ix.var_insts);
        }
    }
    for (_, sr) in refs.specs() {
        if sr.flags & SPEC_DEAD == 0 {
            ix.row_specs.entry(sr.entry).or_default().push(sr.spec);
        }
    }
    for (id, entry) in refs.iter() {
        if entry.flags & REF_DEPENDENT == 0 {
            continue;
        }
        if entry.enclosing.is_some_and(|e| ast.decls.get(e).kind() == DeclKind::CXXRecord)
            && decl_prefix_has_friend_kw(sm, entry.range.lo)
        {
            ix.friend_line.insert(id);
        }
    }
    ix
}

/// Whether the declaration tokens immediately preceding `loc` (back to `;`,
/// `{`, or `}` in the same file) contain the standalone keyword `friend`.
fn decl_prefix_has_friend_kw(sm: &SourceManager, loc: kiln_source::Loc) -> bool {
    let Some((file, off)) = sm.offset_of(sm.spelling_loc(loc)) else {
        return false;
    };
    let bytes = sm.text(file).as_bytes();
    let end = (off as usize).min(bytes.len());
    let mut lo = end;
    while lo > 0 {
        let b = bytes[lo - 1];
        if matches!(b, b';' | b'{' | b'}') {
            break;
        }
        lo -= 1;
    }
    let slice = &bytes[lo..end];
    let kw = b"friend";
    let mut i = 0;
    while i + kw.len() <= slice.len() {
        if &slice[i..i + kw.len()] == kw {
            let before_ok =
                i == 0 || !(slice[i - 1].is_ascii_alphanumeric() || slice[i - 1] == b'_');
            let after_ok = i + kw.len() == slice.len()
                || !(slice[i + kw.len()].is_ascii_alphanumeric() || slice[i + kw.len()] == b'_');
            if before_ok && after_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// Whether `d` is a non-defining friend declaration (`DeclKind::Friend`, or a
/// friend-declared entity without a function body).
fn is_non_defining_friend(ast: &Ast, d: DeclId) -> bool {
    let d = lift_parm(ast, d);
    if ast.decls.get(d).kind() == DeclKind::Friend {
        return true;
    }
    let t = ast.described_template(d).unwrap_or(d);
    let pat = ast.template_info(t).and_then(|i| i.pattern).unwrap_or(t);
    let is_friend = ast.decls.get(pat).misc().friend() != FriendKind::None
        || ast.decls.get(t).misc().friend() != FriendKind::None;
    if !is_friend {
        return false;
    }
    !ast.decls.get(pat).kind().is_function()
        || ast.decls.function(pat).is_none_or(|f| f.body.is_none())
}

/// Whether `d` is a block-scope function declaration (not a friend, not a
/// lambda or local-class member).
fn is_block_scope_fn(ast: &Ast, d: DeclId) -> bool {
    let d = lift_parm(ast, d);
    let t = ast.described_template(d).unwrap_or(d);
    let pat = ast.template_info(t).and_then(|i| i.pattern).unwrap_or(t);
    if !ast.decls.get(pat).kind().is_function()
        || ast.decls.get(pat).misc().friend() != FriendKind::None
    {
        return false;
    }
    ast.decls.lexical_ctx(pat).is_some_and(|c| ast.decls.get(c).kind().is_function())
}

/// Whether `d`'s entity has a function definition (body) anywhere in the unit.
fn fn_has_definition_in_unit(ast: &Ast, d: DeclId) -> bool {
    let t = ast.described_template(d).unwrap_or(d);
    ast.redecls_of(t).any(|r| {
        fn_of(ast, r).and_then(|f| ast.decls.function(f)).is_some_and(|fd| fd.body.is_some())
    })
}

/// Whether `record` is a local class (declared lexically inside a function).
fn is_local_class(ast: &Ast, mut record: DeclId) -> bool {
    for _ in 0..16 {
        let Some(c) = ast.decls.lexical_ctx(record) else {
            return false;
        };
        if c == record {
            return false;
        }
        if ast.decls.get(c).kind().is_function() {
            return true;
        }
        record = c;
    }
    false
}

/// Owner category for the Lazy-trusted table (§18.18 "Substitution evidence").
#[derive(Clone, Copy, PartialEq, Eq)]
enum OwnerKind {
    /// Function (template) at namespace or class scope, or member function of
    /// a templated class (with whether a definition exists in the unit).
    Fn { defined: bool },
    /// Friend function (template) defined in the class (`body.is_some()`).
    HiddenFriendDef,
    /// Lambda call operator.
    Lambda,
    /// Member function of a local class.
    LocalClassMember,
    /// Variable template or static data member.
    Var,
    /// Non-static data member (`Field`).
    Field,
    /// Non-defining friend declaration.
    FriendNonDef,
    /// Block-scope function declaration.
    BlockFn,
    /// Class or partial specialization.
    Class,
    /// Anything else (untrusted).
    Other,
}

fn classify_owner(ast: &Ast, d: DeclId) -> OwnerKind {
    let d = lift_parm(ast, d);
    if ast.decls.get(d).kind() == DeclKind::Friend {
        return OwnerKind::FriendNonDef;
    }
    let t = ast.described_template(d).unwrap_or(d);
    let pat = ast.template_info(t).and_then(|i| i.pattern).unwrap_or(t);
    let pd = ast.decls.get(pat);
    let kind = pd.kind();
    let is_friend = pd.misc().friend() != FriendKind::None
        || ast.decls.get(t).misc().friend() != FriendKind::None;
    if is_friend {
        if kind.is_function() && ast.decls.function(pat).is_some_and(|f| f.body.is_some()) {
            return OwnerKind::HiddenFriendDef;
        }
        return OwnerKind::FriendNonDef;
    }
    if kind.is_function() {
        if ast.decls.lexical_ctx(pat).is_some_and(|c| ast.decls.get(c).kind().is_function()) {
            return OwnerKind::BlockFn;
        }
        if let Some(ctx) = pd.ctx()
            && ast.decls.get(ctx).kind() == DeclKind::CXXRecord
        {
            if ast.decls.record(ctx).is_some_and(|r| r.defn.contains(DefinitionBits::LAMBDA)) {
                return OwnerKind::Lambda;
            }
            if is_local_class(ast, ctx) {
                return OwnerKind::LocalClassMember;
            }
        }
        return OwnerKind::Fn { defined: fn_has_definition_in_unit(ast, t) };
    }
    match kind {
        DeclKind::Var => OwnerKind::Var,
        DeclKind::Field => OwnerKind::Field,
        DeclKind::CXXRecord => OwnerKind::Class,
        _ => OwnerKind::Other,
    }
}

/// Clause 1 (*Keyed*): whether `part` belongs to a substitution kind of its
/// owner (§18.14.11).
fn is_keyed_part(ast: &Ast, part: &PatternPart) -> bool {
    let decl = part.decl;
    let kind = ast.decls.get(decl).kind();
    match part.span.part {
        RegionPart::AliasType => kind == DeclKind::TypeAliasTemplate,
        RegionPart::BaseClause => matches!(kind, DeclKind::ClassTemplate | DeclKind::CXXRecord),
        RegionPart::VarInit => matches!(kind, DeclKind::VarTemplate | DeclKind::Var),
        RegionPart::ConstexprBody => fn_of(ast, decl).is_some(),
        RegionPart::DefaultArg => {
            is_template_parm(ast, decl)
                || matches!(
                    kind,
                    DeclKind::FunctionTemplate
                        | DeclKind::ClassTemplate
                        | DeclKind::VarTemplate
                        | DeclKind::TypeAliasTemplate
                        | DeclKind::Concept
                )
        }
        RegionPart::NttpType | RegionPart::TtpParams => {
            is_template_parm(ast, decl)
                || ast.partial_spec_info(decl).is_some()
                || matches!(
                    kind,
                    DeclKind::FunctionTemplate
                        | DeclKind::ClassTemplate
                        | DeclKind::VarTemplate
                        | DeclKind::TypeAliasTemplate
                        | DeclKind::Concept
                )
        }
        RegionPart::Args => ast.partial_spec_info(decl).is_some(),
        RegionPart::Constraint => {
            !is_non_defining_friend(ast, decl) && !is_block_scope_fn(ast, decl)
        }
        RegionPart::ReturnType
        | RegionPart::ParamType
        | RegionPart::Noexcept
        | RegionPart::Explicit => kind == DeclKind::FunctionTemplate,
        RegionPart::DeclType
        | RegionPart::EnumBase
        | RegionPart::Contract
        | RegionPart::Body
        | RegionPart::Members
        | RegionPart::FunctionDefault => false,
    }
}

/// Clause 3 (*Lazy, trusted*): the closed table of trusted `(owner, part)`
/// pairs (§18.18 "Substitution evidence").
fn is_lazy_trusted(owner: OwnerKind, part: Option<RegionPart>) -> bool {
    let is_f_h_l_k = matches!(
        owner,
        OwnerKind::Fn { .. }
            | OwnerKind::HiddenFriendDef
            | OwnerKind::Lambda
            | OwnerKind::LocalClassMember
    );
    match part {
        Some(
            RegionPart::Body
            | RegionPart::ConstexprBody
            | RegionPart::FunctionDefault
            | RegionPart::DefaultArg
            | RegionPart::Noexcept
            | RegionPart::Constraint
            | RegionPart::Explicit,
        ) => is_f_h_l_k,
        Some(RegionPart::Contract) => matches!(
            owner,
            OwnerKind::Fn { defined: true }
                | OwnerKind::HiddenFriendDef
                | OwnerKind::LocalClassMember
        ),
        Some(RegionPart::VarInit) => owner == OwnerKind::Var,
        None => owner == OwnerKind::Field,
        _ => false,
    }
}

/// Whether specialization `spec` is `inst_first` or a semantic/lexical member
/// (or nested declaration) of `inst_first`.
fn spec_belongs_to_inst(ast: &Ast, spec: DeclId, inst_first: DeclId) -> bool {
    let matches_inst = |cur: DeclId| {
        ast.first(cur) == inst_first
            || ast.described_template(cur).is_some_and(|t| ast.first(t) == inst_first)
    };
    let mut cur = spec;
    for _ in 0..16 {
        if matches_inst(cur) {
            return true;
        }
        let Some(next) = ast.decls.lexical_ctx(cur) else {
            break;
        };
        if next == cur {
            break;
        }
        cur = next;
    }
    let mut cur = spec;
    for _ in 0..16 {
        if matches_inst(cur) {
            return true;
        }
        let Some(next) = ast.decls.get(cur).ctx() else {
            break;
        };
        if next == cur {
            break;
        }
        cur = next;
    }
    false
}

/// Whether at least one entry in `members` has a live row belonging to
/// concrete instantiation `inst_first`.
fn members_have_row_for(
    ast: &Ast,
    ev: &EvidenceIndex,
    members: &[WrittenRefId],
    inst_first: DeclId,
) -> bool {
    members.iter().any(|m| {
        ev.row_specs
            .get(m)
            .is_some_and(|specs| specs.iter().any(|&s| spec_belongs_to_inst(ast, s, inst_first)))
    })
}

/// Whether `id` sits inside a friend declaration (so a failed evidence check
/// reports `Uncovered::FriendTemplateDecl` rather than `UnsubstitutedPart`).
fn is_in_friend_decl(refs: &WrittenRefs, ast: &Ast, ev: &EvidenceIndex, id: WrittenRefId) -> bool {
    if ev.friend_line.contains(&id) {
        return true;
    }
    let raw = refs.get(id).enclosing;
    raw.is_some_and(|e| {
        is_non_defining_friend(ast, e)
            || refs.prototype_param_owner(e).is_some_and(|o| is_non_defining_friend(ast, o))
    })
}

/// Nearest enclosing instantiable pattern for Clause 4 (*Lazy, untrusted*),
/// returning its required list of concrete instantiations.
fn required_insts_for_untrusted<'a>(
    ast: &Ast,
    ev: &'a EvidenceIndex,
    owner_decl: DeclId,
    owner_kind: OwnerKind,
) -> &'a [DeclId] {
    let d = lift_parm(ast, owner_decl);
    let t = ast.described_template(d).unwrap_or(d);
    let pat = ast.template_info(t).and_then(|i| i.pattern).unwrap_or(t);
    match owner_kind {
        OwnerKind::FriendNonDef => {
            if let Some(cls) = enclosing_pattern_class(ast, pat) {
                return ev.class_insts.get(&entity_of(ast, cls)).map_or(&[], Vec::as_slice);
            }
            &[]
        }
        OwnerKind::BlockFn => enclosing_instantiable_insts(ast, ev, pat),
        OwnerKind::Lambda => {
            if ast.described_template(pat).is_some() {
                let key = entity_of(ast, t);
                if fn_has_definition_in_unit(ast, pat) {
                    return ev.fn_defs.get(&key).map_or(&[], Vec::as_slice);
                }
                return ev.fn_specs.get(&key).map_or(&[], Vec::as_slice);
            }
            let start = ast.decls.get(pat).ctx().unwrap_or(pat);
            enclosing_instantiable_insts(ast, ev, start)
        }
        OwnerKind::Fn { defined: false } => {
            ev.fn_specs.get(&entity_of(ast, t)).map_or(&[], Vec::as_slice)
        }
        OwnerKind::Fn { defined: true }
        | OwnerKind::HiddenFriendDef
        | OwnerKind::LocalClassMember => {
            if let Some(cls) = enclosing_pattern_class(ast, pat)
                && (ast.decls.get(pat).ctx() == Some(cls)
                    || (owner_kind == OwnerKind::HiddenFriendDef
                        && ast.decls.lexical_ctx(pat) == Some(cls)))
                && ast.described_template(pat).is_none()
            {
                return ev.class_insts.get(&entity_of(ast, cls)).map_or(&[], Vec::as_slice);
            }
            ev.fn_defs.get(&entity_of(ast, t)).map_or(&[], Vec::as_slice)
        }
        OwnerKind::Var => ev.var_insts.get(&entity_of(ast, t)).map_or(&[], Vec::as_slice),
        OwnerKind::Class => ev.class_insts.get(&entity_of(ast, t)).map_or(&[], Vec::as_slice),
        OwnerKind::Field | OwnerKind::Other => enclosing_instantiable_insts(ast, ev, pat),
    }
}

fn enclosing_pattern_class(ast: &Ast, mut d: DeclId) -> Option<DeclId> {
    for _ in 0..16 {
        let next = ast.decls.lexical_ctx(d).or_else(|| ast.decls.get(d).ctx())?;
        if next == d {
            return None;
        }
        if ast.decls.get(next).kind() == DeclKind::CXXRecord
            && ast.decls.record(next).is_none_or(|r| !r.defn.contains(DefinitionBits::LAMBDA))
        {
            return Some(next);
        }
        d = next;
    }
    None
}

fn enclosing_instantiable_insts<'a>(
    ast: &Ast,
    ev: &'a EvidenceIndex,
    mut d: DeclId,
) -> &'a [DeclId] {
    for _ in 0..16 {
        let Some(next) = ast.decls.lexical_ctx(d) else {
            return &[];
        };
        if next == d {
            return &[];
        }
        let kind = ast.decls.get(next).kind();
        if kind.is_function() {
            let is_lambda = ast
                .decls
                .get(next)
                .ctx()
                .and_then(|c| ast.decls.record(c))
                .is_some_and(|r| r.defn.contains(DefinitionBits::LAMBDA));
            if !is_lambda || ast.described_template(next).is_some() {
                let key = entity_of(ast, next);
                if fn_has_definition_in_unit(ast, next) {
                    return ev.fn_defs.get(&key).map_or(&[], Vec::as_slice);
                }
                return ev.fn_specs.get(&key).map_or(&[], Vec::as_slice);
            }
        } else if kind == DeclKind::CXXRecord
            && ast.decls.record(next).is_none_or(|r| !r.defn.contains(DefinitionBits::LAMBDA))
        {
            return ev.class_insts.get(&entity_of(ast, next)).map_or(&[], Vec::as_slice);
        } else if kind == DeclKind::Var && ast.decls.get(next).has(DeclFlags::DEPENDENT_CTX) {
            return ev.var_insts.get(&entity_of(ast, next)).map_or(&[], Vec::as_slice);
        }
        d = next;
    }
    &[]
}

/// Clauses 1–4 of the substitution-evidence rule (§18.18 "Substitution
/// evidence"): returns `Some(Uncovered::FriendTemplateDecl)` or
/// `Some(Uncovered::UnsubstitutedPart)` when an entry's evidence class
/// requires a row from an instantiation that left none.
pub(super) fn gap(
    refs: &WrittenRefs,
    ast: &Ast,
    ev: &EvidenceIndex,
    members: &[WrittenRefId],
    group_parts: &[&PatternPart],
    id: WrittenRefId,
    part: Option<&PatternPart>,
) -> Option<super::Uncovered> {
    // Clause 1: Keyed (any twin part in the group being keyed covers the
    // group through its closed key account).
    if part.is_some_and(|p| is_keyed_part(ast, p))
        || group_parts.iter().any(|p| is_keyed_part(ast, p))
    {
        return None;
    }

    let site_owner = refs.site_owner(ast, id)?;

    // Clause 2: Eager (`Members`, or no part with a class owner).
    if part.is_some_and(|p| p.span.part == RegionPart::Members)
        || (part.is_none() && classify_owner(ast, site_owner) == OwnerKind::Class)
    {
        let class_pat = entity_of(ast, part.map_or(site_owner, |p| p.decl));
        let insts = ev.class_insts.get(&class_pat).map_or(&[][..], Vec::as_slice);
        if insts.iter().any(|&s| !members_have_row_for(ast, ev, members, s)) {
            return Some(if is_in_friend_decl(refs, ast, ev, id) {
                super::Uncovered::FriendTemplateDecl
            } else {
                super::Uncovered::UnsubstitutedPart
            });
        }
        return None;
    }

    // Clause 3: Lazy, trusted.
    let owner_decl = part.map_or(site_owner, |p| p.decl);
    let owner_kind = classify_owner(ast, owner_decl);
    if is_lazy_trusted(owner_kind, part.map(|p| p.span.part)) {
        return None;
    }

    // Clause 4: Lazy, untrusted.
    let insts = required_insts_for_untrusted(ast, ev, owner_decl, owner_kind);
    if insts.iter().any(|&inst| !members_have_row_for(ast, ev, members, inst)) {
        return Some(
            if owner_kind == OwnerKind::FriendNonDef || is_in_friend_decl(refs, ast, ev, id) {
                super::Uncovered::FriendTemplateDecl
            } else {
                super::Uncovered::UnsubstitutedPart
            },
        );
    }
    None
}
