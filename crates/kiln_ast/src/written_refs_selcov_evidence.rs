//! Substitution-evidence classification for `Complete` selection coverage
//! answers (spec/ast.md §18.19 "Substitution evidence", WP-5165).
//!
//! Every dependent entry is classified by its innermost part (or site owner
//! when it has no part) into one of four evidence classes:
//! 1. *Keyed*: closed substitution-key account is the evidence.
//! 2. *Eager* (`Members`, or no part with a class owner): requires a live row
//!    for every complete concrete instantiation of the owning class pattern.
//! 3. *Lazy, trusted*: `(owner, part)` is in the closed trusted table.
//! 4. *Lazy, untrusted*: requires a live row for every concrete instantiation
//!    of the nearest enclosing instantiable pattern.

use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use super::super::{REF_DEPENDENT, RegionPart, SPEC_DEAD, WrittenRefId, WrittenRefs};
use super::{PatternPart, entity_of, fn_of, is_template_parm, lift_parm};
use crate::Ast;
use crate::decl::{DeclFlags, DeclKind, DefinitionBits, FriendKind, TemplLinkKind};
use crate::ids::DeclId;
use crate::templates::SpecKind;

/// Precomputed instantiation and live-row tables used by [`gap`].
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
    /// Pattern first-declarations that had an unclassifiable specialization
    /// state: fail closed whenever evidence is checked for them.
    unclassified_patterns: FxHashSet<DeclId>,
    /// True if any specialization link in the AST was dangling or could not be
    /// associated with a template pattern: fail closed for all evidence checks.
    unclassified_all: bool,
    /// Entry -> raw `sr.spec` declarations of its live specialization rows.
    row_specs: FxHashMap<WrittenRefId, Vec<DeclId>>,
    /// Entries whose source declaration (up to the preceding `;`/`{`/`}`)
    /// carries the `friend` keyword (used to label dropped friend class
    /// template entries as `FriendTemplateDecl` when an eager check fails).
    friend_line: FxHashSet<WrittenRefId>,
}

impl EvidenceIndex {
    pub(super) fn verdict_witness(&self, ast: &Ast, pattern: DeclId) -> bool {
        let local = |&d| {
            let kind = ast
                .spec_info(d)
                .map(|(_, spec)| spec.kind)
                .or_else(|| ast.member_spec_info(d).map(|(_, spec)| spec.kind));
            kind != Some(SpecKind::ExplicitInstantiationDeclaration)
        };
        self.fn_defs.contains_key(&pattern)
            || [&self.class_insts, &self.fn_specs, &self.var_insts]
                .iter()
                .any(|map| map.get(&pattern).is_some_and(|instances| instances.iter().any(local)))
    }

    pub(super) fn verdict_gap(&self, chain: &[DeclId]) -> bool {
        self.unclassified_all || chain.iter().any(|d| self.unclassified_patterns.contains(d))
    }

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
            + self.unclassified_patterns.capacity() * size_of::<DeclId>()
            + self.row_specs.capacity() * size_of::<(WrittenRefId, Vec<DeclId>)>()
            + self.row_specs.values().map(|v| v.capacity() * size_of::<DeclId>()).sum::<usize>()
            + self.friend_line.capacity() * size_of::<WrittenRefId>()
    }
}

/// Immediate pattern origin of `d`, walking through `instantiated_from`,
/// `spec_info`, and `member_spec_info` with exhaustive [`SpecKind`] handling.
pub(super) fn origin_of(ast: &Ast, d: DeclId) -> Option<DeclId> {
    if let Some(p) = ast.instantiated_from(d)
        && p != d
    {
        return Some(p);
    }
    if let Some((_, info)) = ast.spec_info(d) {
        let from = match info.kind {
            SpecKind::ExplicitSpecialization => ast.class_scope_specialization_pattern(d),
            SpecKind::ImplicitInstantiation
            | SpecKind::ExplicitInstantiationDeclaration
            | SpecKind::ExplicitInstantiationDefinition
            | SpecKind::Undeclared => {
                if info.from != d {
                    Some(info.from)
                } else if info.template != d {
                    Some(info.template)
                } else {
                    None
                }
            }
        };
        if let Some(p) = from {
            return Some(p);
        }
    }
    if let Some((_, info)) = ast.member_spec_info(d) {
        let from = match info.kind {
            SpecKind::ExplicitSpecialization => None,
            SpecKind::ImplicitInstantiation
            | SpecKind::ExplicitInstantiationDeclaration
            | SpecKind::ExplicitInstantiationDefinition
            | SpecKind::Undeclared => {
                (info.instantiated_from != d).then_some(info.instantiated_from)
            }
        };
        if let Some(p) = from {
            return Some(p);
        }
    }
    None
}

/// Pushes `inst_first` into `map[entity_of(refs, ast, p)]` for every pattern `p`
/// reachable along `d`'s `instantiated_from` chain (also checking `first(d)`
/// when the specialization link sits on the first redeclaration). Returns
/// whether at least one pattern was recorded.
fn record_chain(
    refs: &WrittenRefs,
    ast: &Ast,
    d: DeclId,
    inst_first: DeclId,
    map: &mut FxHashMap<DeclId, Vec<DeclId>>,
) -> bool {
    let mut cur = origin_of(ast, d).or_else(|| {
        let f = ast.first(d);
        (f != d).then(|| origin_of(ast, f)).flatten()
    });
    let mut seen = 0u32;
    let mut recorded = false;
    while let Some(p) = cur {
        seen += 1;
        if seen > 16 {
            break;
        }
        let key = entity_of(refs, ast, p);
        let list = map.entry(key).or_default();
        if !list.contains(&inst_first) {
            list.push(inst_first);
        }
        recorded = true;
        cur = origin_of(ast, p);
    }
    recorded
}

/// Classification of a declaration for concrete instantiation enumeration.
enum InstClass {
    /// Pattern, invalid/failed, user-written explicit specialization,
    /// incomplete undeclared class forward declaration, or non-instantiated
    /// ordinary declaration.
    NotAnInst,
    /// Concrete instantiation to be recorded in the evidence maps (with
    /// optional fallback template entity if the origin chain is empty).
    Concrete(Option<DeclId>),
    /// Unclassifiable specialization state for one pattern: fail closed.
    Unclassified(DeclId),
    /// Corrupt/dangling specialization link: fail closed unit-wide.
    UnclassifiedAll,
}

/// Classifies one `SpecKind` on a `Specialization` or `MemberOfSpecialization`
/// link into `InstClass` (exhaustive across every `SpecKind` variant).
fn classify_spec_kind(
    refs: &WrittenRefs,
    ast: &Ast,
    d: DeclId,
    spec_kind: SpecKind,
    record_complete: Option<bool>,
    fallback_pat: DeclId,
    is_member_spec: bool,
) -> InstClass {
    match spec_kind {
        SpecKind::ImplicitInstantiation
        | SpecKind::ExplicitInstantiationDeclaration
        | SpecKind::ExplicitInstantiationDefinition => {
            if record_complete == Some(false) {
                InstClass::NotAnInst
            } else {
                InstClass::Concrete(Some(fallback_pat))
            }
        }
        SpecKind::ExplicitSpecialization => {
            if !is_member_spec && let Some(pat) = ast.class_scope_specialization_pattern(d) {
                if record_complete == Some(false) {
                    InstClass::NotAnInst
                } else {
                    InstClass::Concrete(Some(entity_of(refs, ast, pat)))
                }
            } else {
                InstClass::NotAnInst
            }
        }
        SpecKind::Undeclared => match record_complete {
            Some(true) => InstClass::Unclassified(fallback_pat),
            Some(false) => InstClass::NotAnInst,
            None => InstClass::Concrete(Some(fallback_pat)),
        },
    }
}

/// Exhaustively classifies `d` across every [`TemplLinkKind`] and [`SpecKind`]
/// so no instantiation is silently dropped.
fn classify_inst_decl(refs: &WrittenRefs, ast: &Ast, d: DeclId) -> InstClass {
    let node = ast.decls.get(d);
    if node.has(DeclFlags::DEPENDENT_CTX)
        || node.has(DeclFlags::INVALID)
        || ast.described_template(d).is_some()
        || ast.partial_spec_info(d).is_some()
        || ast.decls.subst_failed(d).is_some()
    {
        return InstClass::NotAnInst;
    }
    let kind = node.kind();
    let is_record = kind == DeclKind::CXXRecord;
    if !(is_record || kind.is_function() || kind == DeclKind::Var) {
        return InstClass::NotAnInst;
    }
    let is_complete_record =
        is_record && ast.decls.record(d).is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE));
    let record_complete = is_record.then_some(is_complete_record);
    let first = ast.first(d);
    let link = ast
        .templ_link(d)
        .get()
        .or_else(|| (first != d).then(|| ast.templ_link(first).get()).flatten());
    match link {
        Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _)) => {
            InstClass::NotAnInst
        }
        Some((TemplLinkKind::Specialization, idx)) => {
            let Some(info) = ast.templates.spec(idx) else {
                return InstClass::UnclassifiedAll;
            };
            classify_spec_kind(
                refs,
                ast,
                d,
                info.kind,
                record_complete,
                entity_of(refs, ast, info.template),
                false,
            )
        }
        Some((TemplLinkKind::MemberOfSpecialization, idx)) => {
            let Some(info) = ast.templates.member_spec(idx) else {
                return InstClass::UnclassifiedAll;
            };
            classify_spec_kind(
                refs,
                ast,
                d,
                info.kind,
                record_complete,
                entity_of(refs, ast, info.instantiated_from),
                true,
            )
        }
        None => {
            let from_map = ast.templates.instantiated_from_map(d).or_else(|| {
                (first != d).then(|| ast.templates.instantiated_from_map(first)).flatten()
            });
            if let Some(p) = from_map
                && p != d
                && p != first
            {
                if is_record && !is_complete_record {
                    InstClass::NotAnInst
                } else {
                    InstClass::Concrete(Some(entity_of(refs, ast, p)))
                }
            } else {
                InstClass::NotAnInst
            }
        }
    }
}

/// Builds the [`EvidenceIndex`] in one pass over `ast.decls.ids()` and
/// `refs.specs()`.
pub(super) fn build(refs: &WrittenRefs, ast: &Ast, sm: &SourceManager) -> EvidenceIndex {
    let mut ix = EvidenceIndex::default();
    for d in ast.decls.ids() {
        let fallback = match classify_inst_decl(refs, ast, d) {
            InstClass::NotAnInst => continue,
            InstClass::UnclassifiedAll => {
                ix.unclassified_all = true;
                continue;
            }
            InstClass::Unclassified(pat) => {
                ix.unclassified_patterns.insert(pat);
                continue;
            }
            InstClass::Concrete(fb) => fb,
        };
        let kind = ast.decls.get(d).kind();
        let inst_first = ast.first(d);
        let recorded = if kind == DeclKind::CXXRecord {
            record_chain(refs, ast, d, inst_first, &mut ix.class_insts)
        } else if kind.is_function() {
            let r1 = record_chain(refs, ast, d, inst_first, &mut ix.fn_specs);
            if ast.decls.function(d).is_some_and(|f| f.body.is_some()) {
                record_chain(refs, ast, d, inst_first, &mut ix.fn_defs);
            }
            r1
        } else if kind == DeclKind::Var {
            record_chain(refs, ast, d, inst_first, &mut ix.var_insts)
        } else {
            true
        };
        if !recorded {
            if let Some(pat) = fallback {
                ix.unclassified_patterns.insert(pat);
            } else {
                ix.unclassified_all = true;
            }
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

/// Independent pattern start for `verify_enumeration` from `spec_info` or
/// `member_spec_info` on `d` (or `first`).
fn verify_spec_start(
    ast: &Ast,
    d: DeclId,
    first: DeclId,
    is_record: bool,
    complete: bool,
) -> Option<DeclId> {
    if is_record && !complete {
        return None;
    }
    if let Some((_, info)) = ast.spec_info(d).or_else(|| ast.spec_info(first)) {
        return match info.kind {
            SpecKind::ExplicitSpecialization => ast.class_scope_specialization_pattern(d),
            SpecKind::ImplicitInstantiation
            | SpecKind::ExplicitInstantiationDeclaration
            | SpecKind::ExplicitInstantiationDefinition
            | SpecKind::Undeclared => {
                if info.from != d {
                    Some(info.from)
                } else if info.template != d {
                    Some(info.template)
                } else {
                    None
                }
            }
        };
    }
    if let Some((_, info)) = ast.member_spec_info(d).or_else(|| ast.member_spec_info(first)) {
        return match info.kind {
            SpecKind::ExplicitSpecialization => None,
            SpecKind::ImplicitInstantiation
            | SpecKind::ExplicitInstantiationDeclaration
            | SpecKind::ExplicitInstantiationDefinition
            | SpecKind::Undeclared => {
                (info.instantiated_from != d).then_some(info.instantiated_from)
            }
        };
    }
    None
}

/// Post-TU cross-check (`KILN_VERIFY_WRITTEN_REFS=1`): walks every declaration
/// in `ast.decls` independently and verifies that every concrete class,
/// function, and variable specialization instantiating a pattern is present in
/// `ev` (or marked unclassified/fail-closed).
pub(super) fn verify_enumeration(
    refs: &WrittenRefs,
    ast: &Ast,
    ev: &EvidenceIndex,
) -> Vec<(Loc, &'static str)> {
    let mut faults = Vec::new();
    if ev.unclassified_all {
        return faults;
    }
    let has_entry = |map: &FxHashMap<DeclId, Vec<DeclId>>, pat: DeclId, inst_first: DeclId| {
        ev.unclassified_patterns.contains(&pat)
            || map.get(&pat).is_some_and(|v| v.contains(&inst_first))
    };
    for d in ast.decls.ids() {
        let node = ast.decls.get(d);
        if node.has(DeclFlags::DEPENDENT_CTX)
            || node.has(DeclFlags::INVALID)
            || ast.described_template(d).is_some()
            || ast.partial_spec_info(d).is_some()
            || ast.decls.subst_failed(d).is_some()
        {
            continue;
        }
        let kind = node.kind();
        let is_record = kind == DeclKind::CXXRecord;
        let is_fn = kind.is_function();
        let is_var = kind == DeclKind::Var;
        if !(is_record || is_fn || is_var) {
            continue;
        }
        let complete = is_record
            && ast.decls.record(d).is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE));
        let first = ast.first(d);
        let Some(mut cur) = verify_spec_start(ast, d, first, is_record, complete) else {
            continue;
        };
        for _ in 0..16 {
            let pat = entity_of(refs, ast, cur);
            if is_record {
                if !has_entry(&ev.class_insts, pat, first) {
                    faults.push((
                        node.loc(),
                        "concrete class instantiation missing from selection-coverage evidence index",
                    ));
                    break;
                }
            } else if is_fn {
                if !has_entry(&ev.fn_specs, pat, first) {
                    faults.push((
                        node.loc(),
                        "concrete function specialization missing from selection-coverage evidence index",
                    ));
                    break;
                }
                if ast.decls.function(d).is_some_and(|f| f.body.is_some())
                    && !has_entry(&ev.fn_defs, pat, first)
                {
                    faults.push((
                        node.loc(),
                        "concrete function definition missing from selection-coverage evidence index",
                    ));
                    break;
                }
            } else if is_var && !has_entry(&ev.var_insts, pat, first) {
                faults.push((
                    node.loc(),
                    "concrete variable instantiation missing from selection-coverage evidence index",
                ));
                break;
            }
            let Some(next) = origin_of(ast, cur) else { break };
            cur = next;
        }
    }
    faults
}

/// Whether the declaration tokens immediately preceding `loc` (back to `;`,
/// `{`, or `}` in the same file) contain the standalone keyword `friend`.
fn decl_prefix_has_friend_kw(sm: &SourceManager, loc: Loc) -> bool {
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
fn is_non_defining_friend(refs: &WrittenRefs, ast: &Ast, d: DeclId) -> bool {
    let d = lift_parm(refs, ast, d);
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
fn is_block_scope_fn(refs: &WrittenRefs, ast: &Ast, d: DeclId) -> bool {
    let d = lift_parm(refs, ast, d);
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

/// Owner category for the Lazy-trusted table (§18.19 "Substitution evidence").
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

fn classify_owner(refs: &WrittenRefs, ast: &Ast, d: DeclId) -> OwnerKind {
    let d = lift_parm(refs, ast, d);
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
fn is_keyed_part(refs: &WrittenRefs, ast: &Ast, part: &PatternPart) -> bool {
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
            !is_non_defining_friend(refs, ast, decl) && !is_block_scope_fn(refs, ast, decl)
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
        | RegionPart::FunctionDefault
        | RegionPart::EnclosingNttpType
        | RegionPart::EnclosingTtpParams
        | RegionPart::EnclosingConstraint
        | RegionPart::EnclosingArgs
        | RegionPart::AbbreviatedConstraint => false,
    }
}

/// Clause 3 (*Lazy, trusted*): the closed table of trusted `(owner, part)`
/// pairs (§18.19 "Substitution evidence").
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
    raw.is_some_and(|e| is_non_defining_friend(refs, ast, e))
}

/// Required instantiations for a pattern under Clause 2 or Clause 4.
enum RequiredInsts<'a> {
    /// Every concrete instantiation in the slice must have a live row.
    List(&'a [DeclId]),
    /// An unclassifiable specialization state was observed for this pattern
    /// (or unit-wide): fail closed.
    Unclassified,
}

fn lookup_insts<'a>(
    ev: &'a EvidenceIndex,
    map: &'a FxHashMap<DeclId, Vec<DeclId>>,
    key: DeclId,
) -> RequiredInsts<'a> {
    if ev.unclassified_all || ev.unclassified_patterns.contains(&key) {
        return RequiredInsts::Unclassified;
    }
    RequiredInsts::List(map.get(&key).map_or(&[], Vec::as_slice))
}

/// Nearest enclosing instantiable pattern for Clause 4 (*Lazy, untrusted*),
/// returning its required list of concrete instantiations.
fn required_insts_for_untrusted<'a>(
    refs: &WrittenRefs,
    ast: &Ast,
    ev: &'a EvidenceIndex,
    owner_decl: DeclId,
    owner_kind: OwnerKind,
) -> RequiredInsts<'a> {
    if ev.unclassified_all {
        return RequiredInsts::Unclassified;
    }
    let d = lift_parm(refs, ast, owner_decl);
    let t = ast.described_template(d).unwrap_or(d);
    let pat = ast.template_info(t).and_then(|i| i.pattern).unwrap_or(t);
    match owner_kind {
        OwnerKind::FriendNonDef => {
            if let Some(cls) = enclosing_pattern_class(ast, pat) {
                return lookup_insts(ev, &ev.class_insts, entity_of(refs, ast, cls));
            }
            RequiredInsts::List(&[])
        }
        OwnerKind::BlockFn | OwnerKind::Lambda => {
            let start = if owner_kind == OwnerKind::Lambda {
                ast.decls.get(pat).ctx().unwrap_or(pat)
            } else {
                pat
            };
            enclosing_instantiable_insts(refs, ast, ev, start)
        }
        OwnerKind::Fn { defined: false } => lookup_insts(ev, &ev.fn_specs, entity_of(refs, ast, t)),
        OwnerKind::Fn { defined: true }
        | OwnerKind::HiddenFriendDef
        | OwnerKind::LocalClassMember => {
            if let Some(cls) = enclosing_pattern_class(ast, pat)
                && ast.decls.get(pat).ctx() == Some(cls)
                && ast.described_template(pat).is_none()
            {
                return lookup_insts(ev, &ev.class_insts, entity_of(refs, ast, cls));
            }
            lookup_insts(ev, &ev.fn_defs, entity_of(refs, ast, t))
        }
        OwnerKind::Var => lookup_insts(ev, &ev.var_insts, entity_of(refs, ast, t)),
        OwnerKind::Class => lookup_insts(ev, &ev.class_insts, entity_of(refs, ast, t)),
        OwnerKind::Field | OwnerKind::Other => enclosing_instantiable_insts(refs, ast, ev, pat),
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
    refs: &WrittenRefs,
    ast: &Ast,
    ev: &'a EvidenceIndex,
    mut d: DeclId,
) -> RequiredInsts<'a> {
    for _ in 0..16 {
        let Some(next) = ast.decls.lexical_ctx(d) else {
            return RequiredInsts::List(&[]);
        };
        if next == d {
            return RequiredInsts::List(&[]);
        }
        let kind = ast.decls.get(next).kind();
        if kind.is_function() {
            let is_lambda = ast
                .decls
                .get(next)
                .ctx()
                .and_then(|c| ast.decls.record(c))
                .is_some_and(|r| r.defn.contains(DefinitionBits::LAMBDA));
            if !is_lambda {
                let key = entity_of(refs, ast, next);
                if fn_has_definition_in_unit(ast, next) {
                    return lookup_insts(ev, &ev.fn_defs, key);
                }
                return lookup_insts(ev, &ev.fn_specs, key);
            }
        } else if kind == DeclKind::CXXRecord
            && ast.decls.record(next).is_none_or(|r| !r.defn.contains(DefinitionBits::LAMBDA))
        {
            return lookup_insts(ev, &ev.class_insts, entity_of(refs, ast, next));
        } else if kind == DeclKind::Var && ast.decls.get(next).has(DeclFlags::DEPENDENT_CTX) {
            return lookup_insts(ev, &ev.var_insts, entity_of(refs, ast, next));
        }
        d = next;
    }
    RequiredInsts::List(&[])
}

/// Clauses 1–4 of the substitution-evidence rule (§18.19 "Substitution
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
    if part.is_some_and(|p| is_keyed_part(refs, ast, p))
        || group_parts.iter().any(|p| is_keyed_part(refs, ast, p))
    {
        return None;
    }

    let site_owner = refs.site_owner(ast, id)?;

    // Clause 2: Eager (`Members`, or no part with a class owner).
    if part.is_some_and(|p| p.span.part == RegionPart::Members)
        || (part.is_none() && classify_owner(refs, ast, site_owner) == OwnerKind::Class)
    {
        let class_pat = entity_of(refs, ast, part.map_or(site_owner, |p| p.decl));
        let missing = match lookup_insts(ev, &ev.class_insts, class_pat) {
            RequiredInsts::Unclassified => true,
            RequiredInsts::List(insts) => {
                insts.iter().any(|&s| !members_have_row_for(ast, ev, members, s))
            }
        };
        if missing {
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
    let owner_kind = classify_owner(refs, ast, owner_decl);
    if is_lazy_trusted(owner_kind, part.map(|p| p.span.part)) {
        return None;
    }

    // Clause 4: Lazy, untrusted.
    let missing = match required_insts_for_untrusted(refs, ast, ev, owner_decl, owner_kind) {
        RequiredInsts::Unclassified => true,
        RequiredInsts::List(insts) => {
            insts.iter().any(|&inst| !members_have_row_for(ast, ev, members, inst))
        }
    };
    if missing {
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
