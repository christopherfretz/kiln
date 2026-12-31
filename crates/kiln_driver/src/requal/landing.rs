//! Placement certificates (KM-3, spec/ast.md "Namespace qualifier edits at
//! a written site", design note docs/design/wp-5025-placement-certificates.md):
//! an edit of a name written in macro argument text or in a replacement list
//! is certified at the written site and at every landing of those bytes, or
//! refused whole.

use std::cell::{Cell, OnceCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclKind, NamespaceData};
use kiln_ast::decl_order::token_cmp;
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::NsRef;
use kiln_ast::written_refs::{QualLink, RefRole, WrittenRefId};
use kiln_lex::{Lexer, Punct, TokFlags, TokKind, Token, skip_line_splices};
use kiln_parse::keywords::alternative_token;
use kiln_pp::{
    Carried, DefEnd, DefIx, DefSource, DeliveredBefore, ExpIx, Fate, MadeKind, NoWritten, Origin,
    Place, PpRecordScope, RecordFlags, StackKind, Written,
};
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use super::object_lookup::{self, Mode};
use super::{
    RequalReason, RequalSession, check_root_boundary, check_spelling, is_live, macro_state,
};
use crate::placement::precedes_line_splice;

mod decay;
pub use decay::{
    HoldersInexactReason, StringizedHolder, StringizedHolders, StringizedKind,
    stringized_literal_holders, stringized_literal_holders_at, stringized_literal_kind,
    stringized_literal_kind_in,
};
mod header;
pub(super) use header::HeaderPlan;
pub use header::RenamedHeader;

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
    /// No proof of a direct runtime decay for this delivered literal.
    StringizedUnknown,
    /// The array bound of this delivered literal can be observed.
    LengthObserved,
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
    /// No written row starts at the landing.
    NoLandingRow,
    /// The landing's row edits other bytes or certifies another path.
    LandingDiffers,
    /// An added component is spelled like a parameter of the definition
    /// whose replacement list holds the site (`__VA_ARGS__` and
    /// `__VA_OPT__` included): every expansion would substitute for it.
    QualifierIsParameter,
    /// The edited definition redefines its macro, or a later definition
    /// redefines it, without an `#undef` between: the two replacement
    /// lists must stay identical ([cpp.replace.general]/2).
    MacroRedefined,
    /// A declaration or using-directive written earlier in the same macro
    /// expansion could change the name's lookup, which runs at the
    /// expansion's location where it is not yet visible.
    EarlierInExpansion,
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

/// One copy of the edited bytes and the evidence for its disposition.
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
    /// The stringized literal's location. An ordinary certificate gives
    /// the made token. The stringized argument query gives the delivered
    /// location.
    pub stringized_at: Option<Loc>,
    /// The delivered literal's use in a stringized argument certificate.
    /// Ordinary certificates and nonliteral landings leave this absent.
    pub stringized_kind: Option<StringizedKind>,
    /// The landing's verdict, including the literal-use check when requested.
    pub verdict: Result<(), RequalReason>,
}

/// The `#define` whose replacement list holds an edit site, identified
/// independently of one unit's `FileId` and `Loc` numbering (WP-5418). A
/// client that requires the same definition in every unit compares these:
/// equal witnesses mean the same directive text at the same offset of the
/// same file (the same file as `#pragma once` sees it).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MacroDefinitionWitness {
    /// The canonical path of the file holding the `#define`: the path the
    /// unit's `SourceManager` identifies the buffer by (symlinks and `..`
    /// resolved, as for `#pragma once`), so two spellings of one file give
    /// the same path.
    pub path: PathBuf,
    /// The byte length of that file's text.
    pub file_len: u32,
    /// The content hash of that file's text
    /// (`kiln_source::hash::content_hash`, FNV-1a 64).
    pub file_hash: u64,
    /// The byte offset of the directive's `#` in the file.
    pub define_offset: u32,
    /// The byte offset of the macro name in the file.
    pub name_offset: u32,
    /// The content hash of the directive's text from the macro name
    /// through the end of its last line (the newline excluded): name,
    /// parameter list and replacement list, byte for byte, so whitespace,
    /// comments and line splices count.
    pub content_id: u64,
}

/// The certificate of an edit whose bytes are one run of argument text or
/// of a replacement list ([`placement_certificate`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacementCertificate {
    /// The bytes the edit rewrites.
    pub site: Written,
    /// The definition whose replacement list holds `site`; `None` for a
    /// site in argument text.
    pub definition: Option<MacroDefinitionWitness>,
    /// Every copy of those bytes, in preprocessing order.
    pub landings: Vec<Landing>,
    /// What [`Self::admissible`] says before the class of a member access's
    /// object is asked (spec/ast.md §18.16.10, WP-5770): a refusal here goes
    /// before those of the landings.
    pub before_object_lookup: Result<(), RequalReason>,
}

impl PlacementCertificate {
    /// `Ok` when every landing is certified, else the first refusal in
    /// landing order. Structural failures precede literal-use checks.
    ///
    /// # Errors
    /// The first refused landing's reason.
    pub fn admissible(&self) -> Result<(), RequalReason> {
        self.before_object_lookup?;
        // Keep structural failures (e.g. a pasted copy) ahead of the
        // opt-in classification of any delivered stringized copies.
        self.landings.iter().filter(|l| l.stringized_kind.is_none()).try_for_each(|l| l.verdict)?;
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
    let query = (replaced, target, rooted, true);
    object_lookup::settled_landings(session, || placement(session, row, query))
}

fn placement(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    (replaced, target, rooted, declarative): (u8, NsRef, bool, bool),
) -> Result<PlacementCertificate, RequalReason> {
    super::require_layout(session.ast)?;
    session.require_forwarder_admission()?;
    // A namespace prefix row answers as the member it qualifies, exactly
    // as `respell_admissible` does (WP-5418).
    let row = session.delegated_nns_row(row, declarative).unwrap_or(row);
    let edit = edit_extent(session, row, replaced).ok_or(RequalReason::UnsupportedForm)?;
    let range = session.ast.written_refs.get(row).range;
    if edit.span.lo.is_file() || range.lo.is_file() || range.hi.is_file() {
        return Err(RequalReason::UnsupportedForm);
    }
    let _mode = MacroMode::enter(session);
    certificate(session, &edit, (replaced, target, rooted, declarative), None)
}

/// Certifies ordinary landings and requires a direct runtime decay at
/// every delivered stringized copy. The caller remains responsible for
/// the effect of changing the runtime message contents.
///
/// # Errors
/// The edit fails a site or landing check. Use
/// [`stringized_argument_certificate`] to inspect individual refusals.
pub fn respell_stringized_argument_admissible(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
) -> Result<(Vec<Symbol>, PlacementCertificate), RequalReason> {
    super::require_layout(session.ast)?;
    object_lookup::settled(session, || {
        let cert = stringized_argument_certificate(session, row, replaced, target, rooted)?;
        cert.admissible()?;
        let _mode = MacroMode::enter(session);
        let path = check_spelling(session, row, replaced, target, rooted, true, None)?;
        Ok((path, cert))
    })
}

/// Inspect the stringized copies of an argument before aggregating their
/// verdicts. A literal must be delivered exactly once ([cpp.stringize]).
/// The ordinary [`placement_certificate`] still refuses every such copy.
///
/// # Errors
/// The site cannot be certified or is outside argument text.
pub fn stringized_argument_certificate(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
) -> Result<PlacementCertificate, RequalReason> {
    super::require_layout(session.ast)?;
    let query = (replaced, target, rooted, true);
    object_lookup::settled_landings(session, || stringized_argument(session, row, query))
}

fn stringized_argument(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    query: (u8, NsRef, bool, bool),
) -> Result<PlacementCertificate, RequalReason> {
    let mut cert = placement(session, row, query)?;
    if !matches!(cert.site.place, Place::Arg { .. }) {
        return Err(RequalReason::UnsupportedForm);
    }
    if cert.landings.iter().any(|landing| landing.at.is_valid()) {
        for landing in &mut cert.landings {
            let Some(made) = landing.stringized_at.take() else { continue };
            let mut fates = session.pp.fates_of_made(session.sm, made);
            let first = fates.next();
            if let Some(Fate::Delivered { at }) = first
                && fates.len() == 0
            {
                landing.stringized_at = Some(at);
                let kind = stringized_literal_kind(session, at);
                landing.stringized_kind = Some(kind);
                landing.verdict = match kind {
                    StringizedKind::Decays => Ok(()),
                    StringizedKind::Deferred | StringizedKind::Unknown => {
                        Err(RequalReason::Landing(LandingReason::StringizedUnknown))
                    }
                    StringizedKind::LengthObserved => {
                        Err(RequalReason::Landing(LandingReason::LengthObserved))
                    }
                };
            } else {
                let reason = first
                    .into_iter()
                    .chain(fates)
                    .find_map(|fate| fate_end(fate).err())
                    .unwrap_or(LandingReason::Unrecorded);
                landing.verdict = Err(RequalReason::Landing(reason));
            }
        }
    }
    Ok(cert)
}

/// The memo key of a certificate: site bytes, replaced, target, rooted,
/// declarative, optional caller-proposed components, and whether the
/// object's class is asked.
pub(super) type CertKey =
    ((kiln_source::FileId, u32, u32), u8, NsRef, bool, bool, Option<Vec<Symbol>>, Mode);
/// The certificate, and whether a check of an object's class would refuse a
/// landing ([`object_lookup::State::watch`]).
type CertResult = (Result<PlacementCertificate, RequalReason>, bool);

/// Per-session KM-3 state.
#[derive(Default)]
pub(super) struct LandingState {
    literals: OnceCell<decay::Index>,
    per_holder: std::cell::RefCell<HashMap<DeclId, decay::HolderIndex>>,
    holders: OnceCell<Box<decay::LiteralHoldersIndex>>,
    call_op_classes: std::cell::RefCell<HashMap<DeclId, decay::CallOpFound>>,
    friends: OnceCell<decay::FriendIndex>,
    /// Nesting depth of certified queries: inside one, a row written in a
    /// macro is read from its rows, not refused.
    depth: Cell<u32>,
    certificates: std::cell::RefCell<HashMap<CertKey, Option<CertResult>>>,
    queries: std::cell::RefCell<HashMap<QueryKey, (QueryResult, bool)>>,
    /// Rows by the received location their written name starts at.
    starts: OnceCell<HashMap<Loc, Vec<(WrittenRefId, usize)>>>,
    /// Definitions linked to another by a redefinition (either side),
    /// also across `push_macro`/`pop_macro` ([`redefined_defs`]).
    redefined: OnceCell<HashSet<DefIx>>,
    /// Declarations written in a macro expansion, by the expansion's
    /// location: `(received location, declaration)`.
    in_expansions: OnceCell<HashMap<Loc, Vec<(Loc, DeclId)>>>,
    /// File content hashes for [`definition_witness`].
    file_hashes: std::cell::RefCell<HashMap<kiln_source::FileId, u64>>,
}

type QueryResult = Result<Vec<Symbol>, RequalReason>;
/// A landing row's query: row, replaced, target, rooted, declarative,
/// optional caller-proposed components, and whether the object's class is
/// asked.
type QueryKey = (WrittenRefId, u8, NsRef, bool, bool, Option<Vec<Symbol>>, Mode);

impl LandingState {
    pub(super) fn reset_lookup_memos(&mut self) {
        self.certificates.get_mut().clear();
        self.queries.get_mut().clear();
    }

    pub(super) fn active(&self) -> bool {
        self.depth.get() > 0
    }
}

/// Keeps macro-written rows readable while a certified query runs.
pub(super) struct MacroMode<'s>(&'s Cell<u32>);

impl<'s> MacroMode<'s> {
    pub(super) fn enter(session: &'s RequalSession<'_, '_>) -> Self {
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
/// first kept token, as received. The plain prefix alone can be used for an
/// edit that keeps a pasted terminal.
pub(super) struct EditExtent {
    pub(super) span: Span,
    /// The kept terminal when the edit replaces every qualifier component.
    kept_terminal: Option<Loc>,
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
    let kept_terminal =
        (replaced != 0 && usize::from(replaced) + 1 == chain.len() && kept.role != RefRole::Nns)
            .then_some(kept.range.lo);
    Some(EditExtent {
        span: Span::new(lo, kept.range.hi),
        kept_terminal,
        rooted,
        depth: chain.len(),
    })
}

/// Certifies a macro-written edit of `id` for the query `check_spelling`
/// runs (`declarative`). File-text edits and queries already inside a
/// certified one return a guard only; a refused certificate refuses.
pub(super) fn certify<'s>(
    session: &'s RequalSession<'_, '_>,
    id: WrittenRefId,
    (replaced, target, rooted, declarative): (u8, NsRef, bool, bool),
    proposed: Option<&[Symbol]>,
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
    certificate(session, &edit, (replaced, target, rooted, declarative), proposed)?.admissible()?;
    Ok(Some(mode))
}

pub(super) fn written_refusal(error: NoWritten) -> RequalReason {
    match error {
        NoWritten::Mixed => RequalReason::InsideMacroInvocation,
        NoWritten::Made => RequalReason::Landing(LandingReason::Pasted),
        NoWritten::Directive => RequalReason::Landing(LandingReason::Directive),
        NoWritten::NotAFile | NoWritten::Regrouped | NoWritten::Unknown => {
            RequalReason::Landing(LandingReason::Unrecorded)
        }
    }
}

fn written_site(session: &RequalSession<'_, '_>, edit: &EditExtent) -> Result<Written, NoWritten> {
    match session.pp.written_range(session.sm, edit.span) {
        Err(NoWritten::Made) => prefix_before_paste(session, edit).ok_or(NoWritten::Made),
        result => result.map(|site| with_leading_splices(session, site, edit.span.lo)),
    }
}

/// `site` with the line splices directly before the token at `first`, its
/// first one. A written range starts after them, but the token's location,
/// by which its fates are found and its text is lexed, is at the first of
/// them, and a certificate refuses an extent with a splice.
pub(super) fn with_leading_splices(
    session: &RequalSession<'_, '_>,
    site: Written,
    first: Loc,
) -> Written {
    let sm = session.sm;
    let trigraphs = session.ast.placement_lex_options.is_some_and(|o| o.trigraphs);
    match sm.offset_of(sm.spelling_loc(first)) {
        Some((file, at))
            if file == site.file
                && at < site.lo
                && skip_line_splices(sm.text(file), at as usize, trigraphs) == site.lo as usize =>
        {
            Written { lo: at, ..site }
        }
        _ => site,
    }
}

/// The first kept token of `X::get_##N` has no editable source bytes. Use
/// the delivered separator immediately before it, when both originate in
/// the same replacement list and the edited prefix is one plain run.
fn prefix_before_paste(session: &RequalSession<'_, '_>, edit: &EditExtent) -> Option<Written> {
    let (pp, sm) = (session.pp, session.sm);
    let terminal = edit.kept_terminal?;
    let Origin::Made { kind: MadeKind::Paste, exp: Some(exp), body: Some((first, _)), .. } =
        pp.origin(sm, terminal)
    else {
        return None;
    };
    let DeliveredBefore::Token(separator) = pp.delivered_before(sm, terminal)? else {
        return None;
    };
    let Origin::Body { exp: from, tok } = pp.origin(sm, separator) else {
        return None;
    };
    if exp != from || tok.checked_add(1) != Some(first) {
        return None;
    }
    let token = lex_at(session, separator)?;
    if token.kind != TokKind::Punct(Punct::ColonColon) {
        return None;
    }
    let len = sm.same_entry_distance(token.span.lo, token.span.hi)?;
    let end = separator.with_offset(len);
    sm.same_entry_distance(separator, end)?;
    let site = pp.written_range(sm, Span::new(edit.span.lo, end)).ok()?;
    let site = with_leading_splices(session, site, edit.span.lo);
    matches!(site.place, Place::Body { def, .. } if pp.exp(exp).def == def).then_some(site)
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
    proposed: Option<&[Symbol]>,
) -> Result<PlacementCertificate, RequalReason> {
    check_record(session)?;
    let site = written_site(session, edit).map_err(written_refusal)?;
    if site.place == Place::File {
        return Err(RequalReason::InsideMacroInvocation);
    }
    let (replaced, target, rooted, declarative) = query;
    let key = (
        (site.file, site.lo, site.hi),
        replaced,
        target,
        rooted,
        declarative,
        proposed.map(<[Symbol]>::to_vec),
        session.object_lookup.mode(),
    );
    if let Some(done) = session.landing.certificates.borrow().get(&key) {
        let Some((result, refused)) = done else { return Err(RequalReason::NoEvidence) };
        session.object_lookup.note(*refused);
        return result.clone();
    }
    session.landing.certificates.borrow_mut().insert(key.clone(), None);
    let done = session.object_lookup.watch(|| build(session, edit, site, query, proposed));
    session.landing.certificates.borrow_mut().insert(key, Some(done.clone()));
    done.0
}

fn build(
    session: &RequalSession<'_, '_>,
    edit: &EditExtent,
    site: Written,
    (replaced, target, rooted, declarative): (u8, NsRef, bool, bool),
    proposed: Option<&[Symbol]>,
) -> Result<PlacementCertificate, RequalReason> {
    use LandingReason as L;
    let sm = session.sm;
    let pp = session.pp;
    // `w`: the site's first written token, in its live file instance.
    let w = sm.spelling_loc(edit.span.lo);
    if sm.offset_of(w) != Some((site.file, site.lo)) {
        return Err(RequalReason::Landing(L::Unrecorded));
    }
    let path = super::spelling_path(session.edited_lookup()?, target, proposed)?;
    check_site(session, &site, w, (edit.rooted != rooted, rooted), &path)?;
    let definition = definition_witness(session, &site)?;
    let mut landings = Vec::new();
    for (exp, fate) in pp.fates(sm, w) {
        let refused = |reason, stringized_at| Landing {
            at: Loc::INVALID,
            exp,
            row: None,
            before: None,
            stringized_at,
            stringized_kind: None,
            verdict: Err(RequalReason::Landing(reason)),
        };
        landings.push(match fate_end(fate) {
            Ok(at) => Landing {
                at,
                exp,
                row: None,
                before: None,
                stringized_at: None,
                stringized_kind: None,
                verdict: Ok(()),
            },
            Err(reason) => {
                let stringized_at = match (site.place, fate) {
                    (Place::Arg { .. }, Fate::Stringized { made }) => Some(made),
                    _ => None,
                };
                refused(reason, stringized_at)
            }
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
        landing.verdict = check_landing(
            session,
            at,
            before,
            (edit.rooted != rooted, rooted),
            &path,
        )
        .and_then(|()| {
            let row = landing_row(session, at, edit.depth)?;
            landing.row = Some(row);
            let own = edit_extent(session, row, replaced)
                .ok_or(RequalReason::Landing(L::LandingDiffers))?;
            let bytes = written_site(session, &own)
                .map_err(|_| RequalReason::Landing(L::LandingDiffers))?;
            if (bytes.file, bytes.lo, bytes.hi) != (site.file, site.lo, site.hi) {
                return Err(RequalReason::Landing(L::LandingDiffers));
            }
            let got =
                landing_query(session, row, (replaced, target, rooted, declarative), proposed)?;
            match &first_path {
                Some(p) if *p != got => Err(RequalReason::Landing(L::LandingDiffers)),
                Some(_) => Ok(()),
                None => {
                    first_path = Some(got);
                    Ok(())
                }
            }
        });
    }
    if landings.is_empty() {
        return Err(RequalReason::Landing(L::Unrecorded));
    }
    Ok(PlacementCertificate { site, definition, landings, before_object_lookup: Ok(()) })
}

/// The witness of the definition whose replacement list holds `site`
/// (WP-5418): `None` for argument text. A replacement-list site refuses
/// with `Landing(Unrecorded)` unless the definition is a `#define` in a
/// file on disk with a canonical path, whose directive holds the site and
/// whose text is known (not `-D`, a predefine, a builtin or a restored
/// definition).
pub(super) fn definition_witness(
    session: &RequalSession<'_, '_>,
    site: &Written,
) -> Result<Option<MacroDefinitionWitness>, RequalReason> {
    let Place::Body { def, .. } = site.place else { return Ok(None) };
    let unknown = RequalReason::Landing(LandingReason::Unrecorded);
    let (sm, pp) = (session.sm, session.pp);
    if def.index() >= pp.defs().len() {
        return Err(unknown);
    }
    let d = pp.def(def);
    if !matches!(d.source, DefSource::File | DefSource::ForcedInclude) || d.def.is_builtin() {
        return Err(unknown);
    }
    let offset = |loc: Loc| {
        (loc.is_valid() && loc.is_file())
            .then(|| sm.offset_of(loc))
            .flatten()
            .filter(|&(file, _)| file == site.file)
            .map(|(_, offset)| offset)
    };
    let define_offset = offset(d.hash).ok_or(unknown)?;
    let name_offset = offset(d.def.span().lo).ok_or(unknown)?;
    let end = offset(d.end).ok_or(unknown)?;
    if !(define_offset < name_offset && name_offset < site.lo && site.hi <= end) {
        return Err(unknown);
    }
    let opened = sm.disk_path(site.file).ok_or(unknown)?;
    let path = sm.canonical_loaded_path(&opened).map_err(|_| unknown)?.to_path_buf();
    let text = sm.text(site.file);
    let file_len = u32::try_from(text.len()).map_err(|_| unknown)?;
    if sm.file_len(site.file) != Some(file_len) {
        return Err(unknown);
    }
    let directive = text.get(name_offset as usize..end as usize).ok_or(unknown)?;
    let file_hash = *session
        .landing
        .file_hashes
        .borrow_mut()
        .entry(site.file)
        .or_insert_with(|| kiln_source::hash::content_hash(text.as_bytes()));
    Ok(Some(MacroDefinitionWitness {
        path,
        file_len,
        file_hash,
        define_offset,
        name_offset,
        content_id: kiln_source::hash::content_hash(directive.as_bytes()),
    }))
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
    let live = unique_live_site(session, site.file, site.lo)?;
    if live != w {
        return Err(R::NoEvidence);
    }
    let base = Loc::from_raw(live.to_raw() - site.lo);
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
    if let Place::Body { def, .. } = site.place {
        check_definition(session, def, path)?;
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
        match macro_state(session.ast, component, w)? {
            Some(MacroState::Defined(_)) => return Err(R::QualifierIsMacro(component)),
            Some(MacroState::Undefined) => {}
            None => return Err(R::NoEvidence),
        }
    }
    Ok(())
}

/// Finds the unique live instance of the source bytes the edit would change.
fn unique_live_site(
    session: &RequalSession<'_, '_>,
    file: kiln_source::FileId,
    offset: u32,
) -> Result<Loc, RequalReason> {
    use RequalReason as R;
    let sm = session.sm;
    let index = session.source_index()?;
    let sources = index.sources.files.get(&file).ok_or(R::NoEvidence)?;
    let mut live = sources.instances.iter().copied().filter(|&base| {
        !sm.is_snapshot_prefix_loc(base)
            && !sm.is_partial_entry(base)
            && is_live(sm, session.pp, base, base.with_offset(offset))
    });
    let base = live.next().ok_or(R::NoEvidence)?;
    if sources.precompiled || live.next().is_some() {
        return Err(R::NoEvidence);
    }
    Ok(base.with_offset(offset))
}

/// The definition whose replacement list holds the site: an added
/// component must not spell one of its parameters (`QualifierIsParameter`:
/// each expansion would substitute the argument for it, [cpp.subst]), and
/// no other definition's list may have to stay identical to it
/// (`MacroRedefined`, [cpp.replace.general]/2).
fn check_definition(
    session: &RequalSession<'_, '_>,
    def: DefIx,
    path: &[Symbol],
) -> Result<(), RequalReason> {
    use LandingReason as L;
    let pp = session.pp;
    let macro_def = &pp.def(def).def;
    let symbols = session.ast.symbols();
    let names: Vec<&str> = macro_def.params().iter().map(|&p| p.as_str(symbols)).collect();
    if path.iter().any(|&c| {
        let c = c.as_str(symbols);
        matches!(c, "__VA_ARGS__" | "__VA_OPT__") || names.contains(&c)
    }) {
        return Err(RequalReason::Landing(L::QualifierIsParameter));
    }
    let redefined = session.landing.redefined.get_or_init(|| redefined_defs(session));
    if redefined.contains(&def) {
        return Err(RequalReason::Landing(L::MacroRedefined));
    }
    Ok(())
}

/// Definitions whose replacement list must stay identical to another's.
/// A redefinition without `#undef` ties both sides (`DefEnd::Replaced`).
/// Across `#pragma push_macro`/`pop_macro` the latest end hides that link,
/// so, fail-closed, a pop that restores a definition ties it to every
/// definition of the name made between its push and the pop (with or
/// without an `#undef` there), and to the definition the pop ends. A pop
/// whose push was not recorded ties only those two.
fn redefined_defs(session: &RequalSession<'_, '_>) -> HashSet<DefIx> {
    let pp = session.pp;
    let mut set = HashSet::new();
    for (i, d) in pp.defs().iter().enumerate() {
        if let DefEnd::Replaced(next) = d.ended {
            set.insert(DefIx::from_index(i));
            set.insert(next);
        }
    }
    let events = pp.stack_events();
    let popped: HashSet<Symbol> =
        events.iter().filter(|e| e.kind() == StackKind::Pop).map(|e| e.name).collect();
    if popped.is_empty() {
        return set;
    }
    let mut by_name: HashMap<Symbol, Vec<DefIx>> = HashMap::new();
    for (i, d) in pp.defs().iter().enumerate() {
        if popped.contains(&d.def.name()) {
            by_name.entry(d.def.name()).or_default().push(DefIx::from_index(i));
        }
    }
    for (i, ev) in events.iter().enumerate() {
        let Some(restored) = ev.def().filter(|_| ev.kind() == StackKind::Pop) else {
            continue;
        };
        if let Some(ended) = ev.replaced().filter(|&e| e != restored) {
            set.insert(restored);
            set.insert(ended);
        }
        let Some(push) = pp.push_of(i).map(|j| events[j].at) else { continue };
        for &d in by_name.get(&ev.name).into_iter().flatten() {
            let hash = pp.def(d).hash;
            if d != restored
                && is_before_in_tu(session.sm, push, hash)
                && is_before_in_tu(session.sm, hash, ev.at)
            {
                set.insert(restored);
                set.insert(d);
            }
        }
    }
    set
}

/// The lookup of a name received from a macro expansion runs at the
/// expansion's location, where nothing written in that expansion is
/// visible yet. Ordered by token inside the expansion, a declaration
/// before `written` that the lookup could find (named like one of
/// `components` or the name itself), a using-directive (or `using enum`),
/// or a namespace opened there and still open at `written` (lexical
/// openings are found by file position, at the invocation) refuses:
/// `EarlierInExpansion`. Later ones are correctly invisible.
///
/// In a split session with a certified header plan, an enclosing non-inline
/// named namespace opening that belongs to a renamed root opening is part of
/// the already-projected scope chain rather than an unmodelled declaration,
/// provided a nested opening's own name cannot shadow `name` or an unrooted
/// qualifier leader. The same holds for an untouched (`Retained`) opening of
/// the split's old root/nested namespace at translation-unit scope when the
/// whole opening is produced inside the same outermost invocation and every
/// token in `written_span` is a macro argument token (`Place::Arg`, never a
/// replacement-list body token).
pub(super) fn check_expansion_order(
    session: &RequalSession<'_, '_>,
    written_span: Span,
    enclosing: Option<DeclId>,
    components: &[Symbol],
    unrooted_leaders: &[Option<Symbol>],
    name: DeclName,
) -> Result<(), RequalReason> {
    let sm = session.sm;
    let ast = session.ast;
    let written = written_span.lo;
    let by_exp = session.landing.in_expansions.get_or_init(|| {
        let mut map: HashMap<Loc, Vec<(Loc, DeclId)>> = HashMap::new();
        for d in ast.decls.ids() {
            let loc = ast.decls.get(d).loc();
            if loc.is_valid() && !loc.is_file() {
                map.entry(sm.expansion_loc(loc)).or_default().push((loc, d));
            }
        }
        map
    });
    let exp_loc = sm.expansion_loc(written);
    let Some(decls) = by_exp.get(&exp_loc) else { return Ok(()) };
    let is_enclosing = |target: DeclId| {
        let mut cur = enclosing;
        while let Some(c) = cur {
            if c == target {
                return true;
            }
            cur = ast.decls.lexical_ctx(c);
        }
        false
    };
    let is_arg_span = OnceCell::new();
    let harmless_enclosing_ns = |d: DeclId| {
        let Some(plan) = session.header_plan.as_deref() else { return false };
        if ast.decls.get(d).kind() != DeclKind::Namespace || !is_enclosing(d) {
            return false;
        }
        let Some(ns_def) = ast.namespace_def(d) else { return false };
        if !ns_def.rbrace.is_some_and(|r| token_cmp(sm, written, r).is_lt()) {
            return false;
        }
        if ast.decls.namespace(ast.primary_context(d)).is_some_and(NamespaceData::is_inline) {
            return false;
        }
        let Some(ns_name) = ast.decls.get(d).name().as_ident() else { return false };
        let non_shadowing = |root_decl: DeclId| {
            d == root_decl
                || (DeclName::ident(ns_name) != name
                    && !unrooted_leaders.iter().flatten().any(|&leader| leader == ns_name))
        };
        if let Ok(root) = super::in_place::outer_opening(ast, d)
            && plan.renames(root.decl)
        {
            return non_shadowing(root.decl);
        }
        harmless_retained_enclosing_ns(
            session,
            plan,
            ns_def,
            (written_span, exp_loc),
            &is_arg_span,
            non_shadowing,
        )
    };
    let relevant = |d: DeclId| {
        if harmless_enclosing_ns(d) {
            return false;
        }
        let node = ast.decls.get(d);
        matches!(node.kind(), DeclKind::UsingDirective | DeclKind::UsingEnum)
            || node.name() == name
            || components.iter().any(|&c| node.name() == DeclName::ident(c))
            || node.kind() == DeclKind::Namespace
                && ast
                    .namespace_def(d)
                    .is_some_and(|ns| ns.rbrace.is_none_or(|r| token_cmp(sm, written, r).is_lt()))
    };
    if decls.iter().any(|&(loc, d)| token_cmp(sm, loc, written).is_lt() && relevant(d)) {
        return Err(RequalReason::Landing(LandingReason::EarlierInExpansion));
    }
    Ok(())
}

/// Exempts an untouched (`Retained`) enclosing namespace opening produced
/// wholly inside the same outermost macro invocation when:
/// 1. The opening is untouched by the split plan (`!plan.touches(...)`),
///    non-inline, and named (checked on each enclosing namespace in `decls`).
/// 2. Its root opening opens the split's old root namespace
///    (`plan.old_root_primary()`).
/// 3. That root opening sits directly at translation-unit scope
///    (`root.parent == ast.tu`).
/// 4. The opening and every ancestor up to that root start and close within
///    the same outermost invocation `exp_loc`, with `written < rbrace` (which
///    ensures every ancestor is itself visited in `decls` and independently
///    checked for non-inline, named, `!plan.touches`, and `non_shadowing`).
/// 5. Every token in `written_span` is a macro argument token (`Place::Arg`),
///    never a replacement-list body token.
fn harmless_retained_enclosing_ns(
    session: &RequalSession<'_, '_>,
    plan: &HeaderPlan,
    ns_def: kiln_ast::decl_extents::NamespaceDef,
    (written_span, exp_loc): (Span, Loc),
    is_arg_span: &OnceCell<bool>,
    non_shadowing: impl FnOnce(DeclId) -> bool,
) -> bool {
    let ast = session.ast;
    let sm = session.sm;
    let written = written_span.lo;
    let whole_in_exp = |def: kiln_ast::decl_extents::NamespaceDef| {
        !def.namespace_kw.is_file()
            && sm.expansion_loc(def.namespace_kw) == exp_loc
            && def.rbrace.is_some_and(|r| {
                !r.is_file() && sm.expansion_loc(r) == exp_loc && token_cmp(sm, written, r).is_lt()
            })
    };
    if !whole_in_exp(ns_def) || plan.touches(ns_def.decl) {
        return false;
    }
    let mut root = ns_def;
    while ast.primary_context(root.decl) != plan.old_root_primary() {
        let Some(parent_def) = ast.namespace_def(root.parent) else { return false };
        if !whole_in_exp(parent_def) {
            return false;
        }
        root = parent_def;
    }
    if root.parent != ast.tu {
        return false;
    }
    let arg_only = *is_arg_span.get_or_init(|| {
        check_record(session).is_ok()
            && matches!(
                session.pp.written_range(sm, written_span),
                Ok(Written { place: Place::Arg { .. }, .. })
            )
    });
    arg_only && non_shadowing(root.decl)
}

/// `PpRecord::body_tokens` of the tokens `first..=last`, from the first
/// one's location on ([`with_leading_splices`]).
pub(super) fn body_run(
    session: &RequalSession<'_, '_>,
    def: DefIx,
    (first, last): (u32, u32),
) -> Option<Written> {
    let run = session.pp.body_tokens(session.sm, def, first, last)?;
    let token = session.pp.def(def).def.body().nth(first as usize)?;
    Some(with_leading_splices(session, run, token.span.lo))
}

/// `QualifierGlues` at a replacement-list site: the previous body token on
/// the define line (body token 0 follows the macro name or `)`, which an
/// added or removed `::` never joins).
fn body_boundary(
    session: &RequalSession<'_, '_>,
    def: DefIx,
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
    let bytes = body_run(session, def, (prev_tok, first)).ok_or(R::NoEvidence)?;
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
    super::check_boundary_token(session, Some(prev), separated, adding, false, None)
}

/// The rules at one landing whose `before` is not `Site`: `QualifierGlues`
/// on the received predecessor (only the parser's cases: the tokens are
/// already separate), always refused after `::`, `.`, `->`, `~` (`compl`) or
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
            TokKind::Identifier(word) => {
                let s = word.as_str(session.ast.symbols());
                s == "template"
                    || (session.ast.placement_lex_options.is_some_and(|o| o.c.is_none())
                        && alternative_token(s) == Some(Punct::Tilde))
            }
            _ => false,
        };
        if always {
            return Err(R::QualifierGlues);
        }
        if root_changes {
            super::check_boundary_token(session, Some(token), true, adding, true, None)?;
        }
    }
    let rescan = session.sm.expansion_loc(at);
    for &component in path {
        match macro_state(session.ast, component, rescan)? {
            Some(MacroState::Defined(_)) => return Err(R::QualifierIsMacro(component)),
            Some(MacroState::Undefined) => {}
            None => return Err(R::NoEvidence),
        }
    }
    Ok(())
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
    proposed: Option<&[Symbol]>,
) -> QueryResult {
    let mode = session.object_lookup.mode();
    let key = (row, replaced, target, rooted, declarative, proposed.map(<[Symbol]>::to_vec), mode);
    if let Some((result, refused)) = session.landing.queries.borrow().get(&key) {
        // Replay the refusal even on a hit. The outer certificate memo
        // normally answers a repeated query for the same site first.
        session.object_lookup.note(*refused);
        return result.clone();
    }
    let done = session
        .object_lookup
        .watch(|| check_spelling(session, row, replaced, target, rooted, declarative, proposed));
    session.landing.queries.borrow_mut().insert(key, done.clone());
    done.0
}

/// KM-4 for a site KM-1 leaves without fates (a `##` chain's plain first
/// operand): one answer per expansion, a `Forwarded` one continued
/// through the fates of its copy.
fn chain_operand_landings(session: &RequalSession<'_, '_>, site: &Written) -> Vec<Landing> {
    let Place::Body { def, toks: (tok, _) } = site.place else { return Vec::new() };
    let pp = session.pp;
    let sm = session.sm;
    if !pp.carried_positions(def).contains(&tok) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (exp, carried) in pp.carried(sm, def, tok) {
        let ends = follow_carried(carried, |first| pp.fates_of_copy(sm, first).collect());
        out.extend(ends.into_iter().map(|end| match end {
            Ok(at) => Landing {
                at,
                exp: Some(exp),
                row: None,
                before: None,
                stringized_at: None,
                stringized_kind: None,
                verdict: Ok(()),
            },
            Err(reason) => Landing {
                at: Loc::INVALID,
                exp: Some(exp),
                row: None,
                before: None,
                stringized_at: None,
                stringized_kind: None,
                verdict: Err(RequalReason::Landing(reason)),
            },
        }));
    }
    out
}

/// A KM-1 fate as a landing (`Delivered`) or the name it is refused by.
fn fate_end(fate: Fate) -> Result<Loc, LandingReason> {
    use LandingReason as L;
    match fate {
        Fate::Delivered { at } => Ok(at),
        Fate::Stringized { .. } => Err(L::Stringized),
        Fate::Pasted { .. } => Err(L::Pasted),
        Fate::Dropped { .. } => Err(L::Dropped),
        Fate::Invoked { .. } => Err(L::Invoked),
        Fate::Directive { .. } => Err(L::Directive),
        Fate::Unrecorded => Err(L::Unrecorded),
    }
}

/// Follows one KM-4 answer to its ends: `Delivered` is a landing, any
/// other answer is refused by name, and `Forwarded { first: Some(c), .. }`
/// continues through `copy_fates(c)`, the KM-1 fates of that copy
/// (`PpRecord::fates_of_copy`, exact mid-argument). `first: None` means
/// the position contributes no token there: `Empty`. A copy with no fates
/// is `Unrecorded`.
pub(super) fn follow_carried(
    carried: Carried,
    copy_fates: impl FnOnce(Loc) -> Vec<Fate>,
) -> Vec<Result<Loc, LandingReason>> {
    use LandingReason as L;
    vec![match carried {
        Carried::Delivered { first, .. } => Ok(first),
        Carried::Forwarded { first: Some(first), .. } => {
            let fates = copy_fates(first);
            if fates.is_empty() {
                return vec![Err(L::Unrecorded)];
            }
            return fates.into_iter().map(fate_end).collect();
        }
        Carried::Forwarded { first: None, .. } | Carried::Empty => Err(L::Empty),
        Carried::Dropped { .. } => Err(L::Dropped),
        Carried::Stringized { .. } => Err(L::Stringized),
        Carried::Pasted { .. } => Err(L::Pasted),
        Carried::Invoked { .. } => Err(L::Invoked),
        Carried::Directive { .. } => Err(L::Directive),
        Carried::Unrecorded => Err(L::Unrecorded),
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(n: u32) -> Loc {
        Loc::from_raw(n)
    }

    #[test]
    fn forwarded_answers_continue_through_the_fates_of_their_copy() {
        use LandingReason as L;
        let x = ExpIx::from_index(1);
        let fwd = Carried::Forwarded { exp: x, arg: 0, first: Some(at(5)) };
        // The copy's fates: one delivered, one pasted.
        let ends = follow_carried(fwd, |c| {
            assert_eq!(c, at(5));
            vec![Fate::Delivered { at: at(7) }, Fate::Pasted { made: at(9) }]
        });
        assert_eq!(ends, [Ok(at(7)), Err(L::Pasted)]);
        // A copy with no fates: unrecorded.
        assert_eq!(follow_carried(fwd, |_| Vec::new()), [Err(L::Unrecorded)]);
        // No token in the forwarded argument: empty, no fates asked.
        let none = Carried::Forwarded { exp: x, arg: 0, first: None };
        assert_eq!(follow_carried(none, |_| unreachable!()), [Err(L::Empty)]);
        // Every other answer is refused by name.
        let ends: Vec<_> = [
            Carried::Empty,
            Carried::Dropped { exp: x },
            Carried::Stringized { made: at(3) },
            Carried::Pasted { made: at(3) },
            Carried::Invoked { exp: x },
            Carried::Directive { exp: x },
            Carried::Unrecorded,
        ]
        .into_iter()
        .flat_map(|c| follow_carried(c, |_| unreachable!()))
        .collect();
        assert_eq!(
            ends,
            [
                L::Empty,
                L::Dropped,
                L::Stringized,
                L::Pasted,
                L::Invoked,
                L::Directive,
                L::Unrecorded
            ]
            .map(Err)
        );
        assert_eq!(
            follow_carried(Carried::Delivered { first: at(4), count: 2 }, |_| unreachable!()),
            [Ok(at(4))]
        );
    }
}
