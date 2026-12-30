//! Candidate spellings at a written name in the parsed unit.
//!
//! Lookup proves membership in a set of functions, not overload selection.
//! Each candidate is independent, including when replay of the original
//! spelling was blocked. See the spelling query in spec/driver.md.

use super::object_lookup::token_before;
use super::{
    Ast, DeclId, DeclKind, DeclName, DeclNameKind, HashMap, Loc, LookupKind, NsCounterfactual,
    NsRef, NsViewError, Place, PositionedLookup, Punct, QualLink, REF_DEPENDENT, REF_UNRESOLVED,
    REF_WOULD_BE_DEPENDENT, RefLookup, RefRole, RequalReason, RequalSession, Span, Symbol,
    TokFlags, TokKind, WrittenRef, WrittenRefId, canonical_shadow_target, check_boundary_token,
    closed_qualified_call, in_place, is_before_in_tu, is_direct_call_callee, is_function_name,
    is_local_var_or_param, landing, scope_set, written_token_neighbors,
};
use crate::front_end::{FrontEnd, UnitEnd};
use kiln_ast::{decl::PayloadClass, lookup::LookupFlags, written_refs::REF_MEMBER};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    pub range: Span,
    pub role: Option<RefRole>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Denoted {
    pub entity: DeclId,
    pub found: DeclId,
    pub context: DeclId,
    pub in_class: bool,
    pub adl_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpellingList {
    pub site: SiteFacts,
    pub candidates: Vec<Candidate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts of the public spelling query")]
pub struct SiteFacts {
    pub row: Option<WrittenRefId>,
    pub role: RefRole,
    pub class: SiteClass,
    pub calibration: Calibration,
    pub written_rooted: bool,
    pub written_components: u8,
    pub in_macro_argument: bool,
    pub selection_at_instantiation: bool,
    pub unit_has_errors: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub text: SpellingText,
    pub as_written: bool,
    pub decided: Decided,
    pub proved: Proved,
    pub via: Via,
    pub adl: AdlChange,
    pub several_scopes: SeveralScopes,
    pub glues: Glue,
}

/// Replace the written namespace prefix, leaving the terminal name in place.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SpellingText {
    pub replaced: u8,
    pub rooted: bool,
    pub components: Vec<Symbol>,
}

impl SpellingText {
    fn bare(&self) -> bool {
        !self.rooted && self.components.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteClass {
    Plain,
    Call,
    ClosedDependentCall,
    Declarator,
    Friend,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calibration {
    Agrees,
    Blocked,
    Skipped(SkipReason),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    FoundByAdl,
    Unresolved,
    NoRow,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decided {
    Binds,
    Undecided(BlockedBy),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockedBy {
    LocalScope,
    View,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proved {
    Entity,
    LookupSetOnly,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    Direct,
    UsingDeclaration(DeclId),
    UsingDirective,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdlChange {
    Same,
    Ends,
    Starts,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeveralScopes {
    NotComputed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glue {
    No,
    Yes,
    NotChecked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unnameable {
    Label,
    UnnamedNamespace,
    HiddenFriend,
    Local,
    TemplateParameter,
    Unnamed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undecided {
    ReplayDisagrees,
    View,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Later {
    ClassMember,
    ScopedEnumerator,
    UsingDecl,
    Declarator,
    Friend,
    MemInit,
    ClosedDependentCall,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disproof {
    FoundAnotherEntity,
    WrongKind,
    FoundNothing,
    Ambiguous,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpellingRefusal {
    UnitNotUsable,
    NoSuchSite,
    NotLeader { leader: Span },
    MemberAccess,
    SpecialName,
    NoNameWritten,
    MacroBody,
    Dependent,
    NotDenoted,
    Unnameable(Unnameable),
    DeclaredLater,
    HiddenInOwnScope,
    Ambiguous,
    NoCandidate { disproofs: Vec<(SpellingText, Disproof)> },
    Undecided(Undecided),
    Later(Later),
}
use SpellingRefusal as R;

impl SpellingRefusal {
    /// Stable report word. Payloads other than a reason do not affect it.
    #[must_use]
    pub const fn word(&self) -> &'static str {
        match self {
            Self::UnitNotUsable => "UnitNotUsable",
            Self::NoSuchSite => "NoSuchSite",
            Self::NotLeader { .. } => "NotLeader",
            Self::MemberAccess => "MemberAccess",
            Self::SpecialName => "SpecialName",
            Self::NoNameWritten => "NoNameWritten",
            Self::MacroBody => "MacroBody",
            Self::Dependent => "Dependent",
            Self::NotDenoted => "NotDenoted",
            Self::Unnameable(Unnameable::Label) => "Unnameable/Label",
            Self::Unnameable(Unnameable::UnnamedNamespace) => "Unnameable/UnnamedNamespace",
            Self::Unnameable(Unnameable::HiddenFriend) => "Unnameable/HiddenFriend",
            Self::Unnameable(Unnameable::Local) => "Unnameable/Local",
            Self::Unnameable(Unnameable::TemplateParameter) => "Unnameable/TemplateParameter",
            Self::Unnameable(Unnameable::Unnamed) => "Unnameable/Unnamed",
            Self::DeclaredLater => "DeclaredLater",
            Self::HiddenInOwnScope => "HiddenInOwnScope",
            Self::Ambiguous => "Ambiguous",
            Self::NoCandidate { .. } => "NoCandidate",
            Self::Undecided(Undecided::ReplayDisagrees) => "Undecided/ReplayDisagrees",
            Self::Undecided(Undecided::View) => "Undecided/View",
            Self::Later(Later::ScopedEnumerator) => "Later/ScopedEnumerator",
            Self::Later(Later::ClassMember) => "Later/ClassMember",
            Self::Later(Later::UsingDecl) => "Later/UsingDecl",
            Self::Later(Later::Declarator) => "Later/Declarator",
            Self::Later(Later::Friend) => "Later/Friend",
            Self::Later(Later::MemInit) => "Later/MemInit",
            Self::Later(Later::ClosedDependentCall) => "Later/ClosedDependentCall",
        }
    }
}

const VIEW: R = R::Undecided(Undecided::View);

pub struct SpellingSession<'a> {
    session: RequalSession<'a, 'static>,
    rows: HashMap<Span, Vec<WrittenRefId>>,
    names: HashMap<DeclName, Vec<Denoted>>,
    unit_has_errors: bool,
    members: super::position::Positions<()>,
    declarations: HashMap<DeclName, Vec<Loc>>,
}

impl std::fmt::Debug for SpellingSession<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpellingSession").field("session", &self.session).finish_non_exhaustive()
    }
}

// A friend can belong to a namespace but be written in a local class.
// Follow the source nesting out to the enclosing function in that case.
// Linkage specifications group declarations without introducing a scope.
fn member_boundary(ast: &Ast, d: DeclId) -> bool {
    if matches!(ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::LinkageSpec) {
        return false;
    }
    let mut parent = ast.decls.lexical_ctx(d);
    while let Some(c) = parent {
        match ast.decls.get(c).kind() {
            DeclKind::TranslationUnit | DeclKind::Namespace => return true,
            DeclKind::LinkageSpec => {}
            kind if kind.payload() == PayloadClass::Record && ast.closure_lambda(c).is_none() => {}
            _ => return false,
        }
        parent = ast.decls.lexical_ctx(c);
    }
    false
}

struct NameSite<'a> {
    id: WrittenRefId,
    row: &'a WrittenRef,
    name: DeclName,
    start: Loc,
    written: SpellingText,
    kind: LookupKind,
    call: bool,
    argument: bool,
}

impl<'a> SpellingSession<'a> {
    /// Index a completed C++ parse, including its error recovery rows.
    pub fn new(fe: &'a FrontEnd<'_, '_>) -> Result<Self, SpellingRefusal> {
        let ast = fe.ast;
        let opts = fe.parse_options;
        if !fe.lang.cplusplus
            || !matches!(fe.unit_end, UnitEnd::Complete)
            || !opts.written_refs
            || !opts.written_ref_marks
            || !opts.decl_extents
            // Both parser entry points mark this when ns_layout is off.
            || ast.written_refs.ns_layout_declined()
            || ast.modules.units.len() > 1
            || ast.modules.units.iter().any(|u| !u.imports.is_empty())
        {
            return Err(R::UnitNotUsable);
        }
        let session = RequalSession::new(
            ast,
            fe.sm,
            fe.pp.record().ok_or(R::UnitNotUsable)?,
            &NsCounterfactual::NONE,
        );
        let mut rows = HashMap::<_, Vec<_>>::new();
        for (id, row) in ast.written_refs.iter() {
            rows.entry(row.range).or_default().push(id);
        }
        let mut names = HashMap::<_, Vec<_>>::new();
        for (context, name) in ast.lookup.keys() {
            let kind = ast.decls.get(context).kind();
            let in_class = kind.payload() == PayloadClass::Record;
            if !in_class && context != ast.tu && kind != DeclKind::Namespace {
                continue;
            }
            for (found, flags) in ast.lookup_local(context, name).iter_with_flags() {
                names.entry(name).or_default().push(Denoted {
                    entity: ast.first(ast.strip_shadow(found)),
                    found,
                    context,
                    in_class,
                    adl_only: flags.contains(LookupFlags::ADL_ONLY),
                });
            }
        }
        for entries in names.values_mut() {
            entries
                .sort_unstable_by_key(|e| (e.entity.index(), e.found.index(), e.context.index()));
        }
        // Parameter extents can have the TU as their context. Only whole
        // declarations (through ';' or '}') bound the search. The full
        // extent includes a template head, unlike the declarator alone.
        let members = super::position::Positions::new(
            fe.sm,
            ast.decl_extents
                .iter()
                .filter(|&(d, e)| {
                    e.end != kiln_ast::decl_extents::DeclEnd::Other && member_boundary(ast, d)
                })
                .map(|(_, e)| (e.full, ())),
        );
        let mut declarations = HashMap::<_, Vec<_>>::new();
        for d in ast.decls.ids() {
            let node = ast.decls.get(d);
            if !node.name().is_empty() && node.loc().is_valid() {
                declarations.entry(node.name()).or_default().push(node.loc());
            }
        }
        Ok(Self {
            session,
            rows,
            names,
            members,
            declarations,
            unit_has_errors: !fe.error_diags.is_empty(),
        })
    }

    /// Table entries in declaration order, including using-shadows and hidden friends.
    #[must_use]
    pub fn denotable(&self, name: DeclName) -> Vec<Denoted> {
        self.names.get(&name).cloned().unwrap_or_default()
    }

    fn locate(&self, site: &Site) -> Result<NameSite<'a>, R> {
        let s = &self.session;
        let ast = s.ast;
        let refs = &ast.written_refs;
        let mut ids = self
            .rows
            .get(&site.range)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&id| site.role.is_none_or(|r| refs.get(id).role == r));
        let Some(id) = ids.next() else {
            return Err(if site.role == Some(RefRole::Elaborated) {
                R::Later(Later::Friend)
            } else {
                R::NoSuchSite
            });
        };
        if ids.next().is_some() {
            return Err(R::NoSuchSite);
        }
        let row = refs.get(id);
        if refs.tilde(id).is_some()
            || row.entity.is_some_and(|d| {
                matches!(
                    ast.decls.get(d).kind(),
                    DeclKind::CXXConstructor | DeclKind::CXXDestructor | DeclKind::CXXConversion
                )
            })
        {
            return Err(R::SpecialName);
        }
        let (start, written, argument) = self.prefix(id)?;
        let kind = lookup_role(s, id, row, start)?;
        let lead = identifier(s, row)?;
        let name = if lead.as_str(ast.symbols()) == "operator" {
            // The operand of a written operator-function-id is part of its
            // name. Retain the parser's typed name, including literal suffixes.
            row.entity
                .map(|d| ast.decls.get(ast.strip_shadow(d)).name())
                .or_else(|| refs.lookup_names(id).first().copied())
                .filter(|n| {
                    matches!(n.kind(), DeclNameKind::Operator | DeclNameKind::LiteralOperator)
                })
                .ok_or(VIEW)?
        } else {
            DeclName::ident(lead)
        };
        // A failed call can leave only a recovery expression. The name
        // immediately followed by '(' still loses ADL if qualified.
        let call = row.role == RefRole::Expr
            && (is_direct_call_callee(s, row.range.lo)
                || self.unit_has_errors
                    && landing::lex_at(s, row.range.hi)
                        .is_some_and(|t| t.kind == TokKind::Punct(Punct::LParen)));
        Ok(NameSite { id, row, name, start, written, kind, call, argument })
    }

    fn prefix(&self, id: WrittenRefId) -> Result<(Loc, SpellingText, bool), R> {
        let s = &self.session;
        let ast = s.ast;
        let refs = &ast.written_refs;
        let namespace = |id| {
            refs.get(id).entity.is_some_and(|d| {
                matches!(ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::NamespaceAlias)
            })
        };
        let mut leader = id;
        while refs.get(leader).role == RefRole::Nns && namespace(leader) {
            let Some(next) = s.qualifier_successors()[leader.index()] else { break };
            leader = next;
        }
        let mut components = Vec::new();
        let mut current = id;
        let mut argument = false;
        let (start, rooted) = loop {
            let r = refs.get(current);
            match s.pp.written_range(s.sm, r.range).map_err(|_| VIEW)?.place {
                Place::Body { .. } => return Err(R::MacroBody),
                Place::Arg { .. } => argument = true,
                Place::File => {}
            }
            match r.qualifier.link() {
                QualLink::None => break (r.range.lo, false),
                QualLink::Global => break (refs.global_colon(current).ok_or(VIEW)?, true),
                QualLink::Entry(q) if q.index() < current.index() => {
                    if !namespace(q) {
                        leader = q;
                    }
                    components.push(identifier(s, refs.get(q))?);
                    current = q;
                }
                QualLink::Specifier => {
                    return Err(R::NotLeader { leader: refs.get(current).range });
                }
                QualLink::Entry(_) => return Err(VIEW),
            }
        };
        if leader != id {
            return Err(R::NotLeader { leader: refs.get(leader).range });
        }
        components.reverse();
        let replaced = u8::try_from(components.len()).map_err(|_| VIEW)?;
        Ok((start, SpellingText { replaced, rooted, components }, argument))
    }
}

fn identifier(s: &RequalSession<'_, '_>, row: &WrittenRef) -> Result<Symbol, R> {
    match landing::lex_at(s, row.range.lo).ok_or(VIEW)?.kind {
        TokKind::Identifier(name) => Ok(name),
        _ => Err(R::NoNameWritten),
    }
}

// The qualifier leader need not carry either member marker. Look before
// the whole prefix, including :: and an optional template keyword.
fn follows_member_access(s: &RequalSession<'_, '_>, start: Loc) -> bool {
    let mut prev = token_before(s, start);
    if let Some((at, TokKind::Identifier(word))) = prev
        && word.as_str(s.ast.symbols()) == "template"
    {
        prev = token_before(s, at);
    }
    matches!(prev, Some((_, TokKind::Punct(Punct::Period | Punct::Arrow))))
}

// A qualified use can lack the parser's elaborated-tag mark. Step over
// attribute groups and alignment specifiers before checking the class-key.
fn after_tag_key(s: &RequalSession<'_, '_>, mut start: Loc) -> Option<bool> {
    loop {
        let (at, kind) = token_before(s, start)?;
        let (open, close) = match kind {
            TokKind::Identifier(word) => {
                return Some(matches!(
                    word.as_str(s.ast.symbols()),
                    "struct" | "class" | "union" | "enum"
                ));
            }
            TokKind::Punct(Punct::RSquare) => (Punct::LSquare, Punct::RSquare),
            TokKind::Punct(Punct::RParen) => (Punct::LParen, Punct::RParen),
            _ => return Some(false),
        };
        start = at;
        let mut depth = 1usize;
        while depth > 0 {
            let (at, kind) = token_before(s, start)?;
            start = at;
            if kind == TokKind::Punct(close) {
                depth += 1;
            }
            if kind == TokKind::Punct(open) {
                depth -= 1;
            }
        }
        if open == Punct::LParen {
            let (at, TokKind::Identifier(word)) = token_before(s, start)? else {
                return Some(false);
            };
            if !matches!(word.as_str(s.ast.symbols()), "alignas" | "__attribute__" | "__attribute")
            {
                return Some(false);
            }
            start = at;
        }
    }
}

fn lookup_role(
    s: &RequalSession<'_, '_>,
    id: WrittenRefId,
    row: &WrittenRef,
    start: Loc,
) -> Result<LookupKind, R> {
    use RefRole as Role;
    let ast = s.ast;
    if row.role == Role::Nns && follows_member_access(s, start) {
        return Err(R::MemberAccess);
    }
    // Accept either marker as evidence. A dependent member can have
    // the flag alone, and the lookup route suffices even without flags.
    if row.flags & REF_MEMBER != 0
        || row.how == RefLookup::Member
        || row.role == Role::Expr
            && row.entity.is_some_and(|d| {
                let d = ast.strip_shadow(d);
                ast.decls
                    .get(d)
                    .ctx()
                    .is_some_and(|c| ast.decls.get(c).kind().payload() == PayloadClass::Record)
                    && !ast.is_static_member_kind(d)
            })
    {
        return Err(R::MemberAccess);
    }
    if row.flags & REF_DEPENDENT != 0 || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0 {
        return Err(if closed_qualified_call(ast, id, row) {
            R::Later(Later::ClosedDependentCall)
        } else {
            R::Dependent
        });
    }
    match row.role {
        Role::Type
            if ast.written_refs.is_elaborated_tag(id) || after_tag_key(s, start) == Some(true) =>
        {
            Ok(LookupKind::Tag)
        }
        Role::Expr | Role::Type | Role::Template | Role::Concept => Ok(LookupKind::Ordinary),
        Role::Base => Ok(LookupKind::Type),
        Role::Nns => Ok(LookupKind::Nested),
        Role::UsingDirective | Role::NamespaceAlias => Ok(LookupKind::Namespace),
        Role::Redecl | Role::SpecTarget => Err(R::Later(Later::Declarator)),
        Role::Elaborated => Err(R::Later(Later::Friend)),
        Role::MemInit if row.entity.is_some_and(|d| ast.decls.get(d).kind() == DeclKind::Field) => {
            Err(R::MemberAccess)
        }
        Role::MemInit => Err(R::Later(Later::MemInit)),
        Role::Member | Role::Designator => Err(R::MemberAccess),
        Role::Operator | Role::UdSuffix => Err(R::NoNameWritten),
        Role::Label => Err(R::Unnameable(Unnameable::Label)),
        Role::UsingDecl => Err(R::Later(Later::UsingDecl)),
    }
}

/// The two paths have the same terminal name. Generate shorter suffixes
/// before longer ones, counting a leading global qualifier as a component.
fn forms(
    ast: &Ast,
    mut owner: DeclId,
    written: &SpellingText,
) -> Result<(Vec<SpellingText>, bool), R> {
    let mut full = Vec::new();
    let mut short = Vec::new();
    let mut unnamed = false;
    while owner != ast.tu {
        if ast.is_anonymous_namespace(owner) {
            unnamed = true;
        } else {
            let component = ast.decls.get(owner).name().as_ident().ok_or(VIEW)?;
            full.push(component);
            if !ast.is_inline_namespace(owner) {
                short.push(component);
            }
        }
        owner = in_place::namespace_parent(ast, owner, false).ok_or(VIEW)?;
    }
    full.reverse();
    short.reverse();
    let mut texts = Vec::new();
    for path in [&short, &full] {
        for n in 0..=path.len() {
            texts.push(SpellingText {
                replaced: written.replaced,
                rooted: false,
                components: path[path.len() - n..].to_vec(),
            });
        }
        texts.push(SpellingText {
            replaced: written.replaced,
            rooted: true,
            components: path.clone(),
        });
    }
    texts.sort_by_key(|t| t.components.len() + usize::from(t.rooted));
    texts.dedup();
    if !texts.contains(written) {
        texts.insert(0, written.clone());
    }
    Ok((texts, unnamed))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Replay {
    Binds(Via),
    Blocked(BlockedBy),
    Miss(Disproof),
    Hidden,
    Ambiguous,
}

impl SpellingSession<'_> {
    /// List every spelling that exact-position lookup does not disprove.
    pub fn spellings_at(
        &self,
        site: &Site,
        wanted: DeclId,
    ) -> Result<SpellingList, SpellingRefusal> {
        let p = self.locate(site)?;
        let (wanted, hidden_friend) = self.target(&p, wanted)?;
        let ast = self.session.ast;
        let decl = ast.decls.get(wanted);
        let owner = ast.enclosing_namespace(decl.ctx().ok_or(VIEW)?);
        let calibration = self.calibration(&p)?;
        let sm = self.session.sm;
        let at = sm.expansion_loc(p.start);
        if decl.loc().is_valid() && is_before_in_tu(sm, at, sm.expansion_loc(decl.loc())) {
            return Err(R::DeclaredLater);
        }
        let (texts, unnamed) = forms(ast, owner, &p.written)?;
        let mut disproofs = Vec::new();
        let mut candidates = Vec::new();
        let mut hidden = false;
        let mut ambiguous = false;
        // Qualifying the injected name would name the template without
        // its arguments. The canonical entity also covers specializations.
        let injected_template = p.row.how == RefLookup::Injected
            && p.row.entity.is_some_and(|d| {
                ast.decls.get(canonical_shadow_target(ast, d)).kind() == DeclKind::ClassTemplate
            });
        let needs_type = p.row.role == RefRole::Template
            && p.row.entity.is_some_and(|d| {
                matches!(
                    ast.decls.get(canonical_shadow_target(ast, d)).kind(),
                    DeclKind::ClassTemplate
                        | DeclKind::TypeAliasTemplate
                        | DeclKind::BuiltinTemplate
                )
            });
        for text in texts {
            if injected_template && text != p.written {
                continue;
            }
            if needs_type
                && matches!(decl.kind(), DeclKind::VarTemplate | DeclKind::FunctionTemplate)
            {
                disproofs.push((text, Disproof::WrongKind));
                continue;
            }
            let (decided, via) = match self.replay(&p, &text, wanted) {
                Replay::Binds(via) => (Decided::Binds, via),
                Replay::Blocked(why) => (Decided::Undecided(why), Via::Direct),
                Replay::Miss(why) => {
                    disproofs.push((text, why));
                    continue;
                }
                Replay::Hidden => {
                    hidden = true;
                    continue;
                }
                Replay::Ambiguous => {
                    ambiguous = true;
                    continue;
                }
            };
            let adl = match (p.call, p.written.bare(), text.bare()) {
                (true, true, false) => AdlChange::Ends,
                (true, false, true) => AdlChange::Starts,
                _ => AdlChange::Same,
            };
            candidates.push(Candidate {
                as_written: text == p.written,
                glues: self.glue(&p, text.rooted),
                text,
                decided,
                via,
                adl,
                proved: if is_function_name(decl.kind()) || p.call {
                    Proved::LookupSetOnly
                } else {
                    Proved::Entity
                },
                several_scopes: SeveralScopes::NotComputed,
            });
        }
        if candidates.is_empty() {
            return Err(if ambiguous {
                R::Ambiguous
            } else if hidden {
                R::HiddenInOwnScope
            } else if unnamed {
                R::Unnameable(Unnameable::UnnamedNamespace)
            } else if hidden_friend {
                R::Unnameable(Unnameable::HiddenFriend)
            } else {
                R::NoCandidate { disproofs }
            });
        }
        let site = SiteFacts {
            row: Some(p.id),
            role: p.row.role,
            class: if p.call { SiteClass::Call } else { SiteClass::Plain },
            calibration,
            written_rooted: p.written.rooted,
            written_components: p.written.replaced,
            in_macro_argument: p.argument,
            selection_at_instantiation: false,
            unit_has_errors: self.unit_has_errors,
        };
        Ok(SpellingList { site, candidates })
    }

    // Check the terminal against the unit-wide index, independently of
    // what the original row happened to bind.
    fn target(&self, p: &NameSite<'_>, wanted: DeclId) -> Result<(DeclId, bool), R> {
        let ast = self.session.ast;
        if wanted.index() >= ast.decls.next_id().index() {
            return Err(R::NotDenoted);
        }
        let wanted = canonical_shadow_target(ast, wanted);
        let decl = ast.decls.get(wanted);
        if decl.name() == p.name
            && matches!(
                decl.kind(),
                DeclKind::TemplateTypeParm
                    | DeclKind::NonTypeTemplateParm
                    | DeclKind::TemplateTemplateParm
            )
        {
            return Err(R::Unnameable(Unnameable::TemplateParameter));
        }
        if decl.name().is_empty() {
            return Err(R::Unnameable(Unnameable::Unnamed));
        }
        // A block-scope using-declaration need not add a namespace or
        // class lookup entry. The enumeration itself tells us the scope.
        if decl.name() == p.name
            && decl.kind() == DeclKind::EnumConstant
            && let Some(e) = decl.ctx()
        {
            if !ast.is_transparent(e) && in_place::namespace_parent(ast, e, false).is_some() {
                return Err(R::Later(Later::ScopedEnumerator));
            }
            if ast
                .decls
                .get(e)
                .ctx()
                .is_some_and(|c| ast.decls.get(c).kind().payload() == PayloadClass::Record)
            {
                return Err(R::Later(Later::ClassMember));
            }
        }
        let entries = self.names.get(&p.name).map_or(&[][..], Vec::as_slice);
        let mut matches =
            entries.iter().filter(|e| canonical_shadow_target(ast, e.entity) == wanted);
        let Some(first) = matches.next() else {
            return Err(
                if decl.name() == p.name
                    && (is_local_var_or_param(ast, wanted)
                        || std::iter::successors(decl.ctx(), |&d| ast.decls.get(d).ctx())
                            .any(|d| ast.decls.get(d).kind().is_function()))
                {
                    R::Unnameable(Unnameable::Local)
                } else {
                    R::NotDenoted
                },
            );
        };
        if decl.ctx().is_some_and(|c| ast.decls.get(c).kind().payload() == PayloadClass::Record) {
            return Err(R::Later(Later::ClassMember));
        }
        // A successful ordinary lookup can still give a non-type at
        // a type site, or a non-template at a template-id.
        let compatible = match p.row.role {
            RefRole::Type | RefRole::Base => ast.accept_lookup(wanted, LookupKind::Type, false),
            RefRole::Template => matches!(
                decl.kind(),
                DeclKind::ClassTemplate
                    | DeclKind::FunctionTemplate
                    | DeclKind::TypeAliasTemplate
                    | DeclKind::VarTemplate
                    | DeclKind::BuiltinTemplate
            ),
            RefRole::Concept => decl.kind() == DeclKind::Concept,
            RefRole::Expr => {
                !ast.accept_lookup(wanted, LookupKind::Type, false)
                    && !ast.accept_lookup(wanted, LookupKind::Namespace, false)
            }
            _ => ast.accept_lookup(wanted, p.kind, false),
        };
        if !compatible {
            return Err(R::NotDenoted);
        }
        Ok((wanted, first.adl_only && matches.all(|e| e.adl_only)))
    }

    fn calibration(&self, p: &NameSite<'_>) -> Result<Calibration, R> {
        if p.row.flags & REF_UNRESOLVED != 0 {
            return Ok(Calibration::Skipped(SkipReason::Unresolved));
        }
        if p.row.how == RefLookup::Adl {
            return Ok(Calibration::Skipped(SkipReason::FoundByAdl));
        }
        let entity = canonical_shadow_target(self.session.ast, p.row.entity.ok_or(VIEW)?);
        match self.replay(p, &p.written, entity) {
            Replay::Blocked(_) => Ok(Calibration::Blocked),
            Replay::Binds(_) => Ok(Calibration::Agrees),
            _ => Err(R::Undecided(Undecided::ReplayDisagrees)),
        }
    }

    fn glue(&self, p: &NameSite<'_>, rooted: bool) -> Glue {
        if p.argument {
            return Glue::NotChecked;
        }
        if rooted == p.written.rooted {
            return Glue::No;
        }
        let Ok((current, prev)) = written_token_neighbors(&self.session, p.start) else {
            return Glue::NotChecked;
        };
        let separated =
            current.has(TokFlags::LEADING_SPACE) || current.has(TokFlags::START_OF_LINE);
        match check_boundary_token(&self.session, prev, separated, rooted, false, Some(p.start)) {
            Ok(()) => Glue::No,
            Err(RequalReason::QualifierGlues) => Glue::Yes,
            Err(_) => Glue::NotChecked,
        }
    }

    // The parse retains positions even where it has lost the scope. A
    // sibling block may therefore block a spelling too. Never use a row's
    // enclosing id or the declaration's context to discard a possible hider.
    fn may_hide(&self, start: Loc, name: DeclName) -> bool {
        use kiln_ast::decl_order::tu_cmp;
        let sm = self.session.sm;
        let at = sm.expansion_loc(start);
        let Some((span, ())) = self
            .members
            .at(sm, at)
            .max_by(|(a, ()), (b, ())| tu_cmp(sm, a.lo, b.lo).then_with(|| tu_cmp(sm, b.hi, a.hi)))
        else {
            return true;
        };
        self.declarations.get(&name).is_some_and(|positions| {
            positions.iter().any(|&pos| {
                let loc = sm.expansion_loc(pos);
                // Within a macro expansion the file position alone cannot
                // establish that a declaration follows the site.
                super::position::contains(sm, span, loc)
                    && (pos.is_macro() || !is_before_in_tu(sm, at, loc))
            })
        })
    }

    fn replay(&self, p: &NameSite<'_>, text: &SpellingText, wanted: DeclId) -> Replay {
        let s = &self.session;
        let Ok(view) = s.original_lookup() else {
            return Replay::Blocked(BlockedBy::View);
        };
        let first = text.components.first().copied().or_else(|| p.name.as_ident());
        if !text.rooted
            && text != &p.written
            && (p.argument || self.may_hide(p.start, first.map_or(p.name, DeclName::ident)))
        {
            return Replay::Blocked(BlockedBy::LocalScope);
        }
        let scopes = match scope_set(
            s,
            p.row,
            None,
            p.start,
            text.rooted,
            &[if text.rooted { None } else { first }],
        ) {
            Ok(scopes) => scopes,
            Err(RequalReason::QualifierUnstable) => return Replay::Blocked(BlockedBy::LocalScope),
            Err(_) => return Replay::Blocked(BlockedBy::View),
        };
        let at = s.sm.expansion_loc(p.start);
        let mut answer = None;
        for scope in scopes.iter() {
            let lookup = |kind| match view.lookup_with_block_directives(
                at,
                scope,
                &text.components,
                text.rooted,
                p.name,
                kind,
            ) {
                Ok(Some(hit)) => classify(s.ast, &hit, wanted, scope),
                Ok(None) => Replay::Miss(Disproof::FoundNothing),
                Err(NsViewError::Unanswerable(_)) if !text.rooted => {
                    Replay::Blocked(BlockedBy::LocalScope)
                }
                Err(_) => Replay::Blocked(BlockedBy::View),
            };
            let mut result = lookup(p.kind);
            // Tag lookup ignores a closer typedef. The elaborated use
            // must also find this tag under [basic.lookup.elab].
            if p.kind == LookupKind::Tag && matches!(result, Replay::Binds(_)) {
                result = lookup(LookupKind::Elaborated);
            }
            if answer.is_some_and(|other| other != result) {
                return Replay::Blocked(BlockedBy::View);
            }
            answer = Some(result);
        }
        answer.unwrap_or(Replay::Blocked(BlockedBy::View))
    }
}

fn classify(ast: &Ast, hit: &PositionedLookup, wanted: DeclId, scope: DeclId) -> Replay {
    let entries = hit.found.entries();
    if entries.is_empty() {
        return Replay::Miss(Disproof::FoundNothing);
    }
    let kind = ast.decls.get(wanted).kind();
    let same = |d| canonical_shadow_target(ast, d) == wanted;
    let Some(entry) = entries.iter().find(|e| same(e.decl)) else {
        if hit.found.is_ambiguous() {
            return Replay::Miss(Disproof::Ambiguous);
        }
        if kiln_ast::lookup::is_tag_kind(kind)
            && entries.iter().any(|e| {
                let d = ast.decls.get(e.decl);
                !kiln_ast::lookup::is_type_kind(d.kind())
                    && d.ctx().map(|c| ast.primary_context(c))
                        == ast.decls.get(wanted).ctx().map(|c| ast.primary_context(c))
            })
        {
            return Replay::Hidden;
        }
        return Replay::Miss(Disproof::FoundAnotherEntity);
    };
    // Distinct aliases can designate the same type without making
    // ordinary lookup ambiguous. Here we promise the declaration itself.
    if hit.found.is_ambiguous() || !is_function_name(kind) && entries.iter().any(|e| !same(e.decl))
    {
        return Replay::Ambiguous;
    }
    if let Some(d) = ast.shadow_using(entry.found) {
        return Replay::Binds(Via::UsingDeclaration(d));
    }
    let owner = ast.enclosing_namespace(ast.decls.get(entry.decl).ctx().unwrap_or(ast.tu));
    let mut here = match hit.namespace {
        Some(NsRef::Real(d)) => ast.primary_context(d),
        None => ast.enclosing_namespace(scope),
        Some(NsRef::New(_)) => return Replay::Blocked(BlockedBy::View),
    };
    loop {
        let mut ns = owner;
        loop {
            if ns == here {
                return Replay::Binds(Via::Direct);
            }
            if ns == ast.tu || !ast.is_inline_namespace(ns) {
                break;
            }
            let Some(parent) = in_place::namespace_parent(ast, ns, false) else { break };
            ns = parent;
        }
        if hit.namespace.is_some() {
            break;
        }
        let Some(parent) = in_place::namespace_parent(ast, here, false) else { break };
        here = parent;
    }
    Replay::Binds(Via::UsingDirective)
}
