//! Rule H for replacing the written token of a namespace root (WP-5176).

use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};

use crate::requal::in_place::skip_cxx_linkage;

use super::{
    DeclId, ExpIx, Fate, LandingReason as L, Loc, MacroDefinitionWitness, MacroState, Place,
    RequalReason as R, RequalSession, Span, StackKind, Symbol, TokKind, Written, check_definition,
    check_record, definition_witness, fate_end, lex_at, unique_live_site, with_leading_splices,
    written_refusal,
};

/// The exact file site of one root opening's rename in a split session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenamedHeader {
    /// The physical lexical root opening, in this translation unit.
    pub opening: DeclId,
    /// The first byte of the written identifier that the edit replaces.
    pub site: Loc,
    /// The definition whose replacement list holds `site` (WP-5418);
    /// `None` for a name written in file text or in macro argument text.
    pub definition: Option<MacroDefinitionWitness>,
}

pub(in crate::requal) struct HeaderPlan {
    pub(in crate::requal) edits: Vec<RenamedHeader>,
    old_root_primary: DeclId,
    old_root: Symbol,
    new_root: Symbol,
    moved: HashSet<DeclId>,
    /// All lexical namespace openings explicitly edited by the split plan
    /// (renamed or segmented). Any opening not in this set is untouched and
    /// wholly `Retained`.
    edited: HashSet<DeclId>,
    /// Delivered namespace name locations, including openings that stay.
    openings: OnceCell<HashMap<Loc, Option<DeclId>>>,
    /// Certified sites: delivered copies and the definition witness.
    checked: RefCell<HashMap<Loc, (usize, Option<MacroDefinitionWitness>)>>,
    /// Relevant macro changes that could occur inside one invocation.
    macro_changes: OnceCell<Vec<Loc>>,
}

pub(in crate::requal) struct HeaderRefusal {
    pub(in crate::requal) at: Option<Loc>,
    pub(in crate::requal) opening: Option<DeclId>,
    pub(in crate::requal) reason: R,
}

impl From<R> for HeaderRefusal {
    fn from(reason: R) -> Self {
        Self { at: None, opening: None, reason }
    }
}

impl HeaderPlan {
    pub(in crate::requal) fn new(
        old_root_primary: DeclId,
        old_root: Symbol,
        new_root: Symbol,
        moved: impl IntoIterator<Item = DeclId>,
        edited: impl IntoIterator<Item = DeclId>,
    ) -> Self {
        Self {
            edits: Vec::new(),
            old_root_primary,
            old_root,
            new_root,
            moved: moved.into_iter().collect(),
            edited: edited.into_iter().collect(),
            openings: OnceCell::new(),
            checked: RefCell::new(HashMap::new()),
            macro_changes: OnceCell::new(),
        }
    }

    /// The definition witness of a site [`Self::certify_name`] or
    /// [`Self::query`] certified; `None` for file text, argument text or a
    /// site not certified.
    pub(in crate::requal) fn definition_at(&self, at: Loc) -> Option<MacroDefinitionWitness> {
        self.checked.borrow().get(&at).and_then(|(_, w)| w.clone())
    }

    pub(in crate::requal) fn old_root_primary(&self) -> DeclId {
        self.old_root_primary
    }

    pub(in crate::requal) fn renames(&self, opening: DeclId) -> bool {
        self.moved.contains(&opening)
    }

    pub(in crate::requal) fn touches(&self, opening: DeclId) -> bool {
        self.edited.contains(&opening)
    }

    /// The name of a moving root was delivered here. Check the closed edit at
    /// its spelling and return the file location where the rename takes place.
    pub(in crate::requal) fn certify_name(
        &self,
        session: &RequalSession<'_, '_>,
        name: Span,
    ) -> Result<Loc, HeaderRefusal> {
        check_record(session)?;
        let site = session.pp.written_range(session.sm, name).map_err(written_refusal)?;
        if site.place == Place::File {
            return Err(R::InsideMacroInvocation.into());
        }
        let site = with_leading_splices(session, site, name.lo);
        let at = session.sm.spelling_loc(name.lo);
        if self.certify_site(session, at, site)? == 0 {
            return Err(R::Landing(L::Unrecorded).into());
        }
        Ok(at)
    }

    pub(in crate::requal) fn query(
        &self,
        session: &RequalSession<'_, '_>,
        at: Loc,
    ) -> Result<usize, R> {
        check_record(session)?;
        if !at.is_file() {
            return Err(R::UnsupportedForm);
        }
        let (file, offset) = session.sm.offset_of(at).ok_or(R::UnsupportedForm)?;
        let live = unique_live_site(session, file, offset)?;
        if at != live && at != session.sm.loc(file, offset) {
            return Err(R::NoEvidence);
        }
        let token =
            lex_at(session, live).filter(|t| t.span.lo == live).ok_or(R::UnsupportedForm)?;
        let site = session
            .pp
            .written_macro_token(session.sm, token.span)
            .map_err(written_refusal)?
            .ok_or(R::UnsupportedForm)?;
        let site = with_leading_splices(session, site, live);
        self.certify_site(session, live, site).map_err(|refusal| refusal.reason)
    }

    fn certify_site(
        &self,
        session: &RequalSession<'_, '_>,
        at: Loc,
        site: Written,
    ) -> Result<usize, HeaderRefusal> {
        let (sm, pp) = (session.sm, session.pp);
        if sm.offset_of(at) != Some((site.file, site.lo)) {
            return Err(R::Landing(L::Unrecorded).into());
        }
        if let Some(&(copies, _)) = self.checked.borrow().get(&at) {
            return Ok(copies);
        }
        if unique_live_site(session, site.file, site.lo)? != at {
            return Err(R::NoEvidence.into());
        }
        let extent = Span::new(at, at.with_offset(site.hi - site.lo));
        exact_header_bytes(session, extent, self.old_root)?;
        let token = lex_at(session, at).ok_or(R::UnsupportedForm)?;
        if token.span != extent || token.kind != TokKind::Identifier(self.old_root) {
            return Err(R::UnsupportedForm.into());
        }
        if let Place::Body { def, .. } = site.place {
            check_definition(session, def, &[self.new_root])?;
        }
        let definition = definition_witness(session, &site)?;
        let mut copies = 0;
        for (exp, fate) in pp.fates(sm, at) {
            let delivered = fate_end(fate).map_err(|reason| HeaderRefusal {
                at: fate_invocation(session, exp, fate),
                opening: None,
                reason: R::Landing(reason),
            })?;
            let at = Some(sm.expansion_loc(delivered));
            let opening = self.opening_at(session, delivered);
            let Some(renamed) = opening.filter(|&op| self.renames(op)) else {
                return Err(HeaderRefusal { at, opening, reason: R::Landing(L::LandingDiffers) });
            };
            let invocation = sm.expansion_span(delivered);
            check_enclosing_openings(session, renamed, invocation)?;
            self.check_rescan(session, invocation).map_err(|reason| HeaderRefusal {
                at,
                opening: None,
                reason,
            })?;
            copies += 1;
        }
        // A recorded replacement-list token can have no expansion. An
        // argument that was collected must instead have a fate.
        if copies == 0 && !matches!(site.place, Place::Body { .. }) {
            return Err(R::Landing(L::Unrecorded).into());
        }
        self.checked.borrow_mut().insert(at, (copies, definition));
        Ok(copies)
    }

    fn opening_at(&self, session: &RequalSession<'_, '_>, at: Loc) -> Option<DeclId> {
        self.openings
            .get_or_init(|| {
                let mut openings = HashMap::new();
                for def in session.ast.namespace_defs() {
                    if let Some(name) = def.name {
                        openings
                            .entry(name.lo)
                            .and_modify(|old| *old = None)
                            .or_insert(Some(def.decl));
                    }
                }
                openings
            })
            .get(&at)
            .copied()
            .flatten()
    }

    fn check_rescan(&self, session: &RequalSession<'_, '_>, span: Span) -> Result<(), R> {
        match crate::requal::macro_state(session.ast, self.new_root, span.lo)? {
            Some(MacroState::Undefined) => {}
            Some(MacroState::Defined(_)) => return Err(R::QualifierIsMacro(self.new_root)),
            None => return Err(R::NoEvidence),
        }

        // History at the invocation start cannot order a push/pop that
        // shares that location with the name. Directives embedded in
        // arguments can likewise change the state before a token is rescanned.
        let pp = session.pp;
        let sm = session.sm;
        let changes = self.macro_changes.get_or_init(|| {
            pp.defs()
                .iter()
                .filter(|d| d.hash.is_file() && d.def.name() == self.new_root)
                .map(|d| d.hash)
                .chain(
                    pp.stack_events()
                        .iter()
                        .filter(|e| e.name == self.new_root && e.kind() == StackKind::Pop)
                        .map(|e| sm.expansion_loc(e.at)),
                )
                .collect()
        });
        if changes.iter().any(|&change| {
            change == span.lo
                || (super::is_before_in_tu(sm, span.lo, change)
                    && super::is_before_in_tu(sm, change, span.hi))
        }) {
            return Err(R::QualifierIsMacro(self.new_root));
        }
        Ok(())
    }
}

/// File-written enclosing openings already identify the lexical context.
/// Macro-delivered opening tokens must identify it within the same outermost
/// invocation as the renamed token, including enclosing compact components.
fn check_enclosing_openings(
    session: &RequalSession<'_, '_>,
    opening: DeclId,
    invocation: Span,
) -> Result<(), HeaderRefusal> {
    let (ast, sm) = (session.ast, session.sm);
    let mut def = ast.namespace_def(opening).ok_or(R::NoEvidence)?;
    loop {
        let parent = skip_cxx_linkage(ast, def.parent);
        if parent == ast.tu {
            return Ok(());
        }
        def = ast.namespace_def(parent).ok_or(R::NoEvidence)?;
        let tokens =
            [Some(def.namespace_kw), def.inline_kw, def.name.map(|s| s.lo), Some(def.lbrace)];
        if tokens
            .into_iter()
            .flatten()
            .any(|loc| loc.is_macro() && sm.expansion_span(loc) != invocation)
        {
            return Err(HeaderRefusal {
                at: Some(invocation.lo),
                opening: Some(parent),
                reason: R::InsideMacroInvocation,
            });
        }
    }
}

fn exact_header_bytes(session: &RequalSession<'_, '_>, span: Span, name: Symbol) -> Result<(), R> {
    let sm = session.sm;
    let (file, lo) = sm.offset_of(span.lo).ok_or(R::NoEvidence)?;
    let len = sm.same_entry_distance(span.lo, span.hi).ok_or(R::NoEvidence)?;
    let bytes = sm.text(file).get(lo as usize..(lo + len) as usize).ok_or(R::NoEvidence)?;
    if bytes != name.as_str(session.ast.symbols()) {
        return Err(R::UnsupportedForm);
    }
    Ok(())
}

fn fate_invocation(session: &RequalSession<'_, '_>, exp: Option<ExpIx>, fate: Fate) -> Option<Loc> {
    let invocation = |i| session.pp.exp(i).name;
    let at = match fate {
        Fate::Stringized { made } | Fate::Pasted { made } => Some(made),
        Fate::Dropped { exp, .. } | Fate::Invoked { exp } => Some(invocation(exp)),
        Fate::Directive { exp: inner } => inner.or(exp).map(invocation),
        Fate::Unrecorded => exp.map(invocation),
        Fate::Delivered { at } => Some(at),
    };
    let at = session.sm.expansion_loc(at?);
    (at.is_file() && session.sm.entry_bounds(at).is_some()).then_some(at)
}
