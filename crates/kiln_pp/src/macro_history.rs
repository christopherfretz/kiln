//! Definition identity and translation order for namespace-view checks.

use kiln_lex::{TokFlags, TokKind};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::macro_history::{MacroHazard, MacroHistory, MacroRun, MacroState, PositionUse};
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, SourceManager, Span};

use crate::builtin::Builtin;
use crate::macros::{MacroDef, SymMap};
use crate::preprocessor::{Frame, Preprocessor};
use crate::tok::PpTok;

/// [cpp.replace]/2 uses the parameter spelling, the replacement tokens,
/// and the presence of whitespace between them, as in `identical`.
#[derive(Hash, Eq, PartialEq)]
struct Definition {
    builtin: Option<Builtin>,
    params: Box<[Symbol]>,
    function_like: bool,
    variadic: bool,
    named_variadic: bool,
    body: Vec<(TokKind, u8, Option<Box<str>>)>,
}

#[derive(Default)]
pub(crate) struct Recorder {
    history: MacroHistory,
    definitions: FxHashMap<Definition, u32>,
    active: SymMap<MacroState>,
    file: Option<MacroRun>,
    epoch: u32,
    kept_hazards: Vec<Span>,
    position_literals: FxHashSet<Loc>,
}

impl Recorder {
    fn change(&mut self, name: Symbol, state: MacroState, at: Loc) {
        let previous = if state == MacroState::Undefined {
            self.active.remove(&name)
        } else {
            self.active.insert(name, state)
        };
        if previous.unwrap_or_default() == state {
            return;
        }
        self.epoch += 1;
        self.history.events.entry(name).or_default().push((self.epoch, state));
        if self.file.is_some() && at.is_file() {
            self.history.points.push((at, self.epoch));
        }
    }

    fn definition(&mut self, pp: &Preprocessor<'_, '_>, def: &MacroDef) -> MacroState {
        let definition = Definition {
            builtin: def.builtin,
            params: def.params.clone(),
            function_like: def.function_like,
            variadic: def.variadic,
            named_variadic: def.named_variadic,
            body: def
                .body
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let flags = u8::from(i != 0 && t.has(TokFlags::LEADING_SPACE))
                        | (u8::from(i != 0 && t.has(TokFlags::START_OF_LINE)) << 1);
                    let spelling =
                        t.ident().is_none().then(|| Box::from(pp.spelling(&t.tok).as_ref()));
                    (t.tok.kind, flags, spelling)
                })
                .collect(),
        };
        let next = self.definitions.len() as u32 + 1;
        let identity = *self.definitions.entry(definition).or_insert_with(|| {
            let mut names: Vec<_> = def.body.iter().filter_map(PpTok::ident).collect();
            names.sort_unstable();
            names.dedup();
            self.history.definition_names.push(names);
            next
        });
        MacroState::Defined(identity)
    }
}

/// Index the actual inclusion ranges in physical byte order. For an
/// expansion straddling an inclusion boundary a single range does not
/// describe the edited text, so its history cannot certify the view.
fn physical_hazards(
    sm: &SourceManager,
    spans: impl IntoIterator<Item = Span>,
) -> Option<FxHashMap<FileId, Vec<MacroHazard>>> {
    let mut by_file: FxHashMap<FileId, Vec<MacroHazard>> = FxHashMap::default();
    for span in spans {
        let (file, start) = sm.offset_of(span.lo)?;
        let width = sm.same_entry_distance(span.lo, span.hi).filter(|&n| n != 0)?;
        by_file.entry(file).or_default().push(MacroHazard { start, end: start + width, span });
    }
    for sites in by_file.values_mut() {
        sites.sort_unstable_by_key(|site| (site.end, site.start, site.span.lo, site.span.hi));
        sites.dedup();
    }
    Some(by_file)
}

/// File range of a token or its outermost invocation. Map the end of
/// the range as well as its start: `__LINE__` reads the end line.
fn position_range(sm: &SourceManager, span: Span) -> Span {
    Span::new(sm.expansion_loc(span.lo), sm.expansion_span(span.hi).hi)
}

impl Preprocessor<'_, '_> {
    /// Starts recording the macro states of this fresh parse.
    pub(crate) fn record_macro_history(&mut self) {
        self.macro_history = Some(Box::default());
        self.reconcile_macro_history();
        self.resume_macro_history(None);
    }

    /// Takes the transient namespace-view macro evidence at end of input.
    pub fn take_macro_history(&mut self) -> Option<MacroHistory> {
        self.suspend_macro_history();
        let Recorder { history: mut r, kept_hazards, .. } = *self.macro_history.take()?;
        r.runs.sort_unstable_by_key(|run| run.span.lo);
        if r.runs.iter().any(|run| run.span.lo > run.span.hi)
            || r.runs.windows(2).any(|w| w[0].span.hi > w[1].span.lo)
        {
            return None;
        }
        r.names.retain(|&(_, name)| r.events.contains_key(&name));
        r.names.sort_unstable();
        r.names.dedup();
        r.names.shrink_to_fit();
        for names in &mut r.definition_names {
            names.retain(|name| r.events.contains_key(name));
            names.shrink_to_fit();
        }
        r.expansions.retain(|&(_, def)| !r.definition_names[def as usize - 1].is_empty());
        r.expansions.sort_unstable();
        r.expansions.dedup();
        r.expansions.shrink_to_fit();
        r.positions.sort_unstable_by_key(|u| u.span.lo);
        r.counter_sites =
            physical_hazards(self.sm, r.positions.iter().filter(|u| u.counter).map(|u| u.span))?;
        r.kept_hazards = physical_hazards(self.sm, kept_hazards)?;
        r.namespace_macro = self.interner.get("namespace").filter(|s| r.events.contains_key(s));
        r.inline_macro = self.interner.get("inline").filter(|s| r.events.contains_key(s));
        Some(r)
    }

    pub(crate) fn suspend_macro_history(&mut self) {
        if self.macro_history.is_none() {
            return;
        }
        let end = self.cur_file_ref().map(|f| f.base.with_offset(f.lx.offset()));
        let r = self.macro_history.as_deref_mut().expect("recording");
        if let (Some(end), Some(mut run)) = (end, r.file.take()) {
            run.span.hi = end;
            run.points.end = r.history.points.len();
            r.history.runs.push(run);
        }
    }

    pub(crate) fn resume_macro_history(&mut self, at: Option<Loc>) {
        if self.macro_history.is_none() {
            return;
        }
        let Some(file) = self.cur_file_ref() else { return };
        if self.predef_file == Some(file.file) || self.is_builtin_file(file.file) {
            return;
        }
        let physical = file.file;
        let base = file.base;
        let at = at.unwrap_or_else(|| base.with_offset(file.lx.offset()));
        let included_from = self.sm.include_loc(at);
        let main_unit =
            !self.frames.iter().any(|f| matches!(f, Frame::File(f) if f.unit.is_some()));
        let r = self.macro_history.as_deref_mut().expect("recording");
        let p = r.history.points.len();
        r.file = Some(MacroRun {
            span: Span::new(at, at),
            base,
            file: physical,
            included_from,
            initial: r.epoch,
            points: p..p,
            main_unit,
        });
    }

    pub(crate) fn mark_macro_history_import(&mut self) {
        if let Some(file) = self.macro_history.as_deref_mut().and_then(|r| r.file.as_mut()) {
            file.main_unit = false;
        }
    }

    /// Imports swap the macro table at a file boundary. Record its
    /// actual active states, without attributing changes to either file.
    pub(crate) fn reconcile_macro_history(&mut self) {
        let Some(mut r) = self.macro_history.take() else { return };
        let undef: Vec<_> =
            r.active.keys().copied().filter(|&s| !self.macros.is_defined(s)).collect();
        for name in undef {
            r.change(name, MacroState::Undefined, Loc::INVALID);
        }
        for (name, def) in self.macros.iter() {
            let state = r.definition(self, def);
            r.change(name, state, Loc::INVALID);
        }
        self.macro_history = Some(r);
    }

    pub(crate) fn record_macro_transition(
        &mut self,
        name: Symbol,
        def: Option<&MacroDef>,
        at: Loc,
    ) {
        let Some(mut r) = self.macro_history.take() else { return };
        let state = def.map_or(MacroState::Undefined, |d| r.definition(self, d));
        r.change(name, state, self.sm.expansion_loc(at));
        self.macro_history = Some(r);
    }

    pub(crate) fn macro_history_name(&mut self, at: Loc, name: Symbol) {
        if let Some(r) = &mut self.macro_history {
            r.history.names.push((self.sm.expansion_loc(at), name));
        }
    }

    pub(crate) fn macro_history_position_use(&mut self, span: Span) {
        if let Some(r) = &mut self.macro_history {
            r.kept_hazards.push(position_range(self.sm, span));
        }
    }

    pub(crate) fn note_position_paste(&mut self, span: Span) {
        self.note_position_literal(span.lo);
        self.macro_history_position_use(span);
    }

    pub(crate) fn note_position_literal(&mut self, at: Loc) {
        if let Some(r) = &mut self.macro_history
            && at.is_macro()
        {
            r.position_literals.insert(at);
        }
    }

    pub(crate) fn is_position_literal(&self, mut at: Loc) -> bool {
        let Some(r) = &self.macro_history else { return false };
        if r.position_literals.is_empty() {
            return false;
        }
        while at.is_macro() {
            if r.position_literals.contains(&at) {
                return true;
            }
            let spelling = self.sm.immediate_spelling_loc(at);
            if spelling == at {
                break;
            }
            at = spelling;
        }
        false
    }

    pub(crate) fn macro_history_expansion(&mut self, span: Span, def: &MacroDef) {
        let Some(r) = &mut self.macro_history else { return };
        let at = self.sm.expansion_loc(span.lo);
        r.history.names.push((at, def.name));
        if let Some(MacroState::Defined(id)) = r.active.get(&def.name) {
            r.history.expansions.push((at, *id));
        }
        if let Some(
            b @ (Builtin::Line
            | Builtin::File
            | Builtin::BaseFile
            | Builtin::FileName
            | Builtin::IncludeLevel
            | Builtin::Timestamp
            | Builtin::Counter),
        ) = def.builtin
        {
            let counter = b == Builtin::Counter;
            let span = position_range(self.sm, span);
            r.history.positions.push(PositionUse { span, counter });
            if self.in_directive && !counter {
                r.kept_hazards.push(span);
            }
        }
    }
}
