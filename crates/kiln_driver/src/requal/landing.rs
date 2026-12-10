//! Placement certificates (KM-3, spec/ast.md "Namespace qualifier edits at
//! a written site", design note docs/design/wp-5025-placement-certificates.md):
//! an edit of a name written in macro argument text or in a replacement list
//! is certified at the written site and at every landing of those bytes, or
//! refused whole.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use kiln_ast::ns_lookup::NsRef;
use kiln_ast::written_refs::{QualLink, WrittenRefId};
use kiln_lex::{Lexer, Punct, TokFlags, TokKind, Token};
use kiln_pp::{
    Carried, DeliveredBefore, ExpIx, Fate, NoWritten, Place, PpRecordScope, RecordFlags, Written,
};
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use super::{RequalReason, RequalSession, check_root_boundary, check_spelling, is_live};
use crate::placement::precedes_line_splice;

/// Why one landing of a macro-written edit is refused
/// ([`RequalReason::Landing`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LandingReason {
    /// The unit has no full preprocessing record (off, or `Structure`).
    NoRecord,
    /// The record was restored (a PCH prefix's logs are not carried).
    Restored,
    /// The record lacks the data: a gap, a regrouped invocation, bytes
    /// outside every source file, or a token it does not know.
    Unrecorded,
    /// A copy of the bytes was stringized.
    Stringized,
    /// A copy of the bytes was joined by `##`, or the edit's own token is
    /// one `##` made.
    Pasted,
    /// A copy of the bytes is substituted nowhere.
    Dropped,
    /// A copy of the bytes is a macro invocation's name or punctuation.
    Invoked,
    /// A directive consumed a copy of the bytes, or the bytes meet one.
    Directive,
    /// The position put no token into an expansion's result.
    Empty,
    /// A forwarded copy was not followed to a certified end.
    ForwardUnended,
    /// No written row starts at the landing.
    NoLandingRow,
    /// The landing's row edits other bytes or certifies another path.
    LandingDiffers,
}

/// The token the client received just before a landing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Before {
    /// The token written just before the site in the same argument or
    /// replacement list (checked at the site).
    Site,
    /// The last token of the previous delivered run, lexed at its spelling.
    Token {
        /// The received location.
        at: Loc,
        /// Its kind (`Unknown` when it cannot be lexed).
        kind: TokKind,
    },
    /// The landing is the unit's first delivered token.
    Start,
}

/// One copy of the edited bytes that the client received, or a copy that
/// went elsewhere (refused).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landing {
    /// The received location (invalid for a copy that was not delivered).
    pub at: Loc,
    /// The expansion of the definition a replacement-list site belongs to.
    pub exp: Option<ExpIx>,
    /// The written row starting at `at`.
    pub row: Option<WrittenRefId>,
    /// The token received before `at` (`None`: not delivered).
    pub before: Option<Before>,
    /// The landing's verdict.
    pub verdict: Result<(), RequalReason>,
}

/// The certificate of an edit whose bytes are one run of argument text or
/// of a replacement list ([`placement_certificate`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacementCertificate {
    /// The bytes the edit rewrites.
    pub site: Written,
    /// Every copy of those bytes, in preprocessing order.
    pub landings: Vec<Landing>,
}

impl PlacementCertificate {
    /// `Ok` when every landing is certified, else the first refusal in
    /// landing order.
    ///
    /// # Errors
    /// The first refused landing's reason.
    pub fn admissible(&self) -> Result<(), RequalReason> {
        self.landings.iter().try_for_each(|l| l.verdict)
    }
}

/// Builds the placement certificate of the respelling `respell_admissible`
/// checks for `row` (KM-3): the edit extent is written in macro argument
/// text or a replacement list, and the boundary rules and the row's own
/// query hold at the site and at every landing.
///
/// # Errors
/// The edit starts in file text or the name ends there
/// (`UnsupportedForm`), it straddles argument and
/// body text (`InsideMacroInvocation`), or the site cannot be certified.
pub fn placement_certificate(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
) -> Result<PlacementCertificate, RequalReason> {
    let edit = edit_extent(session, row, replaced).ok_or(RequalReason::UnsupportedForm)?;
    let range = session.ast.written_refs.get(row).range;
    if edit.span.lo.is_file() || range.lo.is_file() || range.hi.is_file() {
        return Err(RequalReason::UnsupportedForm);
    }
    let _mode = MacroMode::enter(session);
    certificate(session, &edit, (replaced, target, rooted, true))
}

/// The memo key of a certificate: site bytes, replaced, target, rooted,
/// declarative.
pub(super) type CertKey = ((kiln_source::FileId, u32, u32), u8, NsRef, bool, bool);

/// Per-session KM-3 state.
#[derive(Default)]
pub(super) struct LandingState {
    /// Nesting depth of certified queries: inside one, a row written in a
    /// macro is read from its rows, not refused.
    depth: Cell<u32>,
    certificates:
        std::cell::RefCell<HashMap<CertKey, Option<Result<PlacementCertificate, RequalReason>>>>,
    queries: std::cell::RefCell<HashMap<QueryKey, QueryResult>>,
    /// Rows by the received location their written name starts at.
    starts: std::cell::OnceCell<HashMap<Loc, Vec<(WrittenRefId, usize)>>>,
}

type QueryResult = Result<Vec<Symbol>, RequalReason>;
/// A landing row's query: row, replaced, target, rooted, declarative.
type QueryKey = (WrittenRefId, u8, NsRef, bool, bool);

impl LandingState {
    pub(super) fn active(&self) -> bool {
        self.depth.get() > 0
    }
}

/// Keeps macro-written rows readable while a certified query runs.
pub(super) struct MacroMode<'s>(&'s Cell<u32>);

impl<'s> MacroMode<'s> {
    fn enter(session: &'s RequalSession<'_, '_>) -> Self {
        let depth = &session.landing.depth;
        depth.set(depth.get() + 1);
        Self(depth)
    }
}

impl Drop for MacroMode<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

/// The edit extent `E` of a respelling of `id` replacing `replaced`
/// components: from the leading `::` (or the first component) through the
/// first kept token, as received.
pub(super) struct EditExtent {
    pub(super) span: Span,
    /// The original spelling has a leading `::`.
    pub(super) rooted: bool,
    /// The components and the terminal, leader first.
    depth: usize,
}

pub(super) fn edit_extent(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
) -> Option<EditExtent> {
    let refs = &session.ast.written_refs;
    if id.index() >= refs.len() {
        return None;
    }
    let mut chain = vec![id];
    let mut current = id;
    let rooted = loop {
        match refs.get(current).qualifier.link() {
            QualLink::None => break false,
            QualLink::Global => break true,
            QualLink::Entry(q) if q.index() < current.index() && chain.len() < 256 => {
                chain.push(q);
                current = q;
            }
            _ => return None,
        }
    };
    chain.reverse();
    let lo = if rooted { refs.global_colon(chain[0])? } else { refs.get(chain[0]).range.lo };
    let kept = refs.get(*chain.get(usize::from(replaced))?);
    Some(EditExtent { span: Span::new(lo, kept.range.hi), rooted, depth: chain.len() })
}

/// Certifies a macro-written edit of `id` for the query `check_spelling`
/// runs (`declarative`). File-text edits and queries already inside a
/// certified one return a guard only; a refused certificate refuses.
pub(super) fn certify<'s>(
    session: &'s RequalSession<'_, '_>,
    id: WrittenRefId,
    (replaced, target, rooted, declarative): (u8, NsRef, bool, bool),
) -> Result<Option<MacroMode<'s>>, RequalReason> {
    if session.landing.active() {
        return Ok(Some(MacroMode::enter(session)));
    }
    let Some(edit) = edit_extent(session, id, replaced) else { return Ok(None) };
    // Today's path answers for file text and for a name that starts or
    // ends in file text (`OWNER::get` with `OWNER` a macro).
    let range = session.ast.written_refs.get(id).range;
    if edit.span.lo.is_file() || range.lo.is_file() || range.hi.is_file() {
        return Ok(None);
    }
    let mode = MacroMode::enter(session);
    certificate(session, &edit, (replaced, target, rooted, declarative))?.admissible()?;
    Ok(Some(mode))
}

fn written_refusal(error: NoWritten) -> RequalReason {
    match error {
        NoWritten::Mixed => RequalReason::InsideMacroInvocation,
        NoWritten::Made => RequalReason::Landing(LandingReason::Pasted),
        NoWritten::Directive => RequalReason::Landing(LandingReason::Directive),
        NoWritten::NotAFile | NoWritten::Regrouped | NoWritten::Unknown => {
            RequalReason::Landing(LandingReason::Unrecorded)
        }
    }
}

/// The record mode KM-3 needs, checked before any work.
fn check_record(session: &RequalSession<'_, '_>) -> Result<(), RequalReason> {
    use LandingReason as L;
    let pp = session.pp;
    if pp.scope() != PpRecordScope::Full {
        return Err(RequalReason::Landing(L::NoRecord));
    }
    let gaps = pp.gaps();
    if gaps.contains(RecordFlags::RESTORED) {
        return Err(RequalReason::Landing(L::Restored));
    }
    if gaps.contains(RecordFlags::TRUNCATED) || gaps.contains(RecordFlags::LOC_SPACE_EXHAUSTED) {
        return Err(RequalReason::Landing(L::Unrecorded));
    }
    Ok(())
}

fn certificate(
    session: &RequalSession<'_, '_>,
    edit: &EditExtent,
    query: (u8, NsRef, bool, bool),
) -> Result<PlacementCertificate, RequalReason> {
    check_record(session)?;
    let site = session.pp.written_range(session.sm, edit.span).map_err(written_refusal)?;
    if site.place == Place::File {
        return Err(RequalReason::InsideMacroInvocation);
    }
    let (replaced, target, rooted, declarative) = query;
    let key = ((site.file, site.lo, site.hi), replaced, target, rooted, declarative);
    if let Some(done) = session.landing.certificates.borrow().get(&key) {
        return done.clone().unwrap_or(Err(RequalReason::NoEvidence));
    }
    session.landing.certificates.borrow_mut().insert(key, None);
    let result = build(session, edit, site, query);
    session.landing.certificates.borrow_mut().insert(key, Some(result.clone()));
    result
}

fn build(
    session: &RequalSession<'_, '_>,
    edit: &EditExtent,
    site: Written,
    (replaced, target, rooted, declarative): (u8, NsRef, bool, bool),
) -> Result<PlacementCertificate, RequalReason> {
    use LandingReason as L;
    let sm = session.sm;
    let pp = session.pp;
    // `w`: the site's first written token, in its live file instance.
    let w = sm.spelling_loc(edit.span.lo);
    if sm.offset_of(w) != Some((site.file, site.lo)) {
        return Err(RequalReason::Landing(L::Unrecorded));
    }
    let path = session
        .edited_lookup()?
        .path(target)
        .map_err(|_| RequalReason::NoEvidence)?
        .ok_or(RequalReason::UnsupportedForm)?;
    check_site(session, &site, w, (edit.rooted != rooted, rooted), &path)?;
    let mut landings = Vec::new();
    for (exp, fate) in pp.fates(sm, w) {
        let refused = |reason| Landing {
            at: Loc::INVALID,
            exp,
            row: None,
            before: None,
            verdict: Err(RequalReason::Landing(reason)),
        };
        landings.push(match fate {
            Fate::Delivered { at } => Landing { at, exp, row: None, before: None, verdict: Ok(()) },
            Fate::Stringized { .. } => refused(L::Stringized),
            Fate::Pasted { .. } => refused(L::Pasted),
            Fate::Dropped { .. } => refused(L::Dropped),
            Fate::Invoked { .. } => refused(L::Invoked),
            Fate::Directive { .. } => refused(L::Directive),
            Fate::Unrecorded => refused(L::Unrecorded),
        });
    }
    if landings.is_empty() {
        landings = chain_operand_landings(session, &site);
    }
    let mut first_path: Option<Vec<Symbol>> = None;
    for landing in &mut landings {
        if landing.verdict.is_err() {
            continue;
        }
        let at = landing.at;
        let before = match pp.delivered_before(sm, at) {
            Some(DeliveredBefore::Run) => Before::Site,
            Some(DeliveredBefore::Token(prev)) => Before::Token {
                at: prev,
                kind: lex_at(session, prev).map_or(TokKind::Unknown, |t| t.kind),
            },
            Some(DeliveredBefore::Start) => Before::Start,
            None => {
                landing.verdict = Err(RequalReason::Landing(L::Unrecorded));
                continue;
            }
        };
        landing.before = Some(before);
        landing.verdict =
            check_landing(session, at, before, (edit.rooted != rooted, rooted), &path).and_then(
                |()| {
                    let row = landing_row(session, at, edit.depth)?;
                    landing.row = Some(row);
                    let own = edit_extent(session, row, replaced)
                        .ok_or(RequalReason::Landing(L::LandingDiffers))?;
                    let bytes = pp
                        .written_range(sm, own.span)
                        .map_err(|_| RequalReason::Landing(L::LandingDiffers))?;
                    if (bytes.file, bytes.lo, bytes.hi) != (site.file, site.lo, site.hi) {
                        return Err(RequalReason::Landing(L::LandingDiffers));
                    }
                    let got = landing_query(session, row, (replaced, target, rooted, declarative))?;
                    match &first_path {
                        Some(p) if *p != got => Err(RequalReason::Landing(L::LandingDiffers)),
                        Some(_) => Ok(()),
                        None => {
                            first_path = Some(got);
                            Ok(())
                        }
                    }
                },
            );
    }
    if landings.is_empty() {
        return Err(RequalReason::Landing(L::Unrecorded));
    }
    Ok(PlacementCertificate { site, landings })
}

/// The rules at the written site, once: `TriviaInExtent` on the site
/// bytes, `QualifierGlues` on the written neighbours when the root
/// changes, `QualifierIsMacro` at the site. The file instance must be the
/// unique live one (every landing comes from it).
fn check_site(
    session: &RequalSession<'_, '_>,
    site: &Written,
    w: Loc,
    (root_changes, adding): (bool, bool),
    path: &[Symbol],
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let sm = session.sm;
    let opts = session.ast.placement_lex_options.ok_or(R::NoEvidence)?;
    let index = session.source_index()?;
    let sources = index.sources.files.get(&site.file).ok_or(R::NoEvidence)?;
    let base = Loc::from_raw(w.to_raw() - site.lo);
    let mut live = sources.instances.iter().copied().filter(|&b| {
        !sm.is_snapshot_prefix_loc(b) && !sm.is_partial_entry(b) && is_live(sm, session.pp, b, w)
    });
    if sources.precompiled || live.next() != Some(base) || live.next().is_some() {
        return Err(R::NoEvidence);
    }
    let bytes = sm.text(site.file).get(site.lo as usize..site.hi as usize).ok_or(R::NoEvidence)?;
    if bytes
        .match_indices(['\r', '\n'])
        .any(|(o, _)| precedes_line_splice(bytes, o, opts.trigraphs))
    {
        return Err(R::TriviaInExtent);
    }
    let mut lexer =
        Lexer::new_in_range(sm, session.ast.symbols(), site.file, site.lo..site.hi, base, opts);
    lexer.set_record_comments(true);
    lexer.set_keep_comments(false);
    while lexer.next().kind != TokKind::Eof {}
    if !lexer.take_comments().is_empty() {
        return Err(R::TriviaInExtent);
    }
    if root_changes {
        match site.place {
            Place::Arg { .. } => check_root_boundary(session, w, w, adding)?,
            Place::Body { def, toks: (first, _) } => {
                body_boundary(session, def, first, base, adding)?;
            }
            Place::File => return Err(R::InsideMacroInvocation),
        }
    }
    for &component in path {
        match session.ast.macro_state_at(component, w) {
            Some(MacroState::Defined(_)) => return Err(R::QualifierIsMacro(component)),
            Some(MacroState::Undefined) => {}
            None => return Err(R::NoEvidence),
        }
    }
    Ok(())
}

/// `QualifierGlues` at a replacement-list site: the previous body token on
/// the define line (body token 0 follows the macro name or `)`, which an
/// added or removed `::` never joins).
fn body_boundary(
    session: &RequalSession<'_, '_>,
    def: kiln_pp::DefIx,
    first: u32,
    base: Loc,
    adding: bool,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let Some(prev_tok) = first.checked_sub(1) else { return Ok(()) };
    // A parameter use before it is replaced at each landing, whose
    // received predecessor is checked there.
    let params = session.pp.param_locs(def).len();
    if (0..params).any(|p| session.pp.param_uses(def, p).iter().any(|u| u.tok == prev_tok)) {
        return Ok(());
    }
    let sm = session.sm;
    let bytes = session.pp.body_tokens(sm, def, prev_tok, first).ok_or(R::NoEvidence)?;
    let opts = session.ast.placement_lex_options.ok_or(R::NoEvidence)?;
    let mut lexer =
        Lexer::new_in_range(sm, session.ast.symbols(), bytes.file, bytes.lo..bytes.hi, base, opts);
    lexer.set_keep_comments(false);
    let prev = lexer.next();
    let current = lexer.next();
    if current.kind == TokKind::Eof {
        return Err(R::NoEvidence);
    }
    let separated = current.has(TokFlags::LEADING_SPACE) || current.has(TokFlags::START_OF_LINE);
    boundary_table(session, Some(prev), separated, adding, false)
}

/// The rules at one landing whose `before` is not `Site`: `QualifierGlues`
/// on the received predecessor (only the parser's cases: the tokens are
/// already separate), always refused after `::`, `.`, `->`, `~` or
/// `template`; `QualifierIsMacro` where rescan ran.
fn check_landing(
    session: &RequalSession<'_, '_>,
    at: Loc,
    before: Before,
    (root_changes, adding): (bool, bool),
    path: &[Symbol],
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if let Before::Token { at: prev, kind } = before {
        let token = Token { kind, span: Span::new(prev, prev), flags: TokFlags::default() };
        let always = match kind {
            TokKind::Punct(Punct::ColonColon | Punct::Period | Punct::Arrow | Punct::Tilde) => true,
            TokKind::Identifier(word) => word.as_str(session.ast.symbols()) == "template",
            _ => false,
        };
        if always {
            return Err(R::QualifierGlues);
        }
        if root_changes {
            boundary_table(session, Some(token), true, adding, true)?;
        }
    }
    let rescan = session.sm.expansion_loc(at);
    for &component in path {
        match session.ast.macro_state_at(component, rescan) {
            Some(MacroState::Defined(_)) => return Err(R::QualifierIsMacro(component)),
            Some(MacroState::Undefined) => {}
            None => return Err(R::NoEvidence),
        }
    }
    Ok(())
}

/// The `QualifierGlues` table of [`check_root_boundary`] on a known
/// predecessor. `landing`: the predecessor was delivered from elsewhere,
/// so only the parser's cases apply (no lexical joining, a delivered
/// keyword is no macro).
pub(super) fn boundary_table(
    session: &RequalSession<'_, '_>,
    prev: Option<Token>,
    separated: bool,
    adding: bool,
    landing: bool,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if !adding && (separated || landing) {
        return Ok(());
    }
    let Some(prev) = prev else { return Ok(()) };
    if !adding {
        return match prev.kind {
            TokKind::Identifier(_)
            | TokKind::PpNumber
            | TokKind::CharLit(_)
            | TokKind::StringLit(_)
            | TokKind::RawStringLit(_) => Err(R::QualifierGlues),
            TokKind::Other(_) | TokKind::Unknown => Err(R::NoEvidence),
            _ => Ok(()),
        };
    }
    match prev.kind {
        TokKind::Punct(Punct::Greater | Punct::GreaterGreater | Punct::RParen) => {
            Err(R::QualifierGlues)
        }
        TokKind::Punct(Punct::Colon | Punct::ColonColon) if !separated && !landing => {
            Err(R::QualifierGlues)
        }
        TokKind::Identifier(word) if super::is_root_keyword(word.as_str(session.ast.symbols())) => {
            Ok(())
        }
        TokKind::Identifier(_) => Err(R::QualifierGlues),
        TokKind::Other(_) | TokKind::Unknown => Err(R::NoEvidence),
        _ => Ok(()),
    }
}

/// The token spelled at `at`'s spelling location (scratch text for a made
/// token).
pub(super) fn lex_at(session: &RequalSession<'_, '_>, at: Loc) -> Option<Token> {
    let sm = session.sm;
    let spelling = sm.spelling_loc(at);
    let (file, lo) = sm.offset_of(spelling)?;
    let hi = sm.file_len(file)?;
    let opts = session.ast.placement_lex_options?;
    let base = Loc::from_raw(spelling.to_raw() - lo);
    let mut lexer = Lexer::new_in_range(sm, session.ast.symbols(), file, lo..hi, base, opts);
    lexer.set_keep_comments(false);
    let token = lexer.next();
    (token.kind != TokKind::Eof).then_some(token)
}

/// The written row whose name starts at the landing and has `depth`
/// components (the queried row's), preferring the leader.
fn landing_row(
    session: &RequalSession<'_, '_>,
    at: Loc,
    depth: usize,
) -> Result<WrittenRefId, RequalReason> {
    let starts = session.landing.starts.get_or_init(|| {
        let mut map: HashMap<Loc, Vec<(WrittenRefId, usize)>> = HashMap::new();
        let refs = &session.ast.written_refs;
        for (id, row) in refs.iter() {
            if row.range.lo.is_file() || refs.is_dtor_companion(id) {
                continue;
            }
            if let Some(edit) = edit_extent(session, id, 0) {
                map.entry(edit.span.lo).or_default().push((id, edit.depth));
            }
        }
        map
    });
    starts
        .get(&at)
        .and_then(|rows| rows.iter().find(|&&(_, d)| d == depth))
        .map(|&(id, _)| id)
        .ok_or(RequalReason::Landing(LandingReason::NoLandingRow))
}

/// The landing row's own query, memoized, inside the certified mode (so it
/// builds no certificate of its own).
fn landing_query(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    (replaced, target, rooted, declarative): (u8, NsRef, bool, bool),
) -> QueryResult {
    let key = (row, replaced, target, rooted, declarative);
    if let Some(done) = session.landing.queries.borrow().get(&key) {
        return done.clone();
    }
    let result = check_spelling(session, row, replaced, target, rooted, declarative);
    session.landing.queries.borrow_mut().insert(key, result.clone());
    result
}

/// KM-4 for a site KM-1 leaves without fates (a `##` chain's plain first
/// operand): one answer per expansion, `Forwarded` followed to its end.
fn chain_operand_landings(session: &RequalSession<'_, '_>, site: &Written) -> Vec<Landing> {
    let Place::Body { def, toks: (tok, _) } = site.place else { return Vec::new() };
    let pp = session.pp;
    let sm = session.sm;
    if !pp.carried_positions(def).contains(&tok) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (exp, carried) in pp.carried(sm, def, tok) {
        let mut ends = Vec::new();
        follow_carried(
            carried,
            &|x, a| {
                let d = pp.exp(x).def;
                pp.param_uses(d, a as usize)
                    .into_iter()
                    .flat_map(|u| pp.carried(sm, d, u.tok).filter(|&(e, _)| e == x).map(|(_, c)| c))
                    .collect()
            },
            &mut ends,
        );
        out.extend(ends.into_iter().map(|end| match end {
            Ok(at) => Landing { at, exp: Some(exp), row: None, before: None, verdict: Ok(()) },
            Err(reason) => Landing {
                at: Loc::INVALID,
                exp: Some(exp),
                row: None,
                before: None,
                verdict: Err(RequalReason::Landing(reason)),
            },
        }));
    }
    out
}

/// The most forwarding levels followed before `ForwardUnended`.
const MAX_FORWARDS: usize = 256;

/// Follows one KM-4 answer to its ends: `Delivered` is a landing, any
/// other answer is refused by name, and `Forwarded{exp, arg}` continues
/// through `uses(exp, arg)`, the answers of each use of `arg` in `exp`'s
/// definition for `exp`, level by level. No use, no answer or a revisit is
/// `ForwardUnended`.
pub(super) fn follow_carried(
    start: Carried,
    uses: &dyn Fn(ExpIx, u32) -> Vec<Carried>,
    out: &mut Vec<Result<Loc, LandingReason>>,
) {
    use LandingReason as L;
    let mut seen = HashSet::new();
    let mut todo = vec![start];
    while let Some(c) = todo.pop() {
        out.push(match c {
            Carried::Delivered { first, .. } => Ok(first),
            Carried::Empty => Err(L::Empty),
            Carried::Dropped { .. } => Err(L::Dropped),
            Carried::Stringized { .. } => Err(L::Stringized),
            Carried::Pasted { .. } => Err(L::Pasted),
            Carried::Invoked { .. } => Err(L::Invoked),
            Carried::Directive { .. } => Err(L::Directive),
            Carried::Unrecorded => Err(L::Unrecorded),
            Carried::Forwarded { exp, arg } => {
                let next = uses(exp, arg);
                if next.is_empty() || !seen.insert((exp, arg)) || seen.len() > MAX_FORWARDS {
                    Err(L::ForwardUnended)
                } else {
                    todo.extend(next.into_iter().rev());
                    continue;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(n: u32) -> Loc {
        Loc::from_raw(n)
    }

    #[test]
    fn forwarded_answers_are_followed_to_their_ends() {
        use LandingReason as L;
        let x = ExpIx::from_index(1);
        let fwd = Carried::Forwarded { exp: x, arg: 0 };
        let mut out = Vec::new();
        // One level: two uses, one delivered and one pasted.
        follow_carried(
            fwd,
            &|_, _| {
                vec![Carried::Delivered { first: at(7), count: 1 }, Carried::Pasted { made: at(9) }]
            },
            &mut out,
        );
        assert_eq!(out, [Ok(at(7)), Err(LandingReason::Pasted)]);
        // No use answers: unended.
        out.clear();
        follow_carried(fwd, &|_, _| Vec::new(), &mut out);
        assert_eq!(out, [Err(LandingReason::ForwardUnended)]);
        // A chain that comes back to itself: unended.
        out.clear();
        follow_carried(fwd, &|e, a| vec![Carried::Forwarded { exp: e, arg: a }], &mut out);
        assert_eq!(out, [Err(LandingReason::ForwardUnended)]);
        // Every other answer is refused by name.
        out.clear();
        for c in [
            Carried::Empty,
            Carried::Dropped { exp: x },
            Carried::Stringized { made: at(3) },
            Carried::Invoked { exp: x },
            Carried::Directive { exp: x },
            Carried::Unrecorded,
        ] {
            follow_carried(c, &|_, _| Vec::new(), &mut out);
        }
        assert_eq!(
            out,
            [L::Empty, L::Dropped, L::Stringized, L::Invoked, L::Directive, L::Unrecorded].map(Err)
        );
    }
}
