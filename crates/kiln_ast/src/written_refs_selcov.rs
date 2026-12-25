//! Selection coverage of pattern sites (spec/ast.md §18.19, WP-5165).
//!
//! Everything here is a query on the finished tables. A pattern site is a
//! `DEPENDENT` main-table entry; its *group* is the site and its *twins*, the entries at the same
//! offset in the equivalent parts of the other declarations of its entity.
//! [`WrittenRefs::selection_coverage`] says whether the rows of the group
//! account for every resolution a substitution made at the name.

#[path = "written_refs_selcov_alias.rs"]
mod alias;
#[path = "written_refs_selcov_enclosing.rs"]
mod enclosing;
#[path = "written_refs_selcov_evidence.rs"]
mod evidence;
#[path = "written_refs_instantiation.rs"]
pub(super) mod instantiation;
#[path = "written_refs_selcov_req.rs"]
mod requires;

use std::fmt::Write as _;

use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{FileId, Loc, SourceManager};

use super::{
    PatternNode, QualLink, REF_DEPENDENT, REF_FOLDED_OPERAND, RefRole, RegionPart, RegionSpan,
    SubstKeyId, SubstKind, Unrecorded, WrittenRefId, WrittenRefs, dump_position,
};
use crate::Ast;
use crate::attr::{AttrKind, AttrNode};
use crate::decl::{DeclFlags, DeclKind, FriendKind, FriendTarget};
use crate::expr::ExprKind;
use crate::friend_form::{FriendFormAnswer, FriendFormFlags, FriendFormKind};
use crate::ids::{
    ArgListId, AttrId, DeclId, ExprId, NnsId, QualType, StmtId, TemplateNameId, TemplateParamListId,
};
use crate::types::{ArgView, ExcSpec, Nns, TemplateName, TypeView};

/// A part of one written declaration: a run of main-table entries that a
/// substitution reads as a unit (§18.19 "Parts").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PatternPart {
    /// The written declaration whose region table holds the span.
    pub decl: DeclId,
    /// The span (`part`, `index`, `[lo, hi)`).
    pub span: RegionSpan,
    /// The span's position among `decl`'s spans of the same part and index,
    /// in source order.
    pub ordinal: u16,
}

/// The root of a written twin part, before substitution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternRoot {
    /// A written type in a signature, parameter, variable or enum.
    Type(QualType),
    /// A constraint, including a type-constraint.
    Expr(ExprId),
    /// A template template parameter's parameter list.
    Head(TemplateParamListId),
    /// The exception specification of a function declaration.
    Exception(ExcSpec),
    /// A function contract specifier.
    Contract(StmtId),
    /// The converted arguments of a partial specialization and its primary.
    Arguments(DeclId, ArgListId),
}

/// Why a group is open: another declaration of the entity writes the part
/// and is not shown to be a twin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenWhy {
    /// The declaration has no region table (keys were off where it was
    /// parsed, or its region was withheld on import).
    NoRegion,
    /// Its root of the part is not equivalent (`Ast::exprs_equivalent`, or
    /// canonical type identity).
    NotEquivalent,
    /// Its entries do not align with the site's part.
    Shape,
    /// A dependent entry of its part found other declarations at its
    /// definition.
    Found {
        /// That entry, the twin of the first entry that differs.
        at: WrittenRefId,
    },
}

/// A site kind that §18.9.1 lists as not covered: no rows is not proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uncovered {
    /// A name in a redeclared member variable template (WP-4377).
    MemberVarTemplate,
    /// A dependent entry with no pattern node: no recording site
    /// substitutes it.
    NoPatternNode,
    /// A name in a qualified friend declaration, a [temp.friend]/5 member-of-
    /// class-template friend declaration, or a friend template declaration in
    /// a class template (not a function definition).
    FriendTemplateDecl,
    /// A dependent type, template, or qualifier entry loaded from an imported
    /// module declaration image (§18.9.4).
    ModuleImagePattern,
    /// A dependent entry inside an opaque template argument list
    /// (§18.19 "Clause A, `discarded-alias-arg`").
    DiscardedAliasArg,
    /// A dependent entry in a spliced pattern: an alias template's type-id, a
    /// template parameter's default argument, or a non-type template
    /// parameter's declared type (§18.19 "Clause B, `spliced-pattern`").
    SplicedPattern,
    /// A dependent entry in a declaration attribute or alignment specifier
    /// (`alignas`, `enable_if`, etc.) of a redeclared entity (§18.19).
    DeclAttribute,
    /// A dependent entry inside a folded operand omitted from substitution
    /// (§18.19 "Clause C, `folded-operand`").
    FoldedOperand,
    /// A dependent entry whose evidence class requires a row from every
    /// concrete instantiation of its owning or enclosing pattern and at least
    /// one instantiation left no row (§18.19 "Substitution evidence").
    UnsubstitutedPart,
    /// A dependent entry inside a `requires`-expression outside a covering
    /// `Constraint` part of its own entity (§18.19, WP-5252): failed lookups
    /// inside such a `requires`-expression settle the requirement to `false`
    /// without recording a specialization row, a satisfaction key, or a miss.
    RequiresExpr,
}

/// Why a pattern site's selections may be missing from the rows of its
/// group, in the order the rule tests them (§18.19 "Complete").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverageGap {
    /// Not a dependent entry.
    NotPattern,
    /// Substitution keys were off: no part spans exist.
    KeysOff,
    /// The unit had an error.
    UnitErrors,
    /// An unrecorded source (§18.10.3) covers a member of the group.
    Unrecorded,
    /// An instantiation or a cache fill happened while recording was
    /// suspended.
    SuspendedInstantiation,
    /// The site's owner has several declarations and no span of it holds
    /// the site.
    UnclassifiedPosition {
        /// The declaration that owns the site.
        owner: DeclId,
    },
    /// Another declaration writes the site's part and is not its twin.
    OpenGroup {
        /// That declaration.
        decl: DeclId,
        /// Why.
        why: OpenWhy,
    },
    /// The site or a twin is of a kind not covered.
    Uncovered {
        /// The kind.
        kind: Uncovered,
    },
    /// A miss applies to a member of the group or to its entity.
    Miss {
        /// Its index in `spec_misses()`.
        index: u32,
    },
    /// A committed key over a part of the group has an open account, beyond
    /// the charge of a bare missing place (§18.14.12).
    KeyAccount {
        /// The key.
        key: SubstKeyId,
    },
}

impl CoverageGap {
    /// The gap's class as the census counts it.
    pub const fn class(self) -> &'static str {
        match self {
            CoverageGap::NotPattern => "not-pattern",
            CoverageGap::KeysOff => "keys-off",
            CoverageGap::UnitErrors => "unit-errors",
            CoverageGap::Unrecorded => "unrecorded",
            CoverageGap::SuspendedInstantiation => "suspended-instantiation",
            CoverageGap::UnclassifiedPosition { .. } => "unclassified-position",
            CoverageGap::OpenGroup { why: OpenWhy::NoRegion, .. } => "open-group(no-region)",
            CoverageGap::OpenGroup { why: OpenWhy::NotEquivalent, .. } => {
                "open-group(not-equivalent)"
            }
            CoverageGap::OpenGroup { why: OpenWhy::Shape, .. } => "open-group(shape)",
            CoverageGap::OpenGroup { why: OpenWhy::Found { .. }, .. } => "open-group(found)",
            CoverageGap::Uncovered { kind: Uncovered::MemberVarTemplate } => {
                "uncovered(member-var-template)"
            }
            CoverageGap::Uncovered { kind: Uncovered::NoPatternNode } => {
                "uncovered(no-pattern-node)"
            }
            CoverageGap::Uncovered { kind: Uncovered::FriendTemplateDecl } => {
                "uncovered(friend-template-decl)"
            }
            CoverageGap::Uncovered { kind: Uncovered::ModuleImagePattern } => {
                "uncovered(module-image-pattern)"
            }
            CoverageGap::Uncovered { kind: Uncovered::DiscardedAliasArg } => {
                "uncovered(discarded-alias-arg)"
            }
            CoverageGap::Uncovered { kind: Uncovered::SplicedPattern } => {
                "uncovered(spliced-pattern)"
            }
            CoverageGap::Uncovered { kind: Uncovered::DeclAttribute } => {
                "uncovered(decl-attribute)"
            }
            CoverageGap::Uncovered { kind: Uncovered::FoldedOperand } => {
                "uncovered(folded-operand)"
            }
            CoverageGap::Uncovered { kind: Uncovered::UnsubstitutedPart } => {
                "uncovered(unsubstituted-part)"
            }
            CoverageGap::Uncovered { kind: Uncovered::RequiresExpr } => "uncovered(requires-expr)",
            CoverageGap::Miss { .. } => "miss",
            CoverageGap::KeyAccount { .. } => "key-account",
        }
    }
}

/// The answer for one pattern site, or for the token-less selections of
/// one holder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionCoverage {
    /// Every resolution a completed substitution made at the name is a row
    /// of a member of the group. No rows: none was made.
    Complete,
    /// A resolution may be missing.
    Incomplete(CoverageGap),
}

/// A pattern site with its twins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionGroup {
    /// The part the site lies in; `None` when its owner has one declaration
    /// and no span holds the site.
    pub part: Option<PatternPart>,
    /// The parts paired with `part`, one per other declaration that writes
    /// it.
    pub parts: Vec<PatternPart>,
    /// The twins of the site, one per element of `parts`. A site in a class
    /// head that a member's declaration repeats names the class's
    /// declarations only ([`WrittenRefs::selection_copies`] has every copy).
    pub twins: Vec<WrittenRefId>,
}

impl SelectionGroup {
    /// The members of the group of `site` that a substitution can reach,
    /// with their parts: all but the sites in repeated class heads.
    fn substituted(&self, site: WrittenRefId) -> (Vec<WrittenRefId>, Vec<&PatternPart>) {
        let Some(part) = &self.part else { return (vec![site], Vec::new()) };
        std::iter::once((site, part))
            .chain(self.twins.iter().copied().zip(&self.parts))
            .filter(|(_, p)| !p.span.part.is_enclosing())
            .unzip()
    }
}

/// Whether one declaration alone writes a part of this kind.
pub const fn unique_part(part: RegionPart) -> bool {
    matches!(
        part,
        RegionPart::DefaultArg
            | RegionPart::Explicit
            | RegionPart::BaseClause
            | RegionPart::VarInit
            | RegionPart::ConstexprBody
            | RegionPart::Body
            | RegionPart::Members
            | RegionPart::FunctionDefault
    )
}

/// What the queries read, built once from the finished tables and held by
/// the client: per entry its innermost span, whether it has a pattern node
/// and whether an unrecorded source covers it; per declaration its open
/// keys; per miss its owners.
#[derive(Clone, Debug, Default)]
pub struct SelectionCoverageIndex {
    /// Every non-empty span with its written declaration.
    spans: Vec<PatternPart>,
    /// All non-empty parts of each written declaration, in identity order.
    parts: FxHashMap<DeclId, Vec<PatternPart>>,
    /// The out-of-line member declarations that repeat a partial's args.
    member_args: FxHashMap<DeclId, Vec<DeclId>>,
    /// Per span: another declaration has a span of the same extent (a
    /// decl-specifier-seq shared by several declarators).
    shared: Vec<bool>,
    /// The constraint expression matched to each span by its source extent.
    constraint_roots: FxHashMap<(DeclId, u32), ExprId>,
    /// Per entry: one more than the index in `spans` of the innermost span
    /// that holds it, or 0.
    innermost: Vec<u32>,
    /// Per entry: it has a pattern node.
    nodes: Vec<bool>,
    /// Per entry: its pattern node is a dependent type or template name.
    type_or_template_node: Vec<bool>,
    /// Per entry: loaded from an imported module declaration image; empty
    /// when no image entries exist.
    image_entry: Vec<bool>,
    /// Opaque template argument lists `(lo, hi)` in parse order.
    opaque_lists: Vec<(u32, u32)>,
    /// Per entry: dependent entry inside an opaque template argument list
    /// (Clause A, `discarded-alias-arg`).
    discarded_alias_arg: Vec<bool>,
    /// Per entry: lies in an alias type-id, template parameter default
    /// argument, or NTTP declared type (Clause B, `spliced-pattern`).
    spliced_pattern: Vec<bool>,
    /// Per entry: dependent entry inside a `requires`-expression (derived at
    /// query time; empty when the unit contains no `requires`-expressions).
    in_requires: Vec<bool>,
    /// Per entry: dependent entry in a declaration attribute or alignment
    /// specifier of a redeclared entity (`decl-attribute`).
    decl_attr: Vec<bool>,
    /// Per entry: dependent entry in a [temp.friend]/5 member-of-class-
    /// template friend declaration (`friend-template-decl`).
    member_friend: Vec<bool>,
    /// Per entry: 1-based index into `name_pool` for `REF_DEPENDENT` and
    /// opaque-list entries' written spelling, or 0 when unavailable.
    entry_names: Vec<u32>,
    /// Interned written spellings for `entry_names`.
    name_pool: Vec<Box<str>>,
    /// Redeclared entities with an unclassified dependent site.
    unclassified_holders: FxHashMap<DeclId, DeclId>,
    /// Entities with an uncovered dependent site.
    uncovered_holders: FxHashMap<DeclId, Uncovered>,
    /// Entities with a `SpecMiss` at one of their own sites.
    holder_site_misses: FxHashMap<DeclId, u32>,
    /// Per entry: an unrecorded source covers it; empty when none does.
    unrecorded: Vec<bool>,
    /// Some unrecorded source covers every entry.
    unrecorded_all: bool,
    /// Per written declaration: the committed keys over its region whose
    /// account is open.
    open_keys: FxHashMap<DeclId, Vec<(SubstKind, SubstKeyId)>>,
    /// The first miss at each written occurrence and for each owner.
    misses_at: FxHashMap<Loc, u32>,
    misses_of: FxHashMap<DeclId, u32>,
    /// The first translation-unit miss, which takes priority over local misses.
    unit_miss: Option<u32>,
    /// The class heads that out-of-class declarations repeat.
    enclosing: enclosing::EnclosingIndex,
    /// Instantiation and live-row tables for the substitution-evidence check.
    evidence: evidence::EvidenceIndex,
    instantiation: instantiation::InstantiationIndex,
}

impl SelectionCoverageIndex {
    /// The bytes the index holds, for a client's budget.
    pub fn heap_bytes(&self) -> usize {
        self.spans.capacity() * size_of::<PatternPart>()
            + self.parts.capacity() * size_of::<(DeclId, Vec<PatternPart>)>()
            + self.parts.values().map(|p| p.capacity() * size_of::<PatternPart>()).sum::<usize>()
            + self.member_args.capacity() * size_of::<(DeclId, Vec<DeclId>)>()
            + self.member_args.values().map(|d| d.capacity() * size_of::<DeclId>()).sum::<usize>()
            + self.shared.capacity()
            + self.innermost.capacity() * 4
            + self.nodes.capacity()
            + self.type_or_template_node.capacity()
            + self.image_entry.capacity()
            + self.opaque_lists.capacity() * size_of::<(u32, u32)>()
            + self.discarded_alias_arg.capacity()
            + self.spliced_pattern.capacity()
            + self.in_requires.capacity()
            + self.entry_names.capacity() * 4
            + self.name_pool.capacity() * size_of::<Box<str>>()
            + self.name_pool.iter().map(|s| s.len()).sum::<usize>()
            + self.unrecorded.capacity()
            + self.constraint_roots.capacity() * size_of::<((DeclId, u32), ExprId)>()
            + self.open_keys.capacity() * size_of::<(DeclId, Vec<(SubstKind, SubstKeyId)>)>()
            + self.enclosing.heap_bytes()
            + self.evidence.heap_bytes()
            + self.instantiation.heap_bytes()
            + self
                .open_keys
                .values()
                .map(|k| k.capacity() * size_of::<(SubstKind, SubstKeyId)>())
                .sum::<usize>()
            + self.misses_at.capacity() * size_of::<(Loc, u32)>()
            + self.misses_of.capacity() * size_of::<(DeclId, u32)>()
            + self.unclassified_holders.capacity() * size_of::<(DeclId, DeclId)>()
            + self.uncovered_holders.capacity() * size_of::<(DeclId, Uncovered)>()
            + self.holder_site_misses.capacity() * size_of::<(DeclId, u32)>()
    }

    fn is_image_type_site(&self, refs: &WrittenRefs, id: WrittenRefId) -> bool {
        let i = id.index();
        self.image_entry.get(i).copied().unwrap_or(false)
            && (self.type_or_template_node.get(i).copied().unwrap_or(false)
                || matches!(refs.get(id).role, RefRole::Type | RefRole::Template | RefRole::Nns))
    }

    fn applicable_miss(
        &self,
        owners: &[DeclId],
        sites: impl Iterator<Item = Loc>,
        extra: Option<u32>,
    ) -> Option<u32> {
        self.unit_miss.or_else(|| {
            let by_owner = owners.iter().filter_map(|owner| self.misses_of.get(owner));
            let by_site = sites.filter_map(|at| self.misses_at.get(&at));
            by_owner.chain(by_site).copied().chain(extra).min()
        })
    }

    fn classify_spans(&mut self, refs: &WrittenRefs, ast: &Ast, entries: usize) {
        let spans = &mut self.spans;
        // Widest first, so that painting leaves each entry with its
        // innermost span. An enclosing region can have exactly the same
        // entries as a single part within it.
        let priority = |p: &PatternPart| match p.span.part {
            RegionPart::Members => 0,
            RegionPart::Body => 1,
            RegionPart::ConstexprBody => 2,
            _ if is_template_parm(ast, p.decl) => 3,
            _ => 4,
        };
        // An invented parameter `C auto x` has one written extent for its
        // type and its type-constraint ([dcl.fct]/22). Its names are the
        // constraint's, as in a written head: a `Satisfaction` key reads
        // them.
        let is_constraint = |s: RegionSpan| s.part == RegionPart::Constraint;
        spans.sort_by_key(|p| {
            let s = p.span;
            let extent = (std::cmp::Reverse(s.hi - s.lo), s.lo);
            (extent, priority(p), p.decl, is_constraint(s), s.part, s.index)
        });
        self.shared.resize(spans.len(), false);
        let mut start = 0;
        for same_extent in spans.chunk_by(|a, b| a.span.lo == b.span.lo && a.span.hi == b.span.hi) {
            let end = start + same_extent.len();
            if same_extent.len() > 1 {
                let highest = priority(&same_extent[same_extent.len() - 1]);
                let mut entities = same_extent
                    .iter()
                    .filter(|p| highest == 4 && priority(p) == highest)
                    .map(|p| entity_of(refs, ast, p.decl));
                if let Some(first) = entities.next()
                    && entities.any(|d| d != first)
                {
                    self.shared[start..end].fill(true);
                }
            }
            start = end;
        }
        self.innermost.resize(entries, 0);
        for (n, &PatternPart { span: s, .. }) in spans.iter().enumerate() {
            let hi = (s.hi as usize).min(entries);
            let lo = (s.lo as usize).min(hi);
            self.innermost[lo..hi].fill(n as u32 + 1);
        }
    }

    fn parts_of(&self, decl: DeclId) -> &[PatternPart] {
        self.parts.get(&decl).map_or(&[], Vec::as_slice)
    }
}

/// Whether `d` is a template parameter.
fn is_template_parm(ast: &Ast, d: DeclId) -> bool {
    matches!(
        ast.decls.get(d).kind(),
        DeclKind::TemplateTypeParm | DeclKind::NonTypeTemplateParm | DeclKind::TemplateTemplateParm
    )
}

/// `d` lifted from a function, function-prototype, template, or
/// `requires`-expression parameter (and its `RequiresExprBody` scope) to what
/// declares it. A function-prototype `ParmVar` has no adopting function
/// declaration and keeps its surrounding lexical scope as its AST `ctx`, so it
/// lifts through `WrittenRefs::prototype_param_owner` (§18.3.2).
fn lift_parm(refs: &WrittenRefs, ast: &Ast, mut d: DeclId) -> DeclId {
    for _ in 0..16 {
        if let Some(owner) = refs.prototype_param_owner(d) {
            d = owner;
            continue;
        }
        match ast.decls.get(d).kind() {
            DeclKind::ParmVar
            | DeclKind::RequiresExprBody
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm => match ast.decls.get(d).ctx() {
                Some(c) => d = c,
                None => break,
            },
            _ => break,
        }
    }
    d
}

/// The entity of `d` as one declaration: lifted from a parameter, the
/// template a pattern describes, then the first declaration.
fn entity_of(refs: &WrittenRefs, ast: &Ast, d: DeclId) -> DeclId {
    let d = lift_parm(refs, ast, d);
    ast.first(ast.described_template(d).unwrap_or(d))
}

/// The function declaration of `d`: a function template's pattern, or `d`.
fn fn_of(ast: &Ast, d: DeclId) -> Option<DeclId> {
    if ast.decls.get(d).kind() == DeclKind::FunctionTemplate {
        return ast.template_info(d)?.pattern;
    }
    ast.decls.function(d).map(|_| d)
}

/// The template head of `d`: a template's, a pattern's template's, or a
/// partial specialization's.
fn head_of(ast: &Ast, d: DeclId) -> Option<TemplateParamListId> {
    if let Some(i) = ast.template_info(d) {
        return Some(i.params);
    }
    if let Some((_, p)) = ast.partial_spec_info(d) {
        return Some(p.params);
    }
    ast.described_template(d).and_then(|t| ast.template_info(t)).map(|i| i.params)
}

/// The parameter written at `index` in this declaration's own head.
fn head_parameter(ast: &Ast, decl: DeclId, index: usize) -> Option<DeclId> {
    let head = ast.templates.param_list(head_of(ast, decl)?);
    ast.lists.iter::<DeclId>(head.params).nth(index)
}

/// The class or variable partial whose arguments the part writes.
fn written_partial(ast: &Ast, d: DeclId) -> Option<DeclId> {
    if ast.partial_spec_info(d).is_some() {
        return Some(d);
    }
    let member = ast.template_info(d).and_then(|info| info.pattern).unwrap_or(d);
    let owner = ast.decls.get(member).ctx()?;
    ast.partial_spec_info(owner).map(|_| owner)
}

/// The first declaration of a template name, unwrapping qualified sugar.
fn template_name_decl(ast: &Ast, mut name: TemplateNameId) -> Option<DeclId> {
    for _ in 0..8 {
        match ast.types.template_name_view(name) {
            TemplateName::Template(d) => return Some(ast.first(d)),
            TemplateName::Qualified { underlying, .. } => name = underlying,
            _ => return None,
        }
    }
    None
}

/// The written template arguments of an out-of-line member's declarator
/// qualifier component naming `template`, or `None` if absent or ambiguous.
fn member_partial_qualifier_args(ast: &Ast, decl: DeclId, template: DeclId) -> Option<ArgListId> {
    let target = ast.first(template);
    let member = ast.template_info(decl).and_then(|info| info.pattern).unwrap_or(decl);
    let mut cur = ast.decl_qualifier(member).or_else(|| ast.decl_qualifier(decl));
    let mut found = None;
    while let Some(id) = cur {
        let (prefix, ty) = match ast.types.nns_view(id) {
            Nns::Type { prefix, ty, .. } => (prefix, Some(ty)),
            Nns::Namespace { prefix, .. }
            | Nns::NamespaceAlias { prefix, .. }
            | Nns::Identifier { prefix, .. } => (prefix, None),
            Nns::Global | Nns::Splice(_) => (None, None),
        };
        if let Some(mut t) = ty {
            if let TypeView::Elaborated { named, .. } = ast.types.view(t.ty()) {
                t = named;
            }
            if let TypeView::TemplateSpecialization { name, args, alias: false, .. } =
                ast.types.view(t.ty())
                && template_name_decl(ast, name) == Some(target)
            {
                if found.is_some() {
                    return None;
                }
                found = Some(args);
            }
        }
        cur = prefix;
    }
    found
}

fn nns_contains_pattern(
    ast: &Ast,
    nns: NnsId,
    target_ty: Option<QualType>,
    target_tmpl: Option<TemplateNameId>,
    depth: u32,
) -> bool {
    if depth == 0 {
        return false;
    }
    match ast.types.nns_view(nns) {
        Nns::Type { prefix, ty, .. } => {
            type_contains_pattern(ast, ty, target_ty, target_tmpl, depth - 1)
                || prefix.is_some_and(|p| {
                    nns_contains_pattern(ast, p, target_ty, target_tmpl, depth - 1)
                })
        }
        Nns::Namespace { prefix, .. }
        | Nns::NamespaceAlias { prefix, .. }
        | Nns::Identifier { prefix, .. } => {
            prefix.is_some_and(|p| nns_contains_pattern(ast, p, target_ty, target_tmpl, depth - 1))
        }
        Nns::Global | Nns::Splice(_) => false,
    }
}

fn args_contains_pattern(
    ast: &Ast,
    args: ArgListId,
    target_ty: Option<QualType>,
    target_tmpl: Option<TemplateNameId>,
    depth: u32,
) -> bool {
    if depth == 0 {
        return false;
    }
    ast.types.args(args).iter().any(|arg| match arg.view() {
        ArgView::Type(t) => type_contains_pattern(ast, t, target_ty, target_tmpl, depth - 1),
        ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
            target_tmpl == Some(n)
                || match ast.types.template_name_view(n) {
                    TemplateName::Qualified { nns, .. }
                    | TemplateName::DependentIdentifier { nns, .. } => {
                        nns_contains_pattern(ast, nns, target_ty, target_tmpl, depth - 1)
                    }
                    _ => false,
                }
        }
        ArgView::Pack(p) => args_contains_pattern(ast, p, target_ty, target_tmpl, depth - 1),
        _ => false,
    })
}

fn type_contains_pattern(
    ast: &Ast,
    ty: QualType,
    target_ty: Option<QualType>,
    target_tmpl: Option<TemplateNameId>,
    depth: u32,
) -> bool {
    if depth == 0 {
        return false;
    }
    if target_ty.is_some_and(|t| t.without_quals() == ty.without_quals()) {
        return true;
    }
    let next = depth - 1;
    match ast.types.view(ty.ty()) {
        TypeView::Pointer(t)
        | TypeView::LValueRef(t)
        | TypeView::RValueRef(t)
        | TypeView::IncompleteArray(t)
        | TypeView::VariableArray { elem: t, .. }
        | TypeView::DependentSizedArray { elem: t, .. }
        | TypeView::Paren(t)
        | TypeView::Complex(t)
        | TypeView::Atomic(t)
        | TypeView::Vector { elem: t, .. }
        | TypeView::DependentVector { elem: t, .. }
        | TypeView::ExtQual { base: t, .. }
        | TypeView::DependentAddrSpace { pointee: t, .. }
        | TypeView::PackExpansion { pattern: t, .. }
        | TypeView::PackIndexing { pattern: t, .. }
        | TypeView::UnaryTransform { base: t, .. }
        | TypeView::Attributed { modified: t, .. }
        | TypeView::Decayed { original: t, .. } => {
            type_contains_pattern(ast, t, target_ty, target_tmpl, next)
        }
        TypeView::ConstantArray(a) => {
            type_contains_pattern(ast, a.elem, target_ty, target_tmpl, next)
        }
        TypeView::MemberPointer { pointee, class } => {
            type_contains_pattern(ast, pointee, target_ty, target_tmpl, next)
                || type_contains_pattern(ast, QualType::unqual(class), target_ty, target_tmpl, next)
        }
        TypeView::Function(p) => {
            type_contains_pattern(ast, p.ret(), target_ty, target_tmpl, next)
                || ast
                    .types
                    .params(&p)
                    .iter()
                    .any(|&pt| type_contains_pattern(ast, pt, target_ty, target_tmpl, next))
        }
        TypeView::Elaborated { nns, named, .. } => {
            type_contains_pattern(ast, named, target_ty, target_tmpl, next)
                || nns.is_some_and(|n| nns_contains_pattern(ast, n, target_ty, target_tmpl, next))
        }
        TypeView::QualifiedArray { base, .. } => {
            type_contains_pattern(ast, QualType::unqual(base), target_ty, target_tmpl, next)
        }
        TypeView::TemplateSpecialization { name, args, .. } => {
            target_tmpl == Some(name)
                || args_contains_pattern(ast, args, target_ty, target_tmpl, next)
                || match ast.types.template_name_view(name) {
                    TemplateName::Qualified { nns, .. }
                    | TemplateName::DependentIdentifier { nns, .. } => {
                        nns_contains_pattern(ast, nns, target_ty, target_tmpl, next)
                    }
                    _ => false,
                }
        }
        TypeView::DependentName { nns, .. } => {
            nns_contains_pattern(ast, nns, target_ty, target_tmpl, next)
        }
        TypeView::DependentTemplateSpecialization { nns, args, .. } => {
            nns_contains_pattern(ast, nns, target_ty, target_tmpl, next)
                || args_contains_pattern(ast, args, target_ty, target_tmpl, next)
        }
        TypeView::Auto { args: Some(args), .. } => {
            args_contains_pattern(ast, args, target_ty, target_tmpl, next)
        }
        _ => false,
    }
}

/// Whether dependent entry `id` (with no covering part of its redeclared
/// `owner`) lies inside a declaration attribute, alignment specifier, or
/// annotation operand written on `owner`.
fn is_decl_attr_site(
    refs: &WrittenRefs,
    ast: &Ast,
    sm: &SourceManager,
    owner: DeclId,
    id: WrittenRefId,
) -> bool {
    let entry_pos = sm.offset_of(sm.expansion_loc(refs.get(id).range.lo));
    let mut decls = [None; 3];
    decls[0] = Some(owner);
    if let Some(t) = ast.described_template(owner) {
        decls[1] = Some(t);
    }
    if let Some(p) = ast.template_info(owner).and_then(|i| i.pattern) {
        decls[2] = Some(p);
    }
    let mut exprs = Vec::new();
    let mut types = Vec::new();
    for d in decls.into_iter().flatten() {
        if ast.decls.get(d).has(DeclFlags::HAS_ATTRS) {
            for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)) {
                let n = ast.attrs.get(a);
                if n.flags & AttrNode::INHERITED != 0 {
                    continue;
                }
                ast.attr_written_exprs(a, &mut exprs);
                match n.kind {
                    AttrKind::ALIGNED | AttrKind::PREFERRED_NAME => {
                        if let Some(t) = QualType::from_raw(n.b) {
                            types.push(t);
                        }
                    }
                    AttrKind::GSL_OWNER | AttrKind::GSL_POINTER
                        if n.flags & AttrNode::GSL_HAS_TYPE != 0 =>
                    {
                        if let Some(t) = QualType::from_raw(n.b) {
                            types.push(t);
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(&e) = ast.decls.cold.alignment.get(d) {
            exprs.push(e);
        }
        for ann in ast.lists.iter::<crate::annot::AnnId>(ast.annots.of_decl(d)) {
            exprs.push(ast.annots.get(ann).expr);
        }
    }
    if let Some((file, off)) = entry_pos {
        for e in exprs {
            if let (Some((bf, bo)), Some((ef, eo))) = (
                sm.offset_of(sm.expansion_loc(ast.begin_loc(e))),
                sm.offset_of(sm.expansion_loc(ast.end_loc(e))),
            ) && bf == file
                && ef == file
                && bo <= off
                && off <= eo
            {
                return true;
            }
        }
    }
    if !types.is_empty() {
        for (node, nid) in refs.pattern_nodes() {
            if nid != id {
                continue;
            }
            let (target_ty, target_tmpl) = match node {
                PatternNode::Type(t, _) => (Some(t), None),
                PatternNode::Template(n, _) => (None, Some(n)),
                _ => continue,
            };
            if types.iter().any(|&t| type_contains_pattern(ast, t, target_ty, target_tmpl, 16)) {
                return true;
            }
        }
    }
    false
}

/// Whether a non-`Friend` declaration (the target or owner of a friend
/// declaration's signature/parameters) belongs to an uncovered friend family:
/// any qualified friend declaration, or a friend template declaration (class
/// template, or non-definition function template) in a class template.
fn is_uncovered_friend_target(ast: &Ast, decl: DeclId) -> bool {
    let t = ast.described_template(decl).unwrap_or(decl);
    let pattern = ast.template_info(t).and_then(|i| i.pattern).unwrap_or(t);
    let pd = ast.decls.get(pattern);
    if pd.misc().friend() == FriendKind::None
        && ast.decls.get(t).misc().friend() == FriendKind::None
    {
        return false;
    }
    if ast.decl_qualifier(pattern).is_some() || ast.decl_qualifier(t).is_some() {
        return true;
    }
    let in_dep_ctx = ast
        .decls
        .lexical_ctx(pattern)
        .or_else(|| ast.decls.lexical_ctx(t))
        .is_some_and(|c| ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX));
    if !in_dep_ctx {
        return false;
    }
    match ast.decls.get(t).kind() {
        DeclKind::FunctionTemplate => ast.decls.function(pattern).is_some_and(|f| f.body.is_none()),
        DeclKind::ClassTemplate => true,
        _ => false,
    }
}

/// Whether `fd` is an uncovered `Friend` declaration: any [temp.friend]/5
/// friend, any qualified friend (dependent or non-dependent qualifier,
/// function, template, special member, specialization, or class), any
/// friend class template declaration with an own head, any special-member or
/// function-type friend target, or a module-image `Friend` whose form was not
/// carried in a dependent context or with a dependent type target.
fn is_uncovered_friend(ast: &Ast, fd: DeclId) -> bool {
    if ast.decls.get(fd).kind() != DeclKind::Friend {
        return false;
    }
    match ast.friend_form(fd) {
        FriendFormAnswer::Row(v) => {
            let row = v.form();
            if row.flags.contains(FriendFormFlags::EVERY_SPEC)
                || row.qualifier.is_some()
                || matches!(
                    row.kind,
                    FriendFormKind::Constructor
                        | FriendFormKind::Destructor
                        | FriendFormKind::Conversion
                )
                || (row.kind == FriendFormKind::Class && !ast.lists.is_empty(row.heads))
            {
                return true;
            }
        }
        FriendFormAnswer::NotCarried => {
            if ast.decl_qualifier(fd).is_some()
                || matches!(
                    ast.decls.friend_target(fd),
                    FriendTarget::Type { ty, .. } if ast.types.is_dependent(ty)
                )
                || ast
                    .decls
                    .get(fd)
                    .ctx()
                    .is_some_and(|c| ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX))
            {
                return true;
            }
        }
        FriendFormAnswer::None => {}
    }
    if ast.decl_qualifier(fd).is_some() {
        return true;
    }
    match ast.decls.friend_target(fd) {
        FriendTarget::Type { ty, .. } => ast.types.is_function(ty),
        FriendTarget::Decl(target) => is_uncovered_friend_target(ast, target),
    }
}

/// Maps each befriending record declaration to its uncovered `Friend` member
/// declarations.
fn collect_uncovered_friends(ast: &Ast) -> FxHashMap<DeclId, Vec<DeclId>> {
    let mut map: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
    let candidates = ast
        .decls
        .friend_forms()
        .map(|(fd, _)| fd)
        .chain(ast.decls.cold.friend_form.iter().map(|(fd, _)| fd))
        .chain(ast.decls.cold.decl_qualifier.iter().map(|(fd, _)| fd))
        .chain(ast.decls.cold.friend_bindings.iter().map(|(fd, _)| fd));
    for fd in candidates {
        if is_uncovered_friend(ast, fd)
            && let Some(record) = ast.decls.get(fd).ctx()
        {
            map.entry(record).or_default().push(fd);
        }
    }
    for friends in map.values_mut() {
        friends.sort_unstable();
        friends.dedup();
    }
    map
}

fn loc_in_span(sm: &SourceManager, pos: Option<(FileId, u32)>, lo: Loc, hi: Loc) -> bool {
    let Some((file, off)) = pos else { return false };
    let (Some((bf, bo)), Some((ef, eo))) =
        (sm.offset_of(sm.expansion_loc(lo)), sm.offset_of(sm.expansion_loc(hi)))
    else {
        return false;
    };
    bf == file && ef == file && bo <= off && off <= eo
}

/// Whether entry `id` (at `entry_pos`) falls inside the written parts of
/// `Friend` declaration `fd` belonging to `record`.
fn entry_matches_friend_decl(
    refs: &WrittenRefs,
    ast: &Ast,
    sm: &SourceManager,
    record: DeclId,
    fd: DeclId,
    id: WrittenRefId,
    entry_pos: Option<(FileId, u32)>,
) -> bool {
    let entry_idx = id.index() as u32;
    for head_id in ast.friend_own_heads(fd) {
        if let Some((start, len)) = refs.friend_head_range(head_id)
            && start <= entry_idx
            && entry_idx < start.saturating_add(len)
        {
            return true;
        }
    }
    if entry_pos.is_some() && entry_pos == sm.offset_of(sm.expansion_loc(ast.decls.get(fd).loc())) {
        return true;
    }
    let mut exprs = Vec::new();
    let mut qual_nns = ast.decl_qualifier(fd);
    let mut row_args = None;
    match ast.friend_form(fd) {
        FriendFormAnswer::Row(view) => {
            let row = view.form();
            if entry_pos.is_some()
                && (entry_pos == sm.offset_of(sm.expansion_loc(row.name_loc))
                    || (row.qualifier_loc.is_valid()
                        && entry_pos == sm.offset_of(sm.expansion_loc(row.qualifier_loc))))
            {
                return true;
            }
            for head_id in ast.lists.iter::<TemplateParamListId>(row.heads) {
                let head = ast.templates.param_list(head_id);
                if loc_in_span(sm, entry_pos, head.template_loc, head.r_angle) {
                    return true;
                }
                if let Some(req) = head.requires {
                    exprs.push(req);
                }
                for param in ast.lists.iter::<DeclId>(head.params) {
                    if let Some(c) = ast.template_parm(param).and_then(|p| p.constraint) {
                        exprs.push(c);
                    }
                }
            }
            if let Some(req) = row.requires {
                exprs.push(req);
            }
            qual_nns = row.qualifier.or(qual_nns);
            row_args = row.args;
        }
        FriendFormAnswer::NotCarried => {
            if !ast.decls.get(record).has(DeclFlags::DEPENDENT_CTX) {
                return true;
            }
        }
        FriendFormAnswer::None => {}
    }
    let target_type = match ast.decls.friend_target(fd) {
        FriendTarget::Type { ty, .. } => {
            ast.types.written_exprs(ty, &mut exprs);
            Some(ty)
        }
        FriendTarget::Decl(_) => None,
    };
    if exprs.iter().any(|&e| loc_in_span(sm, entry_pos, ast.begin_loc(e), ast.end_loc(e))) {
        return true;
    }
    for (node, nid) in refs.pattern_nodes() {
        if nid != id {
            continue;
        }
        let (target_ty, target_tmpl) = match node {
            PatternNode::Type(t, _) => (Some(t), None),
            PatternNode::Template(n, _) => (None, Some(n)),
            _ => continue,
        };
        if target_type.is_some_and(|t| type_contains_pattern(ast, t, target_ty, target_tmpl, 16))
            || qual_nns.is_some_and(|n| nns_contains_pattern(ast, n, target_ty, target_tmpl, 16))
            || row_args.is_some_and(|a| args_contains_pattern(ast, a, target_ty, target_tmpl, 16))
        {
            return true;
        }
    }
    false
}

/// Whether dependent entry `id` belongs to an uncovered friend declaration
/// (in either a non-template class or a class template, whether or not the
/// class is redeclared).
fn is_uncovered_friend_site(
    refs: &WrittenRefs,
    ast: &Ast,
    sm: &SourceManager,
    owner: DeclId,
    id: WrittenRefId,
    uncovered_by_record: &FxHashMap<DeclId, Vec<DeclId>>,
) -> bool {
    let raw_enc = refs.get(id).enclosing;
    let is_friend_owner =
        |d: DeclId| is_uncovered_friend(ast, d) || is_uncovered_friend_target(ast, d);
    if raw_enc.is_some_and(|e| {
        is_friend_owner(e) || refs.prototype_param_owner(e).is_some_and(is_friend_owner)
    }) || is_friend_owner(owner)
    {
        return true;
    }
    let record = ast.template_info(owner).and_then(|i| i.pattern).unwrap_or(owner);
    let Some(friends) = uncovered_by_record.get(&record) else {
        return false;
    };
    let entry_pos = sm.offset_of(sm.expansion_loc(refs.get(id).range.lo));
    if friends.iter().any(|&fd| entry_matches_friend_decl(refs, ast, sm, record, fd, id, entry_pos))
    {
        return true;
    }
    // The record of the friend does not tell which sites are its head's.
    if friends.iter().any(|&fd| enclosing::friend_head_lost(ast, fd)) {
        return true;
    }
    !ast.decls.get(record).has(DeclFlags::DEPENDENT_CTX)
        && friends.iter().any(|&fd| match ast.friend_form(fd) {
            FriendFormAnswer::NotCarried => true,
            FriendFormAnswer::Row(v) => v.form().flags.contains(FriendFormFlags::EVERY_SPEC),
            FriendFormAnswer::None => false,
        })
}

/// Both absent, or both present and equivalent.
fn opt_exprs_equivalent(ast: &Ast, a: Option<ExprId>, b: Option<ExprId>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => ast.exprs_equivalent(a, b),
        _ => false,
    }
}

/// [temp.over.link]/6: equivalent template heads (the check kiln's
/// redeclaration matching makes).
fn heads_equivalent(ast: &Ast, a: TemplateParamListId, b: TemplateParamListId) -> bool {
    if a == b {
        return true;
    }
    let (la, lb) = (*ast.templates.param_list(a), *ast.templates.param_list(b));
    let pa = ast.lists.iter::<DeclId>(la.params);
    let pb = ast.lists.iter::<DeclId>(lb.params);
    if pa.len() != pb.len() || !opt_exprs_equivalent(ast, la.requires, lb.requires) {
        return false;
    }
    pa.zip(pb).all(|(x, y)| {
        let (kx, ky) = (ast.decls.get(x).kind(), ast.decls.get(y).kind());
        if kx != ky {
            return false;
        }
        let (Some(ix), Some(iy)) = (ast.template_parm(x).copied(), ast.template_parm(y).copied())
        else {
            return false;
        };
        if ix.pack != iy.pack
            || ix.ttp_kind != iy.ttp_kind
            || !opt_exprs_equivalent(ast, ix.constraint, iy.constraint)
        {
            return false;
        }
        match kx {
            DeclKind::NonTypeTemplateParm => match (ast.decls.get(x).ty(), ast.decls.get(y).ty()) {
                (Some(tx), Some(ty)) => {
                    let (ca, cb) = (ast.types.canonical(tx), ast.types.canonical(ty));
                    if ast.types.is_reference(ca) || ast.types.is_reference(cb) {
                        ca == cb
                    } else {
                        ca.without_quals() == cb.without_quals()
                    }
                }
                _ => false,
            },
            DeclKind::TemplateTemplateParm => match (ix.params, iy.params) {
                (Some(a), Some(b)) => heads_equivalent(ast, a, b),
                (a, b) => a.is_none() && b.is_none(),
            },
            _ => true,
        }
    })
}

/// Find the written constraint whose extent holds this part. If several
/// roots share an expansion site and the extent does not distinguish them,
/// the part cannot be paired.
fn constraint_root(
    refs: &WrittenRefs,
    ast: &Ast,
    sm: &SourceManager,
    decl: DeclId,
    span: RegionSpan,
) -> Option<ExprId> {
    let extent = |lo, hi| {
        let (file, lo) = sm.offset_of(sm.expansion_loc(lo))?;
        let (last_file, hi) = sm.offset_of(sm.expansion_loc(hi))?;
        (file == last_file && lo <= hi).then_some((file, lo, hi))
    };
    let entries = refs.entries.get(span.lo as usize..span.hi as usize)?;
    let position = |entry: &super::WrittenRef| sm.offset_of(sm.expansion_loc(entry.range.lo));
    let (file, start) = position(entries.first()?)?;
    let (mut lo, mut hi) = (start, start);
    for entry in &entries[1..] {
        let (entry_file, offset) = position(entry)?;
        if file != entry_file {
            return None;
        }
        lo = lo.min(offset);
        hi = hi.max(offset);
    }
    let mut matching = declared_constraints(ast, decl).filter(|&expr| {
        extent(ast.begin_loc(expr), ast.end_loc(expr))
            .is_some_and(|(root_file, start, end)| root_file == file && start <= lo && hi <= end)
            // The implicit concept-id of a type-constraint does not always
            // carry the extended location of its written argument list.
            || ast.exprs.get(expr).kind() == ExprKind::ConceptSpecializationExpr
                && sm.offset_of(sm.expansion_loc(ast.exprs.get(expr).loc())) == Some((file, lo))
    });
    let root = matching.next()?;
    matching.next().is_none().then_some(root)
}

/// The associated constraint roots a declaration writes, in declaration order.
fn declared_constraints(ast: &Ast, decl: DeclId) -> impl Iterator<Item = ExprId> + '_ {
    let head = head_of(ast, decl).map(|list| ast.templates.param_list(list));
    let constraints = head.into_iter().flat_map(|head| {
        ast.lists
            .iter::<DeclId>(head.params)
            .filter_map(|p| ast.template_parm(p)?.constraint)
            .chain(head.requires)
    });
    let concept = ast.template_info(decl).and_then(|info| info.constraint);
    let trailing = fn_of(ast, decl).and_then(|f| ast.templates.trailing_requires.get(f).copied());
    constraints.chain(concept).chain(trailing)
}

fn exception_specs_equivalent(ast: &Ast, a: ExcSpec, b: ExcSpec) -> bool {
    match (a, b) {
        (ExcSpec::NoexceptExpr { expr: a, .. }, ExcSpec::NoexceptExpr { expr: b, .. }) => {
            ast.exprs_equivalent(a, b)
        }
        (ExcSpec::Dynamic(a), ExcSpec::Dynamic(b)) => {
            let a = ast.types.type_list_types(a);
            let b = ast.types.type_list_types(b);
            a.len() == b.len()
                && a.iter().zip(b).all(|(&a, &b)| ast.types.canonical(a) == ast.types.canonical(b))
        }
        (ExcSpec::Deferred(_), _) | (_, ExcSpec::Deferred(_)) => false,
        _ => a == b,
    }
}

/// Normalized written spelling of a dependent entry for Leg 2 alignment, or
/// `None` when unavailable (callers fail closed).
fn written_dep_name(sm: &SourceManager, entry: &super::WrittenRef) -> Option<String> {
    let raw = sm.span_text(entry.range)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if entry.role == RefRole::Operator {
        let compact: String = trimmed.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        (!compact.is_empty()).then_some(compact)
    } else {
        Some(trimmed.to_owned())
    }
}

/// Leg 1 of the pairing (§18.19 "Twins"): compare the roots of the two
/// written parts with the same equivalence rules as redeclaration matching.
fn roots_equivalent(ast: &Ast, a: PatternRoot, b: PatternRoot) -> bool {
    match (a, b) {
        (PatternRoot::Type(a), PatternRoot::Type(b)) => {
            ast.types.canonical(a) == ast.types.canonical(b)
        }
        (PatternRoot::Expr(a), PatternRoot::Expr(b)) => ast.exprs_equivalent(a, b),
        (PatternRoot::Head(a), PatternRoot::Head(b)) => heads_equivalent(ast, a, b),
        (PatternRoot::Exception(a), PatternRoot::Exception(b)) => {
            exception_specs_equivalent(ast, a, b)
        }
        (PatternRoot::Contract(a), PatternRoot::Contract(b)) => {
            ast.stmts.contract_kind(a) == ast.stmts.contract_kind(b)
                && ast.exprs_equivalent(ast.stmts.contract_cond(a), ast.stmts.contract_cond(b))
        }
        (PatternRoot::Arguments(ta, a), PatternRoot::Arguments(tb, b)) => {
            let a = ast.types.canonical_args(a);
            let b = ast.types.canonical_args(b);
            ast.first(ta) == ast.first(tb) && (a == b || ast.types.args(a) == ast.types.args(b))
        }
        _ => false,
    }
}

/// Whether `d` or any declaration lexically enclosing it is a `TypeAlias`
/// pattern of a `TypeAliasTemplate`.
fn enclosed_in_alias_template_pattern(ast: &Ast, mut d: DeclId) -> bool {
    for _ in 0..32 {
        if ast.decls.get(d).kind() == DeclKind::TypeAlias
            && ast
                .described_template(d)
                .is_some_and(|t| ast.decls.get(t).kind() == DeclKind::TypeAliasTemplate)
        {
            return true;
        }
        let Some(next) = ast.decls.lexical_ctx(d).or_else(|| ast.decls.get(d).ctx()) else {
            break;
        };
        if next == d {
            break;
        }
        d = next;
    }
    false
}

/// The position of a function or `requires`-expression parameter in its
/// parameter list, tagged so function and `requires`-expression parameters
/// never align with each other.
fn param_position(ast: &Ast, p: DeclId) -> Option<(bool, usize)> {
    let f = ast.decls.get(p).ctx()?;
    if ast.decls.get(f).kind() == DeclKind::RequiresExprBody {
        return ast.decls.param(p).map(|pd| (true, usize::from(pd.index)));
    }
    let params = ast.decls.function(f)?.params;
    ast.lists.iter::<DeclId>(params).position(|q| q == p).map(|i| (false, i))
}

impl WrittenRefs {
    /// Builds the index the coverage queries read. `sm` places the entries
    /// in the files an unrecorded source covers.
    #[allow(
        clippy::too_many_lines,
        reason = "builds every per-entry and per-holder index table in one pass"
    )]
    pub fn selection_coverage_index(
        &self,
        ast: &Ast,
        sm: &SourceManager,
    ) -> SelectionCoverageIndex {
        let mut spans: Vec<PatternPart> = Vec::new();
        let mut parts = FxHashMap::default();
        let mut member_args: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
        for (decl, list) in self.subst_regions() {
            // The region of a declaration no one wrote repeats another's.
            if fn_of(ast, decl).is_some_and(|f| ast.decls.get(f).has(DeclFlags::IMPLICIT)) {
                continue;
            }
            let mut decl_parts = Self::parts_of_decl(decl, list);
            // An abbreviated template's constraint is a part to pair its
            // copies. With one declaration the evidence of its site decides.
            if !Self::redeclared(ast, decl) {
                decl_parts.retain(|p| p.span.part != RegionPart::AbbreviatedConstraint);
            }
            spans.extend_from_slice(&decl_parts);
            if !decl_parts.is_empty() {
                if decl_parts.iter().any(|p| p.span.part == RegionPart::Args)
                    && let Some(partial) = written_partial(ast, decl)
                    && partial != decl
                {
                    member_args.entry(ast.first(partial)).or_default().push(decl);
                }
                parts.insert(decl, decl_parts);
            }
        }
        for decls in member_args.values_mut() {
            decls.sort_unstable();
        }
        let mut nodes = vec![false; self.len()];
        let mut type_or_template_node = vec![false; self.len()];
        for (node, id) in self.pattern_nodes() {
            if let Some(n) = nodes.get_mut(id.index()) {
                *n = true;
            }
            if matches!(node, PatternNode::Type(..) | PatternNode::Template(..))
                && let Some(t) = type_or_template_node.get_mut(id.index())
            {
                *t = true;
            }
        }
        let image_entry = if self.image_entry_ranges().is_empty() {
            Vec::new()
        } else {
            let mut v = vec![false; self.len()];
            for &(lo, hi) in self.image_entry_ranges() {
                let hi = (hi as usize).min(v.len());
                let lo = (lo as usize).min(hi);
                v[lo..hi].fill(true);
            }
            v
        };
        let (opaque_lists, in_opaque, discarded_alias_arg) = alias::classify_arg_lists(self, ast);
        let in_requires = requires::classify_requires_entries(self, ast, sm);
        let mut spliced_pattern = vec![false; self.len()];
        for &PatternPart { span, .. } in &spans {
            if matches!(
                span.part,
                RegionPart::AliasType | RegionPart::DefaultArg | RegionPart::NttpType
            ) {
                let hi = (span.hi as usize).min(spliced_pattern.len());
                let lo = (span.lo as usize).min(hi);
                spliced_pattern[lo..hi].fill(true);
            }
        }
        let mut entry_names = vec![0u32; self.len()];
        let mut name_pool: Vec<Box<str>> = Vec::new();
        let mut name_ids: FxHashMap<String, u32> = FxHashMap::default();
        for (id, entry) in self.iter() {
            let idx = id.index();
            if entry.flags & REF_DEPENDENT == 0 && !in_opaque.get(idx).copied().unwrap_or(false) {
                continue;
            }
            if let Some(name) = written_dep_name(sm, entry) {
                let interned = *name_ids.entry(name.clone()).or_insert_with(|| {
                    name_pool.push(name.into_boxed_str());
                    name_pool.len() as u32
                });
                entry_names[idx] = interned;
            }
        }
        let (unrecorded, unrecorded_all) = self.unrecorded_entries(sm);
        let open_keys = self.open_keys(ast, &spans);
        let mut misses_at = FxHashMap::default();
        let mut misses_of = FxHashMap::default();
        let mut unit_miss = None;
        for (index, miss) in self.spec_misses().iter().enumerate() {
            let index = index as u32;
            if miss.spec == ast.tu {
                unit_miss = Some(index);
                break;
            }
            misses_at.entry(miss.at).or_insert(index);
            for owner in Self::miss_owners(ast, miss.spec) {
                misses_of.entry(owner).or_insert(index);
            }
        }
        let mut index = SelectionCoverageIndex {
            spans,
            parts,
            member_args,
            nodes,
            type_or_template_node,
            image_entry,
            opaque_lists,
            discarded_alias_arg,
            spliced_pattern,
            in_requires,
            decl_attr: vec![false; self.len()],
            member_friend: vec![false; self.len()],
            entry_names,
            name_pool,
            unclassified_holders: FxHashMap::default(),
            uncovered_holders: FxHashMap::default(),
            holder_site_misses: FxHashMap::default(),
            unrecorded,
            unrecorded_all,
            open_keys,
            misses_at,
            misses_of,
            unit_miss,
            ..SelectionCoverageIndex::default()
        };
        index.classify_spans(self, ast, self.len());
        index.constraint_roots = index
            .spans
            .iter()
            .filter(|p| p.span.part.is_constraint())
            .filter_map(|&PatternPart { decl, span, .. }| {
                Some(((decl, span.lo), constraint_root(self, ast, sm, decl, span)?))
            })
            .collect();
        index.enclosing = self.enclosing_index(ast, &index);
        index.evidence = evidence::build(self, ast, sm);
        index.instantiation = instantiation::InstantiationIndex::build(self);
        let uncovered_friends_by_record = collect_uncovered_friends(ast);
        for (id, entry) in self.iter() {
            if !index.misses_at.is_empty()
                && let Some(&miss_idx) = index.misses_at.get(&entry.range.lo)
            {
                if let Some(owner) = self.site_owner(ast, id) {
                    let entity = entity_of(self, ast, owner);
                    index
                        .holder_site_misses
                        .entry(entity)
                        .and_modify(|m| *m = (*m).min(miss_idx))
                        .or_insert(miss_idx);
                }
                if let Some(part) = self.pattern_part_of(&index, id) {
                    let entity = entity_of(self, ast, part.decl);
                    index
                        .holder_site_misses
                        .entry(entity)
                        .and_modify(|m| *m = (*m).min(miss_idx))
                        .or_insert(miss_idx);
                }
            }
            if entry.flags & REF_DEPENDENT == 0 {
                continue;
            }
            // No substitution reads a repeated class head, so its sites say
            // nothing about the selections of the declaration.
            let part = self.pattern_part_of(&index, id);
            if part.is_some_and(|p| p.span.part.is_enclosing()) {
                continue;
            }
            if !index.spliced_pattern[id.index()]
                && entry.enclosing.is_some_and(|enc| enclosed_in_alias_template_pattern(ast, enc))
            {
                index.spliced_pattern[id.index()] = true;
            }
            let Some(owner) = self.site_owner(ast, id) else { continue };
            let entity = entity_of(self, ast, owner);
            if is_uncovered_friend_site(self, ast, sm, owner, id, &uncovered_friends_by_record) {
                index.member_friend[id.index()] = true;
            }
            let lacks_part = Self::redeclared(ast, owner)
                && part.is_none_or(|p| !self.part_covers_owner(ast, p, owner));
            if lacks_part
                && !index.member_friend[id.index()]
                && is_decl_attr_site(self, ast, sm, owner, id)
            {
                index.decl_attr[id.index()] = true;
            }
            if index.member_friend[id.index()] {
                index.uncovered_holders.entry(entity).or_insert(Uncovered::FriendTemplateDecl);
            } else if !index.nodes[id.index()] {
                index.uncovered_holders.entry(entity).or_insert(Uncovered::NoPatternNode);
            } else if index.is_image_type_site(self, id) {
                index.uncovered_holders.entry(entity).or_insert(Uncovered::ModuleImagePattern);
            } else if index.decl_attr[id.index()] {
                index.uncovered_holders.entry(entity).or_insert(Uncovered::DeclAttribute);
            } else if index.discarded_alias_arg[id.index()] {
                index.uncovered_holders.entry(entity).or_insert(Uncovered::DiscardedAliasArg);
            } else if index.spliced_pattern[id.index()] {
                index.uncovered_holders.entry(entity).or_insert(Uncovered::SplicedPattern);
            } else if entry.extra_flags & REF_FOLDED_OPERAND != 0 {
                index.uncovered_holders.entry(entity).or_insert(Uncovered::FoldedOperand);
            } else if self.is_uncovered_requires_site(ast, &index, id, part.as_ref()) {
                index.uncovered_holders.entry(entity).or_insert(Uncovered::RequiresExpr);
            } else if let Some(kind) = self.holder_evidence_gap(ast, &index, owner, id, part) {
                index.uncovered_holders.entry(entity).or_insert(kind);
            }
            if lacks_part && !index.member_friend[id.index()] && !index.decl_attr[id.index()] {
                index.unclassified_holders.entry(entity).or_insert(owner);
            }
        }
        index
    }

    /// Per entry whether an unrecorded source covers it (its spelling or
    /// expansion is in a file of a keys-off or recording-off prefix or
    /// module), and whether one covers every entry.
    fn unrecorded_entries(&self, sm: &SourceManager) -> (Vec<bool>, bool) {
        if self.unrecorded().is_empty() {
            return (Vec::new(), false);
        }
        let mut below = 0u32;
        let mut files: FxHashSet<FileId> = FxHashSet::default();
        for u in self.unrecorded() {
            match u {
                Unrecorded::Prefix { files: n } | Unrecorded::PrefixKeys { files: n } => {
                    below = below.max(*n);
                }
                Unrecorded::Module { files: f, .. } | Unrecorded::ModuleKeys { files: f, .. } => {
                    files.extend(f.iter().copied());
                }
                Unrecorded::ModuleKeysLeftOut { .. } => return (Vec::new(), true),
            }
        }
        let covered = |loc: Loc| {
            sm.offset_of(loc).is_some_and(|(f, _)| (f.index() as u32) < below || files.contains(&f))
        };
        let out = self
            .iter()
            .map(|(_, e)| {
                let lo = e.range.lo;
                covered(sm.spelling_loc(lo)) || covered(sm.expansion_loc(lo))
            })
            .collect();
        (out, false)
    }

    /// The non-empty spans of `decl` with each one's ordinal.
    fn parts_of_decl(decl: DeclId, list: &[RegionSpan]) -> Vec<PatternPart> {
        let mut spans: Vec<RegionSpan> = list.iter().copied().filter(|s| s.lo < s.hi).collect();
        spans.sort_unstable_by_key(|s| (s.part, s.index, s.lo, s.hi));
        spans.dedup();
        let mut out: Vec<PatternPart> = Vec::with_capacity(spans.len());
        for span in spans {
            let ordinal = match out.last() {
                Some(p) if p.span.part == span.part && p.span.index == span.index => p.ordinal + 1,
                _ => 0,
            };
            out.push(PatternPart { decl, span, ordinal });
        }
        out
    }

    /// The innermost recorded part that holds entry `id`; `None` when no
    /// span holds it or the innermost span is shared by two entities.
    pub fn pattern_part_of(
        &self,
        ix: &SelectionCoverageIndex,
        id: WrittenRefId,
    ) -> Option<PatternPart> {
        let n = (*ix.innermost.get(id.index())? as usize).checked_sub(1)?;
        if ix.shared[n] {
            return None;
        }
        ix.spans.get(n).copied()
    }

    /// The committed keys without a closed account, under the declaration
    /// whose region they answer for. The region of a declaration that no one
    /// wrote (an implicit guide) repeats the `Constraint` spans of others and
    /// is no part of `parts`: its keys are open for the declarations that
    /// wrote those spans.
    fn open_keys(
        &self,
        ast: &Ast,
        parts: &[PatternPart],
    ) -> FxHashMap<DeclId, Vec<(SubstKind, SubstKeyId)>> {
        let mut open: FxHashMap<DeclId, Vec<(SubstKind, SubstKeyId)>> = FxHashMap::default();
        let mut writers: Option<FxHashMap<(u32, u32), Vec<DeclId>>> = None;
        for (key, k) in self.subst_keys() {
            if self.subst_rows_accounted(key) {
                continue;
            }
            let decl = self.subst_region_decl(ast, key);
            open.entry(decl).or_default().push((k.kind, key));
            // Only the region of an implicit guide repeats spans, and it has
            // `Constraint` spans alone: a key of another kind would find no
            // other writer. The test saves the search.
            if k.kind != SubstKind::Satisfaction {
                continue;
            }
            let writers = writers.get_or_insert_with(|| {
                let mut of: FxHashMap<(u32, u32), Vec<DeclId>> = FxHashMap::default();
                for p in parts.iter().filter(|p| p.span.part == RegionPart::Constraint) {
                    of.entry((p.span.lo, p.span.hi)).or_default().push(p.decl);
                }
                of
            });
            let repeated = self
                .subst_region_spans(decl)
                .iter()
                // `writers` has the spans of no other part.
                .filter(|s| s.part == RegionPart::Constraint)
                .filter_map(|s| writers.get(&(s.lo, s.hi)))
                .flatten()
                // Filed above. A second time would change no answer: a site
                // names the first key it finds.
                .filter(|&&writer| writer != decl);
            for &writer in repeated {
                open.entry(writer).or_default().push((k.kind, key));
            }
        }
        open
    }

    /// The AST root of a twin part. An unestablished root leaves its group
    /// open. Unique parts do not need a root to form a group of one.
    pub fn pattern_part_root(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        part: &PatternPart,
    ) -> Option<PatternRoot> {
        let decl = part.decl;
        let index = usize::from(part.span.index);
        let param = || head_parameter(ast, decl, index);
        let declared_type = |d| ast.decls.written_decl_type(d).or_else(|| ast.decls.get(d).ty());
        let prototype = || {
            let ty = declared_type(fn_of(ast, decl)?)?;
            ast.types.proto_of(ty.ty()).or_else(|| ast.types.proto(ty))
        };
        Some(match part.span.part {
            RegionPart::Constraint | RegionPart::AbbreviatedConstraint => {
                PatternRoot::Expr(*ix.constraint_roots.get(&(decl, part.span.lo))?)
            }
            RegionPart::NttpType => PatternRoot::Type(declared_type(param()?)?),
            RegionPart::TtpParams => PatternRoot::Head(ast.template_parm(param()?)?.params?),
            RegionPart::AliasType => {
                let alias = ast.template_info(decl)?.pattern?;
                PatternRoot::Type(ast.decls.typedef(alias)?.underlying)
            }
            RegionPart::ReturnType => PatternRoot::Type(prototype()?.ret()),
            RegionPart::ParamType => {
                let f = fn_of(ast, decl)?;
                let ty = ast
                    .decls
                    .function(f)
                    .and_then(|fd| ast.lists.iter::<DeclId>(fd.params).nth(index))
                    .and_then(|p| {
                        ast.decls
                            .param(p)
                            .and_then(|pd| pd.original_ty)
                            .or_else(|| declared_type(p))
                    })
                    .or_else(|| {
                        prototype().and_then(|p| ast.types.params(p).get(index).copied())
                    })?;
                PatternRoot::Type(ty)
            }
            RegionPart::Noexcept => {
                let spec = ast.types.exc_spec(prototype()?);
                if spec == ExcSpec::None || matches!(spec, ExcSpec::Deferred(_)) {
                    return None;
                }
                PatternRoot::Exception(spec)
            }
            RegionPart::DeclType => PatternRoot::Type(declared_type(decl)?),
            RegionPart::EnumBase => PatternRoot::Type(ast.decls.enumeration(decl)?.int_type?),
            RegionPart::Contract => {
                let list = *ast.decls.cold.contracts.get(fn_of(ast, decl)?)?;
                PatternRoot::Contract(ast.lists.iter::<StmtId>(list).nth(index)?)
            }
            RegionPart::Args => {
                if let Some((_, partial)) = ast.partial_spec_info(decl) {
                    PatternRoot::Arguments(partial.template, partial.args)
                } else {
                    let (_, partial) = ast.partial_spec_info(written_partial(ast, decl)?)?;
                    let args = member_partial_qualifier_args(ast, decl, partial.template)?;
                    PatternRoot::Arguments(partial.template, args)
                }
            }
            _ => return None,
        })
    }

    /// The declaration that owns entry `id`: its `enclosing`, lifted from a
    /// function, function-prototype, or template parameter to what declares it.
    fn site_owner(&self, ast: &Ast, id: WrittenRefId) -> Option<DeclId> {
        Some(lift_parm(self, ast, self.get(id).enclosing?))
    }

    /// The befriended declaration of a `Friend` wrapper (`FriendTarget::Decl`),
    /// if `owner` is a `DeclKind::Friend`: written entries in a friend
    /// function's declarator and trailing `requires`-clause are claimed by the
    /// `Friend` wrapper while its region spans live on the befriended function
    /// or template.
    fn friend_target_owner(ast: &Ast, owner: DeclId) -> Option<DeclId> {
        if ast.decls.get(owner).kind() == DeclKind::Friend
            && let FriendTarget::Decl(target) = ast.decls.friend_target(owner)
        {
            return Some(target);
        }
        None
    }

    /// A template default is recorded on its writing parameter, while
    /// its reference entries belong to the declaration taking the head; a
    /// `Friend` wrapper claims entries whose region spans live on its
    /// befriended declaration.
    fn part_covers_owner(&self, ast: &Ast, part: PatternPart, owner: DeclId) -> bool {
        let target = Self::friend_target_owner(ast, owner);
        entity_of(self, ast, part.decl) == entity_of(self, ast, owner)
            || target.is_some_and(|t| entity_of(self, ast, part.decl) == entity_of(self, ast, t))
            || (part.span.part == RegionPart::DefaultArg
                && head_of(ast, target.unwrap_or(owner)).is_some_and(|head| {
                    let params = ast.templates.param_list(head).params;
                    ast.lists.iter::<DeclId>(params).any(|param| param == part.decl)
                }))
    }

    /// The declarations of `d`'s entity that write parts: its
    /// redeclarations without the explicit-instantiation directives.
    fn writing_decls(ast: &Ast, d: DeclId) -> impl Iterator<Item = DeclId> + '_ {
        ast.redecls_of(d).filter(move |&r| !ast.decls.get(r).misc().expl_inst_directive())
    }

    /// Whether `d`'s entity has more than one written declaration.
    fn redeclared(ast: &Ast, d: DeclId) -> bool {
        let d = ast.described_template(d).unwrap_or(d);
        Self::writing_decls(ast, d).nth(1).is_some()
    }

    /// Leg 2 of the pairing (§18.19 "Twins"): whether the entries of `a`
    /// and `b` align by offset. `Err` names the first twin whose
    /// definition-time found set differs.
    fn parts_align(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        a: RegionSpan,
        b: RegionSpan,
    ) -> Result<bool, WrittenRefId> {
        if a.hi - a.lo != b.hi - b.lo {
            return Ok(false);
        }
        for off in 0..(a.hi - a.lo) {
            let (ia, ib) = ((a.lo + off) as usize, (b.lo + off) as usize);
            let (ea, eb) = (&self.entries[ia], &self.entries[ib]);
            if ea.role != eb.role
                || ea.flags != eb.flags
                || (ea.extra_flags ^ eb.extra_flags) & !REF_FOLDED_OPERAND != 0
                || ea.how != eb.how
                || ix.in_requires.get(ia).copied().unwrap_or(false)
                    != ix.in_requires.get(ib).copied().unwrap_or(false)
            {
                return Ok(false);
            }
            let same_link = match (ea.qualifier.link(), eb.qualifier.link()) {
                (QualLink::Entry(x), QualLink::Entry(y)) => {
                    let (x, y) = (x.index() as u32, y.index() as u32);
                    if a.lo <= x && x < a.hi {
                        b.lo <= y && y < b.hi && x - a.lo == y - b.lo
                    } else {
                        x == y
                    }
                }
                (x, y) => x == y,
            };
            if !same_link {
                return Ok(false);
            }
            if ea.flags & REF_DEPENDENT != 0 {
                let (na, nb) = (
                    ix.entry_names.get(ia).copied().unwrap_or(0),
                    ix.entry_names.get(ib).copied().unwrap_or(0),
                );
                if na == 0 || na != nb {
                    return Ok(false);
                }
                let (fa, fb) = (
                    self.found_set_id(WrittenRefId::from_index(ia)),
                    self.found_set_id(WrittenRefId::from_index(ib)),
                );
                if fa != fb {
                    return Err(WrittenRefId::from_index(ib));
                }
                continue;
            }
            let same_entity = match (ea.entity, eb.entity) {
                (None, None) => true,
                (Some(x), Some(y)) => {
                    let (kx, ky) = (ast.decls.get(x).kind(), ast.decls.get(y).kind());
                    match (ast.template_parm(x), ast.template_parm(y)) {
                        (Some(px), Some(py)) => {
                            kx == ky
                                && px.depth == py.depth
                                && px.index == py.index
                                && px.pack == py.pack
                        }
                        (None, None) if kx == DeclKind::ParmVar && ky == DeclKind::ParmVar => {
                            param_position(ast, x).is_some()
                                && param_position(ast, x) == param_position(ast, y)
                        }
                        (None, None) => ast.first(x) == ast.first(y),
                        _ => false,
                    }
                }
                _ => false,
            };
            if !same_entity {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The parts paired with `part`, or the declaration that leaves the
    /// group open and why: those of the other declarations of its entity,
    /// and between a class's head and its copies in out-of-class
    /// declarations as [`enclosing`] says.
    fn twin_parts(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        part: &PatternPart,
    ) -> Result<Vec<PatternPart>, (DeclId, OpenWhy)> {
        if part.span.part.is_enclosing() {
            let base = ix.enclosing.base_of(ast, part)?;
            let mut out = vec![base];
            out.extend(self.entity_twin_parts(ast, ix, &base)?);
            return Ok(out);
        }
        let mut out = self.entity_twin_parts(ast, ix, part)?;
        out.extend_from_slice(ix.enclosing.copies_of(ast, ix, part)?);
        Ok(out)
    }

    /// [`Self::twin_parts`] among the declarations of `part`'s entity.
    fn entity_twin_parts(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        part: &PatternPart,
    ) -> Result<Vec<PatternPart>, (DeclId, OpenWhy)> {
        let mut out = Vec::new();
        if unique_part(part.span.part) {
            return Ok(out);
        }
        let partial =
            (part.span.part == RegionPart::Args).then(|| written_partial(ast, part.decl)).flatten();
        let owner = partial.unwrap_or(part.decl);
        if let Some(open) = ix.enclosing.member_open(ast, owner) {
            return Err(open);
        }
        let members = partial.and_then(|d| ix.member_args.get(&ast.first(d)));
        for other in Self::writing_decls(ast, owner).chain(members.into_iter().flatten().copied()) {
            if other == part.decl {
                continue;
            }
            if !self.has_subst_region(other) {
                return Err((other, OpenWhy::NoRegion));
            }
            let twin = ix.parts_of(other).iter().copied().find(|p| {
                p.span.part == part.span.part
                    && p.span.index == part.span.index
                    && p.ordinal == part.ordinal
            });
            // A declaration that does not write the part has no copy of the
            // site.
            let Some(twin) = twin else {
                let other_part = PatternPart { decl: other, ..*part };
                let writes_part = match part.span.part {
                    RegionPart::Constraint | RegionPart::AbbreviatedConstraint => {
                        declared_constraints(ast, other).next().is_some()
                    }
                    _ => self.pattern_part_root(ast, ix, &other_part).is_some(),
                };
                if writes_part {
                    return Err((other, OpenWhy::Shape));
                }
                continue;
            };
            let roots =
                self.pattern_part_root(ast, ix, part).zip(self.pattern_part_root(ast, ix, &twin));
            if !roots.is_some_and(|(root, other)| roots_equivalent(ast, root, other))
                || !alias::opaque_lists_match(self, ix, part.span, twin.span)
            {
                return Err((other, OpenWhy::NotEquivalent));
            }
            match self.parts_align(ast, ix, part.span, twin.span) {
                Ok(true) => out.push(twin),
                Ok(false) => return Err((other, OpenWhy::Shape)),
                Err(at) => return Err((other, OpenWhy::Found { at })),
            }
        }
        Ok(out)
    }

    /// The group of pattern site `id`: its part and its twins in the other
    /// declarations of its entity, or the gap that leaves it unknown
    /// (`NotPattern`, `KeysOff`, `UnclassifiedPosition`, `OpenGroup`).
    pub fn selection_group(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        id: WrittenRefId,
    ) -> Result<SelectionGroup, CoverageGap> {
        if id.index() >= self.len() || self.get(id).flags & REF_DEPENDENT == 0 {
            return Err(CoverageGap::NotPattern);
        }
        if !self.subst_keys_on() {
            return Err(CoverageGap::KeysOff);
        }
        let owner = self.site_owner(ast, id);
        let redeclared = owner.is_none_or(|o| Self::redeclared(ast, o));
        let unclassified = CoverageGap::UnclassifiedPosition { owner: owner.unwrap_or(ast.tu) };
        let Some(part) = self.pattern_part_of(ix, id) else {
            if redeclared {
                return Err(unclassified);
            }
            if let Some(open) = self.member_repeated(ast, ix, owner, None) {
                return Err(open);
            }
            return Ok(SelectionGroup { part: None, parts: Vec::new(), twins: Vec::new() });
        };
        // A span of another entity (an enclosing declaration's) does not
        // classify a site of a redeclared owner.
        if redeclared && owner.is_none_or(|o| !self.part_covers_owner(ast, part, o)) {
            return Err(unclassified);
        }
        if let Some(open) = self.member_repeated(ast, ix, owner, Some(&part)) {
            return Err(open);
        }
        let parts = self
            .twin_parts(ast, ix, &part)
            .map_err(|(decl, why)| CoverageGap::OpenGroup { decl, why })?;
        let off = id.index() as u32 - part.span.lo;
        let twins =
            parts.iter().map(|p| WrittenRefId::from_index((p.span.lo + off) as usize)).collect();
        Ok(SelectionGroup { part: Some(part), parts, twins })
    }

    /// The declaration of a member that repeats a site of `owner` in `part`
    /// without a pair ([`EnclosingIndex::member_open`]). It does not repeat
    /// what one declaration alone writes, so the part must be such a one of
    /// `owner` itself: a site without a part, or in the member-specification
    /// around the member, can be in the repeated declaration. The head of the
    /// member's class and a partial specialization's arguments are the
    /// class's, which answers for them.
    fn member_repeated(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        owner: Option<DeclId>,
        part: Option<&PatternPart>,
    ) -> Option<CoverageGap> {
        let owner = owner?;
        let (decl, why) = ix.enclosing.member_open(ast, owner)?;
        let own = |p: &PatternPart| match p.span.part {
            RegionPart::Args => ast.partial_spec_info(p.decl).is_none(),
            part if part.is_enclosing() => true,
            part => unique_part(part) && self.part_covers_owner(ast, *p, owner),
        };
        (!part.is_some_and(own)).then_some(CoverageGap::OpenGroup { decl, why })
    }

    /// The written declarations a miss owned by `spec` can belong to, as
    /// first declarations.
    fn miss_owners(ast: &Ast, spec: DeclId) -> Vec<DeclId> {
        let mut out = vec![ast.first(spec)];
        let written = Self::subst_written_decl(ast, spec);
        out.push(ast.first(written));
        for d in [spec, written] {
            if let Some((_, info)) = ast.spec_info(d) {
                out.push(ast.first(info.template));
                out.push(ast.first(Self::subst_written_decl(ast, info.from)));
            }
            if let Some(t) = ast.described_template(d) {
                out.push(ast.first(t));
            }
        }
        out
    }

    /// Whether dependent entry `id` lies inside a `requires`-expression outside
    /// a covering `Constraint` part of its own entity (§18.19, WP-5252): failed
    /// lookups there settle the requirement to `false` without recording a
    /// specialization row, a satisfaction key, or a miss.
    fn is_uncovered_requires_site(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        id: WrittenRefId,
        part: Option<&PatternPart>,
    ) -> bool {
        if !ix.in_requires.get(id.index()).copied().unwrap_or(false) {
            return false;
        }
        !part.is_some_and(|p| {
            p.span.part == RegionPart::Constraint
                && self
                    .site_owner(ast, id)
                    .is_some_and(|owner| self.part_covers_owner(ast, *p, owner))
        })
    }

    /// Evaluates the substitution-evidence gap for `id` during index build,
    /// using the full twin group when `owner` is redeclared so an unread twin
    /// never poisons `uncovered_holders`.
    fn holder_evidence_gap(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        owner: DeclId,
        id: WrittenRefId,
        part: Option<PatternPart>,
    ) -> Option<Uncovered> {
        if !Self::redeclared(ast, owner) {
            let group_parts: Vec<&PatternPart> = part.iter().collect();
            return evidence::gap(self, ast, &ix.evidence, &[id], &group_parts, id, part.as_ref());
        }
        let Ok(g) = self.selection_group(ast, ix, id) else {
            return None;
        };
        let (members, group_parts) = g.substituted(id);
        evidence::gap(self, ast, &ix.evidence, &members, &group_parts, id, g.part.as_ref())
    }

    /// The not-covered kind of site `id` (§18.9.1, §18.19), if it is one.
    fn uncovered_kind(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        (members, group_parts): (&[WrittenRefId], &[&PatternPart]),
        id: WrittenRefId,
        part: Option<&PatternPart>,
        check_clauses: bool,
    ) -> Option<Uncovered> {
        if ix.member_friend.get(id.index()).copied().unwrap_or(false) {
            return Some(Uncovered::FriendTemplateDecl);
        }
        if !ix.nodes.get(id.index()).copied().unwrap_or(false) {
            return Some(Uncovered::NoPatternNode);
        }
        if ix.is_image_type_site(self, id) {
            return Some(Uncovered::ModuleImagePattern);
        }
        if ix.decl_attr.get(id.index()).copied().unwrap_or(false) {
            return Some(Uncovered::DeclAttribute);
        }
        if let Some(kind) = self
            .site_owner(ast, id)
            .into_iter()
            .chain(part.map(|p| p.decl))
            .find_map(|owner| Self::uncovered_decl(ast, owner))
        {
            return Some(kind);
        }
        if check_clauses {
            if ix.discarded_alias_arg.get(id.index()).copied().unwrap_or(false) {
                return Some(Uncovered::DiscardedAliasArg);
            }
            if ix.spliced_pattern.get(id.index()).copied().unwrap_or(false) {
                return Some(Uncovered::SplicedPattern);
            }
            if self.get(id).extra_flags & REF_FOLDED_OPERAND != 0 {
                return Some(Uncovered::FoldedOperand);
            }
            if self.is_uncovered_requires_site(ast, ix, id, part) {
                return Some(Uncovered::RequiresExpr);
            }
            if let Some(kind) =
                evidence::gap(self, ast, &ix.evidence, members, group_parts, id, part)
            {
                return Some(kind);
            }
        }
        None
    }

    /// Whether every resolution made at pattern site `id` by a substitution
    /// of this unit, a carried prefix or an image is a row of a member of
    /// its group (spec/ast.md §18.19).
    pub fn selection_coverage(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        id: WrittenRefId,
    ) -> SelectionCoverage {
        let incomplete = SelectionCoverage::Incomplete;
        if id.index() >= self.len() || self.get(id).flags & REF_DEPENDENT == 0 {
            return incomplete(CoverageGap::NotPattern);
        }
        if !self.subst_keys_on() {
            return incomplete(CoverageGap::KeysOff);
        }
        if self.unit_errors() {
            return incomplete(CoverageGap::UnitErrors);
        }
        let group = self.selection_group(ast, ix, id);
        let members: Vec<WrittenRefId> = match &group {
            Ok(g) => std::iter::once(id).chain(g.twins.iter().copied()).collect(),
            Err(_) => vec![id],
        };
        if ix.unrecorded_all
            || members.iter().any(|m| ix.unrecorded.get(m.index()).copied().unwrap_or(false))
        {
            return incomplete(CoverageGap::Unrecorded);
        }
        if self.suspended_instantiations() != 0 {
            return incomplete(CoverageGap::SuspendedInstantiation);
        }
        let group = match group {
            Ok(g) => g,
            Err(CoverageGap::UnclassifiedPosition { .. }) => {
                if let Some(kind) = self.uncovered_kind(ast, ix, (&[id], &[]), id, None, true) {
                    return incomplete(CoverageGap::Uncovered { kind });
                }
                return incomplete(CoverageGap::UnclassifiedPosition {
                    owner: self.site_owner(ast, id).unwrap_or(ast.tu),
                });
            }
            // The site of an unbound friend itself keeps its own answer.
            Err(CoverageGap::OpenGroup { decl, .. })
                if ix.enclosing.unit_open_by(decl)
                    && ix.member_friend.get(id.index()).copied().unwrap_or(false) =>
            {
                return incomplete(CoverageGap::Uncovered { kind: Uncovered::FriendTemplateDecl });
            }
            Err(gap) => return incomplete(gap),
        };
        // The rows of the group are those of the members a substitution
        // reads; a repeated class head only has to be recorded and paired.
        let (reached, parts) = group.substituted(id);
        for (n, &m) in reached.iter().enumerate() {
            let part = parts.get(n).copied();
            if let Some(kind) = self.uncovered_kind(ast, ix, (&reached, &parts), m, part, true) {
                return incomplete(CoverageGap::Uncovered { kind });
            }
        }
        let mut owners: Vec<DeclId> = Vec::new();
        for &m in &reached {
            if let Some(o) = self.site_owner(ast, m) {
                owners.push(ast.first(o));
                if let Some(t) = ast.described_template(o) {
                    owners.push(ast.first(t));
                }
            }
        }
        for p in &parts {
            owners.push(ast.first(p.decl));
        }
        let sites = members.iter().map(|&entry| self.get(entry).range.lo);
        if let Some(index) = ix.applicable_miss(&owners, sites, None) {
            return incomplete(CoverageGap::Miss { index });
        }
        for p in &parts {
            let mut open = ix.open_keys.get(&p.decl).into_iter().flatten();
            // The keys that substitute an abbreviated template's constraint
            // are the ones a `Constraint` belongs to. Its satisfaction keys
            // never have an account.
            let kept =
                if p.span.part.is_constraint() { RegionPart::Constraint } else { p.span.part };
            if let Some(&(_, key)) = open.find(|(k, _)| kept.belongs_to(*k)) {
                return incomplete(CoverageGap::KeyAccount { key });
            }
            // Conversion and default substitution are keyed on the writing
            // parameter even when the template's span classifies the site.
            let kind = match p.span.part {
                RegionPart::NttpType
                | RegionPart::Constraint
                | RegionPart::AbbreviatedConstraint => SubstKind::NttpType,
                RegionPart::DefaultArg => SubstKind::DefaultArg,
                _ => continue,
            };
            if let Some(param) = head_parameter(ast, p.decl, usize::from(p.span.index))
                && self
                    .subst_region_spans(param)
                    .iter()
                    .any(|s| s.part.belongs_to(kind) && (s.lo, s.hi) == (p.span.lo, p.span.hi))
                && let Some(&(_, key)) =
                    ix.open_keys.get(&param).into_iter().flatten().find(|(k, _)| *k == kind)
            {
                return incomplete(CoverageGap::KeyAccount { key });
            }
        }
        SelectionCoverage::Complete
    }

    /// The selection coverage of the token-less selections (§18.15) whose
    /// holder is a declaration or specialization of `d`'s entity: complete
    /// when every part of every declaration of the entity is in a closed
    /// group and no gap applies to the entity (spec/ast.md §18.19).
    pub fn holder_coverage(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
        d: DeclId,
    ) -> SelectionCoverage {
        let incomplete = SelectionCoverage::Incomplete;
        if !self.subst_keys_on() {
            return incomplete(CoverageGap::KeysOff);
        }
        if self.unit_errors() {
            return incomplete(CoverageGap::UnitErrors);
        }
        if !self.unrecorded().is_empty() {
            return incomplete(CoverageGap::Unrecorded);
        }
        if self.suspended_instantiations() != 0 {
            return incomplete(CoverageGap::SuspendedInstantiation);
        }
        let lifted_d = lift_parm(self, ast, d);
        let mut written = Self::subst_written_decl(ast, lifted_d);
        if let Some((_, info)) = ast.spec_info(written) {
            written = Self::subst_written_decl(ast, info.template);
        }
        written = lift_parm(self, ast, written);
        let entity = ast.described_template(written).unwrap_or(written);
        let identity = ast.first(entity);
        if let Some(&owner) = ix.unclassified_holders.get(&identity) {
            return incomplete(CoverageGap::UnclassifiedPosition { owner });
        }
        let decls: Vec<DeclId> = Self::writing_decls(ast, entity).collect();
        // The declarations whose spans hold the entity's parts: the
        // template's, and its patterns' (`Body`, `ConstexprBody`, `VarInit`,
        // `DeclType` are the pattern's own).
        let mut holders = decls.clone();
        for &r in &decls {
            if let Some(p) = ast.template_info(r).and_then(|i| i.pattern) {
                holders.push(p);
            }
        }
        if decls.len() > 1 {
            for &r in &decls {
                if !self.has_subst_region(r) {
                    return incomplete(CoverageGap::OpenGroup { decl: r, why: OpenWhy::NoRegion });
                }
            }
            for &r in &holders {
                for part in ix.parts_of(r) {
                    if let Err((decl, why)) = self.twin_parts(ast, ix, part) {
                        return incomplete(CoverageGap::OpenGroup { decl, why });
                    }
                }
            }
        }
        if let Some(&kind) = ix.uncovered_holders.get(&identity) {
            return incomplete(CoverageGap::Uncovered { kind });
        }
        for &r in &holders {
            if let Some(kind) = Self::uncovered_decl(ast, r) {
                return incomplete(CoverageGap::Uncovered { kind });
            }
        }
        let owners = [ast.first(entity), ast.first(written), ast.first(d), ast.first(lifted_d)];
        let part_sites = holders
            .iter()
            .flat_map(|&r| ix.parts_of(r))
            .flat_map(|p| self.slice(p.span.lo as usize..p.span.hi as usize))
            .map(|e| e.range.lo);
        let extra_miss = ix.holder_site_misses.get(&identity).copied();
        if let Some(index) = ix.applicable_miss(&owners, part_sites, extra_miss) {
            return incomplete(CoverageGap::Miss { index });
        }
        let params = decls
            .iter()
            .filter_map(|&r| head_of(ast, r))
            .flat_map(|head| ast.lists.iter::<DeclId>(ast.templates.param_list(head).params));
        for r in holders.into_iter().chain(params) {
            if let Some(&(_, key)) = ix.open_keys.get(&r).and_then(|v| v.first()) {
                return incomplete(CoverageGap::KeyAccount { key });
            }
        }
        SelectionCoverage::Complete
    }

    /// Whether a written declaration belongs to an uncovered entity kind.
    fn uncovered_decl(ast: &Ast, decl: DeclId) -> Option<Uncovered> {
        if is_uncovered_friend(ast, decl) || is_uncovered_friend_target(ast, decl) {
            return Some(Uncovered::FriendTemplateDecl);
        }
        let t = ast.described_template(decl).unwrap_or(decl);
        let pattern = ast.template_info(t).and_then(|i| i.pattern).unwrap_or(t);
        let pd = ast.decls.get(pattern);
        match ast.decls.get(t).kind() {
            DeclKind::VarTemplate
                if pd.ctx().is_some_and(|c| ast.decls.get(c).kind() == DeclKind::CXXRecord)
                    && Self::redeclared(ast, t) =>
            {
                Some(Uncovered::MemberVarTemplate)
            }
            _ => None,
        }
    }

    /// Checks that covered sites of redeclared entities are classified and
    /// that one declaration's regions do not overlap without nesting.
    pub fn selection_partition_faults(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
    ) -> Vec<(Loc, &'static str)> {
        let mut faults = Vec::new();
        if self.unit_errors() || ix.unrecorded_all {
            return faults;
        }
        for parts in ix.parts.values() {
            let mut spans: Vec<_> = parts.iter().map(|p| p.span).collect();
            spans.sort_unstable_by_key(|s| (s.lo, std::cmp::Reverse(s.hi)));
            let mut ends = Vec::new();
            for span in spans {
                while ends.last().is_some_and(|&end| end <= span.lo) {
                    ends.pop();
                }
                if ends.last().is_some_and(|&end| end < span.hi) {
                    let at = self.entries[span.lo as usize].range.lo;
                    faults.push((at, "selection coverage parts overlap without nesting"));
                }
                ends.push(span.hi);
            }
        }
        if ix.unrecorded.is_empty() && ix.image_entry.is_empty() {
            faults.extend(
                ix.enclosing
                    .unrecorded()
                    .iter()
                    .map(|&d| (ast.decls.get(d).loc(), "a repeated class head lacks a part")),
            );
        }
        for (id, entry) in self.iter() {
            if entry.flags & REF_DEPENDENT == 0
                || ix.unrecorded.get(id.index()).copied().unwrap_or(false)
            {
                continue;
            }
            let Some(owner) = self.site_owner(ast, id) else { continue };
            // The sites of a member variable template are not covered, but
            // each of them lies in a part.
            if !Self::redeclared(ast, owner)
                || self
                    .uncovered_kind(ast, ix, (&[id], &[]), id, None, false)
                    .is_some_and(|kind| kind != Uncovered::MemberVarTemplate)
            {
                continue;
            }
            let classified =
                match ix.innermost.get(id.index()).and_then(|&n| (n as usize).checked_sub(1)) {
                    Some(n) if ix.shared[n] => {
                        let s = ix.spans[n].span;
                        ix.spans.iter().any(|&p| {
                            p.span.lo == s.lo
                                && p.span.hi == s.hi
                                && self.part_covers_owner(ast, p, owner)
                        })
                    }
                    Some(n) => self.part_covers_owner(ast, ix.spans[n], owner),
                    None => false,
                };
            if !classified {
                faults.push((entry.range.lo, "dependent site of a redeclared entity lacks a part"));
            }
        }
        faults
    }

    /// Post-TU cross-check (`KILN_VERIFY_WRITTEN_REFS=1`): verifies that every
    /// concrete class, function, and variable specialization in `ast.decls`
    /// that instantiates a pattern is present in the substitution-evidence
    /// index (or marked fail-closed).
    pub fn selection_evidence_faults(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
    ) -> Vec<(Loc, &'static str)> {
        if self.unit_errors() || ix.unrecorded_all {
            return Vec::new();
        }
        evidence::verify_enumeration(self, ast, &ix.evidence)
    }

    /// The answers for every dependent entry, counted by class
    /// (`complete`, `complete-twins` for those with a twin, and each gap's
    /// [`CoverageGap::class`]), in name order: the self-check a corpus run
    /// compares with a baseline (spec/ast.md §18.19).
    pub fn coverage_census(
        &self,
        ast: &Ast,
        ix: &SelectionCoverageIndex,
    ) -> Vec<(&'static str, usize)> {
        let mut counts: std::collections::BTreeMap<&'static str, usize> =
            std::collections::BTreeMap::new();
        for (id, e) in self.iter() {
            if e.flags & REF_DEPENDENT == 0 {
                continue;
            }
            let class = match self.selection_coverage(ast, ix, id) {
                SelectionCoverage::Complete => {
                    let twins =
                        self.selection_group(ast, ix, id).is_ok_and(|g| !g.twins.is_empty());
                    if twins { "complete-twins" } else { "complete" }
                }
                SelectionCoverage::Incomplete(gap) => gap.class(),
            };
            *counts.entry(class).or_default() += 1;
        }
        counts.into_iter().collect()
    }

    /// One line per dependent entry: its coverage, its part, its twins and
    /// the number of rows of the group; then the census.
    pub fn dump_selection_coverage(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        main: Option<FileId>,
    ) -> String {
        let pos = |id: WrittenRefId| {
            let (f, lc) = dump_position(sm, main, self.get(id).range.lo);
            f + &lc
        };
        let ix = self.selection_coverage_index(ast, sm);
        // Rows per entry, by specialization and by key.
        let mut rows_at = vec![0usize; self.len()];
        for (key, _) in self.subst_keys() {
            for r in self.subst_rows(key) {
                rows_at[r.entry.index()] += 1;
            }
        }
        for (_, r) in self.specs() {
            rows_at[r.entry.index()] += 1;
        }
        let mut out = String::new();
        for (id, e) in self.iter() {
            if e.flags & REF_DEPENDENT == 0 {
                continue;
            }
            let _ = write!(out, "coverage  {}  ", pos(id));
            match self.selection_coverage(ast, &ix, id) {
                SelectionCoverage::Complete => out.push_str("complete"),
                SelectionCoverage::Incomplete(gap) => {
                    let why = match gap {
                        CoverageGap::OpenGroup { why: OpenWhy::Found { at }, .. } => {
                            format!("open-group(found@{})", pos(at))
                        }
                        CoverageGap::Miss { index } => format!("miss#{index}"),
                        CoverageGap::KeyAccount { key } => format!("key-account#{}", key.index()),
                        _ => gap.class().to_owned(),
                    };
                    let _ = write!(out, "incomplete({why})");
                }
            }
            if let Ok(g) = self.selection_group(ast, &ix, id) {
                if let Some(p) = g.part {
                    let _ = write!(out, " part={:?}[{}]", p.span.part, p.span.index);
                }
                let mut rows = rows_at[id.index()];
                if !g.twins.is_empty() {
                    out.push_str(" twins=");
                    for (n, &t) in g.twins.iter().enumerate() {
                        if n != 0 {
                            out.push(',');
                        }
                        out.push_str(&pos(t));
                        rows += rows_at[t.index()];
                    }
                }
                let _ = write!(out, " rows={rows}");
            }
            out.push('\n');
        }
        for (class, n) in self.coverage_census(ast, &ix) {
            let _ = writeln!(out, "coverage-census  {class}  {n}");
        }
        out
    }
}
