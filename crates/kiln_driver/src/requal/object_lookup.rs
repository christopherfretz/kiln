//! Refuses an answer that the definition context alone gave for a
//! member-access qualifier whose first name a specialization looks up in
//! the object's class (spec/ast.md §18.16.10, WP-5770).

use std::cell::Cell;

use kiln_ast::expr::{CastKind, ExprFlags, ExprKind};
use kiln_ast::lookup::{ClassLookupOptions, LookupKind};
use kiln_ast::names::DeclName;
use kiln_ast::written_refs::{
    DefOnlySite, DependentBaseAnswer, ObjectClass, ObjectSite, ObjectSiteForm, QualLink, RefRole,
    WrittenRefId,
};
use kiln_ast::{DeclId, ExprId};
use kiln_lex::{Lexer, Punct, TokFlags, TokKind};
use kiln_pp::{DeliveredBefore, Origin};
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{ExpansionKind, Loc, Span};

use super::landing::{self, PlacementCertificate};
use super::{RequalReason, RequalSession, macro_state, written_token_neighbors};

/// Whether the checks that run now ask the object's class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Mode {
    /// No query that decides it runs: a check answers for itself.
    #[default]
    Direct,
    /// No: only that a check would have refused is kept.
    Without,
    /// Yes, because every answer without them is `Ok`.
    With,
}

/// The [`Mode`] of a session, and whether a check refused in
/// [`Mode::Without`].
#[derive(Debug, Default)]
pub(super) struct State {
    mode: Cell<Mode>,
    refused: Cell<bool>,
}

impl State {
    pub(super) fn mode(&self) -> Mode {
        self.mode.get()
    }

    /// Runs `compute`; true if a check in it refused, which a memo of the
    /// result has to say again ([`Self::note`]).
    pub(super) fn watch<T>(&self, compute: impl FnOnce() -> T) -> (T, bool) {
        let before = self.refused.replace(false);
        let result = compute();
        let refused = self.refused.get();
        self.refused.set(before || refused);
        (result, refused)
    }

    pub(super) fn note(&self, refused: bool) {
        self.refused.set(self.refused.get() || refused);
    }

    fn run<T>(&self, mode: Mode, query: &impl Fn() -> T) -> T {
        let before = self.mode.replace(mode);
        let result = query();
        self.mode.set(before);
        result
    }
}

/// Runs a `check` of the object's class at the exit of an answer.
pub(super) fn apply(
    session: &RequalSession<'_, '_>,
    check: impl FnOnce() -> Result<(), RequalReason>,
) -> Result<(), RequalReason> {
    let state = &session.object_lookup;
    if state.mode() != Mode::Without {
        return check();
    }
    if !state.refused.get() {
        state.note(check().is_err());
    }
    Ok(())
}

/// The result of `query` without the checks of the object's class, and, if
/// one of them refuses, the result with them. Only `query` as a whole
/// decides: inside another one it runs once, as that one runs.
pub(super) fn both<T>(session: &RequalSession<'_, '_>, query: impl Fn() -> T) -> (T, Option<T>) {
    let state = &session.object_lookup;
    if state.mode() != Mode::Direct {
        return (query(), None);
    }
    let (without, refused) = state.watch(|| state.run(Mode::Without, &query));
    // Clear the outer trace defensively. The next watch also resets it.
    state.refused.set(false);
    (without, refused.then(|| state.run(Mode::With, &query)))
}

/// The answer of `query`: a check of the object's class turns only an `Ok`
/// into a refusal, wherever it is made, so no refusal changes its reason.
pub(super) fn settled<T, E>(
    session: &RequalSession<'_, '_>,
    query: impl Fn() -> Result<T, E>,
) -> Result<T, E> {
    match both(session, query) {
        (Ok(_), Some(with)) => with,
        (without, _) => without,
    }
}

/// [`settled`] for a certificate, whose landings have an answer each.
pub(super) fn settled_landings(
    session: &RequalSession<'_, '_>,
    query: impl Fn() -> Result<PlacementCertificate, RequalReason>,
) -> Result<PlacementCertificate, RequalReason> {
    let (without, with) = both(session, query);
    let Some(with) = with else { return without };
    let (without, mut with) = (without?, with?);
    with.before_object_lookup = without.admissible();
    for (landing, before) in with.landings.iter_mut().zip(&without.landings) {
        // Preserve earlier failures explicitly even though the object check
        // currently runs last and an earlier error returns immediately.
        if before.verdict.is_err() {
            landing.verdict = before.verdict;
        }
    }
    Ok(with)
}

/// Whether an `Ok` for `row` as it is written stands ([`apply`]).
///
/// # Errors
/// [`RequalReason::DependentMemberQualifier`] for an object whose class
/// another specialization can replace or give another base ([`is_open`]),
/// [`RequalReason::ObjectClassLookup`] for another templated class of which
/// the record contradicts the definition context's answer.
pub(super) fn check(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if session.is_dependent_member_qualifier(row) {
        return Err(R::DependentMemberQualifier);
    }
    let Some(site) = site(session, row) else { return Ok(()) };
    if site.form == ObjectSiteForm::Rooted {
        // Nothing is looked up in the object's class.
        return Ok(());
    }
    if is_open(site) {
        // Not only what is dependent in the pattern, which is refused above:
        // `p->N::template X<T>::~X()`, or an unnamed member class.
        return Err(R::DependentMemberQualifier);
    }
    if site.site == DefOnlySite::TemplatedClass && site.contradicts_definition() {
        return Err(R::ObjectClassLookup);
    }
    Ok(())
}

/// Whether a specialization that this unit does not have can give the
/// object's class any member: the object's type is dependent, or its class
/// has a dependent base or can be explicitly specialized. The rows of such a
/// site are never all of them, whatever they say. The current instantiation
/// (`this->`) is not open: its lookup at the definition stands.
fn is_open(site: &ObjectSite) -> bool {
    match site.site {
        DefOnlySite::DependentObject => true,
        DefOnlySite::TemplatedClass => {
            site.replaceable || site.object_dependent_base != DependentBaseAnswer::No
        }
        DefOnlySite::DependentBase => false,
    }
}

/// [`check`], and whether the spelling with the first `replaced` components
/// of `row` replaced by `path`, behind `::` when `rooted`, makes the object's
/// class be asked for a name that nothing was recorded about.
///
/// # Errors
/// As [`check`], also for a written `::` that the spelling drops.
/// [`RequalReason::ObjectClassLookup`] if a specialization's
/// class, or the class of an object that is no site, has the new first name,
/// [`RequalReason::NoEvidence`] if that is not known for every specialization
/// of this unit, or there is none.
pub(super) fn check_spelling(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    path: &[Symbol],
    rooted: bool,
) -> Result<(), RequalReason> {
    check(session, row)?;
    if rooted || replaced == 0 && path.is_empty() {
        // Nothing is looked up in the object's class, or the name stays as it
        // is written, with its `::`.
        return Ok(());
    }
    let site = site(session, row);
    let access = if site.is_none() { member_access(session, row) } else { None };
    if site.is_none() && access.is_none() {
        return Ok(());
    }
    let (chain, written_root) = components(session, row);
    let kept = || chain.get(usize::from(replaced)).and_then(|&id| component_name(session, id));
    let first = path.first().copied().or_else(kept).ok_or(RequalReason::NoEvidence)?;
    if !written_root && component_name(session, chain[0]) == Some(first) {
        return Ok(());
    }
    match site {
        Some(site) if is_open(site) => Err(RequalReason::DependentMemberQualifier),
        Some(site) => check_new_name(session, site, first),
        None => check_plain_objects(session, access.unwrap_or_default(), first),
    }
}

/// The components of the qualified name that `row` is part of, up to the
/// name behind the qualifier, and whether a `::` is in front of them.
fn components(session: &RequalSession<'_, '_>, row: WrittenRefId) -> (Vec<WrittenRefId>, bool) {
    let refs = &session.ast.written_refs;
    let mut chain = vec![session.written_terminal(row)];
    let root = loop {
        let last = chain[chain.len() - 1];
        match refs.get(last).qualifier.link() {
            QualLink::Entry(q) if q.index() < last.index() => chain.push(q),
            link => break link,
        }
    };
    chain.reverse();
    (chain, root == QualLink::Global)
}

/// The identifier of component `id` as its token is spelled, also in a
/// macro. The reader of a whole written name refuses what a macro has, and
/// that is no answer about the object's class.
fn component_name(session: &RequalSession<'_, '_>, id: WrittenRefId) -> Option<Symbol> {
    match landing::lex_at(session, session.ast.written_refs.get(id).range.lo)?.kind {
        TokKind::Identifier(name) => Some(name),
        _ => None,
    }
}

fn site<'a>(session: &RequalSession<'a, '_>, row: WrittenRefId) -> Option<&'a ObjectSite> {
    let refs = &session.ast.written_refs;
    refs.object_site_root(row).and_then(|root| refs.object_site(root))
}

/// Whether no class of `site`'s rows has a `name` that is found before `::`.
/// A pure lookup in finished classes: it completes nothing, so an incomplete
/// class or base is no evidence.
fn check_new_name(
    session: &RequalSession<'_, '_>,
    site: &ObjectSite,
    name: Symbol,
) -> Result<(), RequalReason> {
    let ast = session.ast;
    let mut known = site.gaps().is_empty() && !site.rows().is_empty();
    for row in site.rows() {
        let class = match row.class {
            ObjectClass::Known(class) => ast.definition(class),
            ObjectClass::NoClass => continue,
            ObjectClass::NotCarried => None,
        };
        let Some(class) = class else {
            known = false;
            continue;
        };
        known &= lacks_name(session, class, name)?;
    }
    if known { Ok(()) } else { Err(RequalReason::NoEvidence) }
}

/// Whether the finished `class` and its bases are known not to have a `name`
/// that is found before `::`.
///
/// # Errors
/// [`RequalReason::ObjectClassLookup`] if they have one.
fn lacks_name(
    session: &RequalSession<'_, '_>,
    class: DeclId,
    name: Symbol,
) -> Result<bool, RequalReason> {
    let options = ClassLookupOptions { require_complete_bases: true, ..Default::default() };
    let found = session.ast.lookup_in_class_core(
        class,
        DeclName::ident(name),
        LookupKind::Nested,
        options,
        &mut Some,
        &mut |_| false,
    );
    if !found.decls.is_empty() || found.ambiguity.is_some() {
        return Err(RequalReason::ObjectClassLookup);
    }
    Ok(!found.unknown_base && !found.cut)
}

/// The member accesses whose qualified name `row` is part of, `None` if it is
/// no part of one. Empty if it is and the access has no expression, so that
/// nothing is known of its class.
fn member_access(session: &RequalSession<'_, '_>, row: WrittenRefId) -> Option<Vec<ExprId>> {
    let refs = &session.ast.written_refs;
    let mut root = row;
    while let QualLink::Entry(q) = refs.get(root).qualifier.link() {
        root = Some(q).filter(|q| q.index() < root.index())?;
    }
    if refs.get(root).qualifier.link() == QualLink::Specifier {
        return None;
    }
    let (names, destructor) = access_names(session, row);
    let accesses: Vec<_> = names.iter().flat_map(|&name| accesses_at(session, name)).collect();
    // No token says it: a macro can hide the `.`, and `->` stands before a
    // trailing return type too.
    let member = destructor || refs.get(session.written_terminal(row)).role == RefRole::Member;
    (member || !accesses.is_empty()).then_some(accesses)
}

/// Where the member access that `row` qualifies can have its location: at the
/// member's name, or at the `~` or the name behind it of a destructor. The
/// flag says that a destructor name with a row of its own is behind `row`, or
/// that a macro can hide one.
fn access_names(session: &RequalSession<'_, '_>, row: WrittenRefId) -> (Vec<Loc>, bool) {
    let refs = &session.ast.written_refs;
    let terminal = session.written_terminal(row);
    let range = refs.get(terminal).range;
    if let Some(tilde) = refs.tilde(terminal) {
        return (vec![range.lo, tilde], false);
    }
    if refs.get(terminal).role != RefRole::Nns {
        // The rest is a type without members: `p->N::I::~I()` with an `int`.
        return (vec![range.lo], false);
    }
    // The name behind `~` can be no part of the chain, and has the rows of its
    // template arguments before its own.
    let at = match behind(session, range) {
        Behind::Destructor(at) => at,
        Behind::Other => return (Vec::new(), false),
        Behind::Unknown => return (Vec::new(), !follows_no_access(session, terminal)),
    };
    let dtor = refs
        .iter_from(terminal.index() + 1)
        .take_while(|(_, next)| next.enclosing == refs.get(terminal).enclosing)
        .filter_map(|(id, next)| Some((refs.tilde(id)?, next.range.lo)))
        .find(|&(tilde, _)| session.sm.spelling_loc(tilde) == at);
    (dtor.map_or(Vec::new(), |(tilde, name)| vec![tilde, name]), true)
}

/// Whether the token that the parser had in front of the qualified name of
/// `terminal` proves that it is part of no member access: `int` in
/// `int C::*p`, wherever a macro has the tokens.
fn follows_no_access(session: &RequalSession<'_, '_>, terminal: WrittenRefId) -> bool {
    let refs = &session.ast.written_refs;
    let (chain, rooted) = components(session, terminal);
    let first =
        if rooted { refs.global_colon(chain[0]) } else { Some(refs.get(chain[0]).range.lo) };
    match first.and_then(|at| token_before(session, at)).map(|(_, kind)| kind) {
        // Keep the `::` check defensively. A component without a row
        // currently has a Specifier link, rejected before this point.
        Some(TokKind::Punct(punct)) => {
            !matches!(punct, Punct::Period | Punct::Arrow | Punct::ColonColon)
        }
        // `p->template N::V<T>::~V()`.
        Some(TokKind::Identifier(name)) => name.as_str(session.ast.symbols()) != "template",
        _ => false,
    }
}

/// The token delivered just before the one at `at`, `None` where the record
/// or the text does not say it.
pub(super) fn token_before(session: &RequalSession<'_, '_>, mut at: Loc) -> Option<(Loc, TokKind)> {
    let (pp, sm) = (session.pp, session.sm);
    match pp.delivered_before(sm, at)? {
        DeliveredBefore::Token(before) => {
            return Some((before, landing::lex_at(session, before)?.kind));
        }
        DeliveredBefore::Start => return None,
        DeliveredBefore::Run => {}
    }
    // The two are neighbours where they are written.
    loop {
        match pp.origin(sm, at) {
            Origin::File(at) => {
                let token = written_token_neighbors(session, at).ok()?.1?;
                return Some((token.span.lo, token.kind));
            }
            Origin::Arg { from, .. } => at = from,
            Origin::Body { exp, tok } => {
                let before = tok.checked_sub(1)?;
                let before = landing::body_run(session, pp.exp(exp).def, (before, before))?;
                let at = sm.spelling_loc(at);
                let (_, offset) = sm.offset_of(at).filter(|&(file, _)| file == before.file)?;
                let base = Loc::from_raw(at.to_raw() - offset);
                let loc = base.with_offset(before.lo);
                return Some((loc, landing::lex_at(session, loc)?.kind));
            }
            Origin::Made { .. } | Origin::Imported { .. } | Origin::Unknown => return None,
        }
    }
}

/// What is written behind the last component of a qualifier that no name
/// with a link to it follows.
enum Behind {
    /// `::~` with its `~` there.
    Destructor(Loc),
    /// Something else, whatever the macros of the unit are (`int C::*p`,
    /// `^^N::C`).
    Other,
    /// Not known: a macro or a directive has tokens there.
    Unknown,
}

/// Reads what follows the component `name`, its template arguments and `::`
/// where the name is spelled.
fn behind(session: &RequalSession<'_, '_>, name: Span) -> Behind {
    let sm = session.sm;
    // In a macro's body, the parameters and what follows the invocation are
    // not to be seen; in an argument, what follows the parameter is not.
    let (mut start, mut in_argument, mut in_body) = (name.lo, false, false);
    while let Some(expansion) = sm.expansion_info(start) {
        let argument = expansion.kind == ExpansionKind::MacroArg;
        in_argument |= argument;
        in_body |= !argument;
        start = sm.immediate_spelling_loc(start);
    }
    let Some((file, start_offset)) = sm.offset_of(start) else { return Behind::Unknown };
    let base = Loc::from_raw(start.to_raw() - start_offset);
    let (Some(len), Some(opts)) = (sm.file_len(file), session.ast.placement_lex_options) else {
        return Behind::Unknown;
    };
    // From the name itself: a line splice in it makes it longer than it is.
    let symbols = session.ast.symbols();
    let mut lex = Lexer::new_in_range(sm, symbols, file, start_offset..len, base, opts);
    lex.set_keep_comments(false);
    lex.next();
    let no_macro = |name: Symbol, at: Loc| {
        !in_body && matches!(macro_state(session.ast, name, at), Ok(Some(MacroState::Undefined)))
    };
    let other = |known: bool| if known { Behind::Other } else { Behind::Unknown };
    // `known`: no token so far can stand for others.
    let (mut angles, mut brackets, mut known) = (0_u32, 0_u32, !in_body);
    loop {
        let token = lex.next();
        let outside = (angles, brackets) == (0, 0);
        let punct = match token.kind {
            TokKind::Punct(Punct::Hash) if token.has(TokFlags::START_OF_LINE) => {
                return Behind::Unknown;
            }
            TokKind::Eof => return Behind::Unknown,
            TokKind::Punct(punct) => punct,
            TokKind::Identifier(name) => {
                known &= no_macro(name, token.span.lo);
                if outside {
                    return other(known);
                }
                continue;
            }
            _ if outside => return Behind::Unknown,
            _ => continue,
        };
        let closed = match punct {
            Punct::ColonColon if outside => {
                let next = lex.next();
                return match next.kind {
                    TokKind::Punct(Punct::Tilde) => Behind::Destructor(next.span.lo),
                    TokKind::Punct(Punct::Star) => other(known),
                    TokKind::Identifier(name) => other(known && no_macro(name, next.span.lo)),
                    _ => Behind::Unknown,
                };
            }
            Punct::Less if brackets == 0 => {
                angles += 1;
                Some(())
            }
            _ if outside => return other(known && !in_argument),
            Punct::LParen | Punct::LSquare | Punct::LBrace => {
                brackets += 1;
                Some(())
            }
            Punct::RParen | Punct::RSquare | Punct::RBrace => {
                brackets.checked_sub(1).map(|n| brackets = n)
            }
            _ if brackets > 0 => Some(()),
            Punct::Greater => angles.checked_sub(1).map(|n| angles = n),
            Punct::GreaterGreater => angles.checked_sub(2).map(|n| angles = n),
            Punct::Semi => None,
            _ => Some(()),
        };
        if closed.is_none() {
            return Behind::Unknown;
        }
    }
}

/// The member accesses at `name` whose object is written.
fn accesses_at(session: &RequalSession<'_, '_>, name: Loc) -> Vec<ExprId> {
    let all = session.member_accesses.get_or_init(|| {
        let exprs = &session.ast.exprs;
        let mut all = Vec::new();
        for i in 1..=u32::try_from(exprs.len()).unwrap_or(0) {
            let e = ExprId::new(i);
            let n = exprs.get(e);
            let object = match n.kind() {
                ExprKind::MemberExpr | ExprKind::CXXDependentScopeMemberExpr => {
                    ExprId::try_new(n.a())
                }
                ExprKind::CXXPseudoDestructorExpr => Some(exprs.pseudo_destructor(e).0),
                _ => None,
            };
            if let Some(object) = object
                && !(exprs.get(object).kind() == ExprKind::CXXThisExpr
                    && exprs.this_is_implicit(object))
            {
                all.push((n.loc(), e));
            }
        }
        all.sort_by_key(|&(loc, _)| loc);
        all.into_boxed_slice()
    });
    let first = all.partition_point(|&(loc, _)| loc < name);
    all[first..].iter().take_while(|&&(loc, _)| loc == name).map(|&(_, e)| e).collect()
}

/// Whether the class of no object in `accesses` has a `name` that is found
/// before `::`. An object without a class ([expr.prim.id.dtor]) has no
/// members to find. An object of dependent type that is no site is the
/// current instantiation without a dependent base
/// (`Sema::member_class_def_only_site`): its members are the pattern's.
///
/// # Errors
/// [`RequalReason::ObjectClassLookup`] if one has the name,
/// [`RequalReason::NoEvidence`] if there is no access or a class is not known.
fn check_plain_objects(
    session: &RequalSession<'_, '_>,
    accesses: Vec<ExprId>,
    name: Symbol,
) -> Result<(), RequalReason> {
    let ast = session.ast;
    let mut known = !accesses.is_empty();
    for e in accesses {
        let node = ast.exprs.get(e);
        let (mut object, arrow) = if node.kind() == ExprKind::CXXPseudoDestructorExpr {
            let (object, arrow, _) = ast.exprs.pseudo_destructor(e);
            (object, arrow)
        } else {
            (ExprId::new(node.a()), node.has(ExprFlags::ARROW))
        };
        // The conversion to the member's class is no part of the object.
        while ast.exprs.get(object).kind() == ExprKind::ImplicitCastExpr
            && matches!(
                ast.exprs.cast_kind(object),
                CastKind::DerivedToBase | CastKind::UncheckedDerivedToBase
            )
        {
            object = ExprId::new(ast.exprs.get(object).a());
        }
        let ty = ast.exprs.get(object).ty();
        // With its sugar: only that says that `C<T>` is the class around it.
        let ty = if arrow { ast.types.pointee_sugared(ty) } else { Some(ty) };
        let Some(ty) = ty else {
            known = false;
            continue;
        };
        let Some(class) = ast.types.as_record(ty) else {
            known &= !ast.types.is_dependent(ty);
            continue;
        };
        known &= match ast.definition(class) {
            Some(class) => lacks_name(session, class, name)?,
            None => false,
        };
    }
    if known { Ok(()) } else { Err(RequalReason::NoEvidence) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::front_end::{FrontEndOptions, run_front_end};
    use kiln_ast::decl::DeclKind;
    use kiln_ast::ns_lookup::NsCounterfactual;
    use kiln_ast::written_refs::DefOnlyObject;

    /// Runs `check` on the session of the program `src`.
    fn with_session(label: &str, src: &str, check: impl Fn(&RequalSession<'_, '_>) + Sync) {
        let dir = std::env::temp_dir().join(format!("kiln-object-{label}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.cpp");
        std::fs::write(&path, src).unwrap();
        let args = ["-std=c++20", "-fsyntax-only", path.to_str().unwrap()].map(str::to_owned);
        let opts =
            FrontEndOptions { written_refs: true, pp_record: true, ..FrontEndOptions::default() };
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let record = fe.pp.record().unwrap();
            check(&RequalSession::new(fe.ast, fe.sm, record, &NsCounterfactual::NONE));
        })
        .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
    }

    /// The returned location is used to step back again. It must point
    /// to the start of the token's run, including a leading splice.
    #[test]
    fn the_token_before_a_qualifier_starts_at_its_splice() {
        let src = "namespace lib { int f(); }\n\
                   #define CALL return \\\n+ lib::f()\n\
                   int g() { CALL; }\n";
        with_session("spliced-before", src, |s| {
            let (_, row) = s.ast.written_refs.iter().find(|(_, r)| r.role == RefRole::Nns).unwrap();
            let (at, kind) = token_before(s, row.range.lo).unwrap();
            assert_eq!(kind, TokKind::Punct(Punct::Plus));
            assert_eq!(s.sm.offset_of(at).unwrap().1 as usize, src.find('\\').unwrap());
        });
    }

    /// No program is known to lead here with an unknown base: the callers
    /// refuse a dependent one before, and Sema drops an invalid one.
    #[test]
    fn a_class_with_an_unknown_base_does_not_lack_a_name() {
        let src = "\
struct None {};
struct Has { struct acme {}; };
template <class T> struct Unknown : T {};
template <class T> struct Behind { struct Mid : Unknown<T> {}; struct Inner : Mid {}; };
template <class T> struct Hides : T { struct acme {}; };
template <class T> struct Known : None {};
";
        with_session("base", src, |session| {
            let ast = session.ast;
            let asked = |class: &str| {
                let class = DeclName::ident(ast.symbols().intern(class));
                let class = ast.decls.ids().find(|&d| {
                    let d = ast.decls.get(d);
                    d.kind() == DeclKind::CXXRecord && d.name() == class
                });
                let class = ast.definition(class.unwrap()).unwrap();
                lacks_name(session, class, ast.symbols().intern("acme"))
            };
            let found = Err(RequalReason::ObjectClassLookup);
            assert_eq!(asked("None"), Ok(true));
            assert_eq!(asked("Known"), Ok(true));
            assert_eq!(asked("Has"), found);
            assert_eq!(asked("Hides"), found);
            assert_eq!(asked("Unknown"), Ok(false));
            assert_eq!(asked("Inner"), Ok(false));
        });
    }

    /// No program is known to lead here with an unknown base of a class of the
    /// template: the recorder makes the site `replaceable` too, or a gap.
    #[test]
    fn a_class_whose_bases_are_not_known_is_open() {
        let site = |dependent_base| {
            let object = DefOnlyObject { site: DefOnlySite::TemplatedClass, dependent_base };
            ObjectSite::new(object, false, ObjectSiteForm::Name)
        };
        assert!(is_open(&site(DependentBaseAnswer::Unknown)));
        assert!(is_open(&site(DependentBaseAnswer::Yes)));
        assert!(!is_open(&site(DependentBaseAnswer::No)));
    }

    /// No program is known to lead here with an object of dependent type but
    /// the current instantiation: such an object has a site.
    #[test]
    fn the_class_of_an_object_of_dependent_type_is_not_known() {
        let src = "\
struct B { int m(); };
template <class T> int f(T t) { return t.B::m(); }
template <class T> struct C : B { int g() { return this->B::m(); } };
";
        with_session("type", src, |session| {
            let exprs = &session.ast.exprs;
            let asked = |this: bool| {
                let access =
                    (1..=u32::try_from(exprs.len()).unwrap()).map(ExprId::new).find(|&e| {
                        let n = exprs.get(e);
                        n.kind() == ExprKind::CXXDependentScopeMemberExpr && !this
                            || n.kind() == ExprKind::MemberExpr && this
                    });
                let name = session.ast.symbols().intern("acme");
                check_plain_objects(session, vec![access.unwrap()], name)
            };
            assert_eq!(asked(true), Ok(()));
            assert_eq!(asked(false), Err(RequalReason::NoEvidence));
        });
    }
}
