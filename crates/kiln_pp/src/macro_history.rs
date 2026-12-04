//! Definition identity and translation order for namespace-view checks.

use kiln_lex::{TokFlags, TokKind};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::macro_history::{
    LineReset, MacroHazard, MacroHistory, MacroRun, MacroState, PositionUse,
};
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
    kept_hazards: Vec<(Span, bool)>,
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
            let mut names: Vec<_> = def
                .body
                .iter()
                .filter_map(PpTok::ident)
                .filter(|&s| {
                    !((def.function_like && def.param_index(s).is_some())
                        || (def.variadic && s == pp.syms.va_opt))
                })
                .collect();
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
    spans: impl IntoIterator<Item = (Span, bool)>,
) -> Option<FxHashMap<FileId, Vec<MacroHazard>>> {
    let mut by_file: FxHashMap<FileId, Vec<MacroHazard>> = FxHashMap::default();
    for (span, preprocessing) in spans {
        let (file, start) = sm.offset_of(span.lo)?;
        let width = sm.same_entry_distance(span.lo, span.hi).filter(|&n| n != 0)?;
        by_file.entry(file).or_default().push(MacroHazard {
            start,
            end: start + width,
            span,
            preprocessing,
        });
    }
    for sites in by_file.values_mut() {
        sites.sort_unstable_by_key(|site| {
            (site.end, site.start, site.span.lo, site.span.hi, !site.preprocessing)
        });
        sites.dedup_by(|later, kept| {
            let same =
                later.start == kept.start && later.end == kept.end && later.span == kept.span;
            if same {
                kept.preprocessing |= later.preprocessing;
            }
            same
        });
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
        r.counter_sites = physical_hazards(
            self.sm,
            r.positions.iter().filter(|u| u.counter).map(|u| (u.span, true)),
        )?;
        r.kept_hazards = physical_hazards(self.sm, kept_hazards)?;
        r.line_resets.sort_unstable_by_key(|lr| (lr.directive, lr.effective));
        r.line_resets.dedup();
        r.line_resets.shrink_to_fit();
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
            r.kept_hazards.push((position_range(self.sm, span), true));
        }
    }

    pub(crate) fn record_macro_history_line_reset(&mut self, directive: Loc, effective: Loc) {
        if let Some(r) = &mut self.macro_history
            && directive.is_file()
            && effective.is_file()
            && self.sm.same_entry_distance(directive, effective).is_some_and(|d| d > 0)
        {
            r.history.line_resets.push(LineReset { directive, effective });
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
            | Builtin::FileName
            | Builtin::IncludeLevel
            | Builtin::Timestamp
            | Builtin::Counter),
        ) = def.builtin
        {
            let counter = b == Builtin::Counter;
            let span = position_range(self.sm, span);
            r.history.positions.push(PositionUse { span, counter });
            if !counter && (self.in_directive || b == Builtin::Line) {
                r.kept_hazards.push((span, self.in_directive));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_lex::{Interner, Std, TokKind};
    use kiln_source::{FileId, SourceManager};

    use crate::{MemoryResolver, ModuleOptions, PpItem, PpOptions, Preprocessor};

    use super::*;

    fn collect_history(
        src: &str,
        headers: &[(&str, &str)],
        modules: bool,
    ) -> (SourceManager, FileId, Arc<Interner>, MacroHistory) {
        let sm = SourceManager::new();
        let file = sm.add_virtual("test.cpp", src.to_owned()).expect("file");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.parser_pragmas = true;
        if modules {
            opts.modules = Some(ModuleOptions::default());
        }
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        if !headers.is_empty() {
            let mut resolver = MemoryResolver::new();
            for &(name, text) in headers {
                resolver = resolver.with_header(name, text);
            }
            pp.set_include_resolver(Box::new(resolver));
        }
        pp.enter_main_file(file);
        pp.record_directive_sites();
        loop {
            match pp.next_item() {
                PpItem::Token(t) if t.kind == TokKind::Eof => break,
                _ => {}
            }
        }
        assert_eq!(engine.error_count(), 0, "pp errors: {:?}", sink.diagnostics());
        let history = pp.take_macro_history().expect("macro history");
        drop(pp);
        drop(engine);
        (sm, file, interner, history)
    }

    #[test]
    fn stationary_line_is_kept_hazard_without_preprocessing_flag() {
        let src = "namespace A {\nvoid moved();\n}\nnamespace B { void f(char (*)[__LINE__]); }\n";
        let (_sm, file, _i, h) = collect_history(src, &[], false);
        let hazards = h.kept_hazards.get(&file).expect("kept_hazards for __LINE__");
        assert_eq!(hazards.len(), 1);
        assert!(!hazards[0].preprocessing);
        let cut_offset = src.find("void moved").unwrap() as u32;
        assert_eq!(h.hazards_after(file, cut_offset).len(), 1);
        let after_line = src.len() as u32;
        assert!(h.hazards_after(file, after_line).is_empty());
    }

    #[test]
    fn paste_with_line_keeps_preprocessing_flag_after_dedup() {
        let src = "#define CAT0(a,b) a##b\n#define CAT(a,b) CAT0(a,b)\nint f() { return CAT(item, __LINE__); }\n";
        let (_sm, file, _i, h) = collect_history(src, &[], false);
        let hazards = h.kept_hazards.get(&file).expect("kept_hazards");
        assert!(hazards.iter().any(|site| site.preprocessing));
    }

    #[test]
    fn base_file_is_not_position_sensitive() {
        let src = "const char* p = __BASE_FILE__;\n";
        let (_sm, _file, _i, h) = collect_history(src, &[], false);
        assert!(h.positions.is_empty());
        assert!(h.kept_hazards.is_empty());
    }

    #[test]
    fn stringize_operand_does_not_record_macro_name_but_xstr_does() {
        // Direct `#x` stringize: `T` is never expanded, even when `#define STR(T) #T`.
        let src_str =
            "#define STR(T) #T\n#define T int\nconst char* s = STR(T);\n#undef T\n#define T long\n";
        let (_sm, _file, i, h) = collect_history(src_str, &[], false);
        let sym_t = i.get("T").unwrap();
        assert!(!h.names.iter().any(|&(_, name)| name == sym_t), "STR(T) should not record T");
        assert!(
            h.expansions
                .iter()
                .all(|&(_, id)| !h.definition_names[id as usize - 1].contains(&sym_t)),
            "STR parameter name T should not pollute definition_names"
        );

        // Indirect `XSTR(T)` where `T` IS defined: `T` is pre-expanded, so MUST be recorded.
        let src_xstr_def = "#define STR(x) #x\n#define XSTR(x) STR(x)\n#define T int\nconst char* s = XSTR(T);\n#undef T\n#define T long\n";
        let (_sm, _file, i, h) = collect_history(src_xstr_def, &[], false);
        let sym_t = i.get("T").unwrap();
        assert!(
            h.names.iter().any(|&(_, name)| name == sym_t),
            "XSTR(T) with defined T must record T"
        );

        // Indirect `XSTR(T)` where `T` is UNDEFINED at the call site and defined later:
        // `XSTR` would pre-expand `T` if moved after `#define T`, so MUST be recorded!
        let src_xstr_undef =
            "#define STR(x) #x\n#define XSTR(x) STR(x)\nconst char* s = XSTR(T);\n#define T long\n";
        let (_sm, _file, i, h) = collect_history(src_xstr_undef, &[], false);
        let sym_t = i.get("T").unwrap();
        assert!(
            h.names.iter().any(|&(_, name)| name == sym_t),
            "XSTR(T) with initially-undefined T must record T"
        );
    }

    #[test]
    fn header_unit_import_records_macro_state_change() {
        let src = "#define T int\nnamespace A { int a = T(0); }\nimport \"t.h\";\nnamespace B { long b = T(0); }\n";
        let (_sm, file, i, h) = collect_history(src, &[("t.h", "#define T long\n")], true);
        let sym_t = i.get("T").unwrap();
        let base = h.runs.iter().find(|r| r.file == file).unwrap().base;
        let a_loc = base.with_offset(src.find("namespace A").unwrap() as u32);
        let b_loc = base.with_offset(src.find("namespace B").unwrap() as u32);
        let a_state = h.state_at(sym_t, h.epoch_at(a_loc).unwrap());
        let b_state = h.state_at(sym_t, h.epoch_at(b_loc).unwrap());
        assert_ne!(a_state, b_state, "header unit import must change macro state of T");
    }

    #[test]
    fn line_reset_shields_hazards_after_but_not_before_or_self() {
        // 1. `#line 100` strictly between edit and kept `__LINE__` shields it.
        let src = "namespace A {\nvoid moved();\n}\n#line 100\nnamespace B { void f(char (*)[__LINE__]); }\n";
        let (_sm, file, _i, h) = collect_history(src, &[], false);
        assert_eq!(h.line_resets.len(), 1);
        let hazards = h.kept_hazards.get(&file).expect("kept_hazards");
        assert_eq!(hazards.len(), 1);
        let cut_end = (src.find("moved();").unwrap() + "moved();".len()) as u32;
        assert!(h.has_line_reset_between(hazards[0], cut_end));
        // An edit AFTER `#line 100` is NOT shielded.
        let after_line_dir = src.find("namespace B").unwrap() as u32;
        assert!(!h.has_line_reset_between(hazards[0], after_line_dir));

        // 2. GNU linemarker `# 200 "v.cpp"` also shields hazards after it.
        let gnu = "namespace A {\nvoid moved();\n}\n# 200 \"v.cpp\"\nnamespace B { void f(char (*)[__LINE__]); }\n";
        let (_sm, file, _i, h) = collect_history(gnu, &[], false);
        assert_eq!(h.line_resets.len(), 1);
        let hazards = h.kept_hazards.get(&file).expect("kept_hazards");
        let cut_end = (gnu.find("moved();").unwrap() + "moved();".len()) as u32;
        assert!(h.has_line_reset_between(hazards[0], cut_end));

        // 3. `#line __LINE__` itself produces a hazard BEFORE the reset's effective offset,
        //    so `#line __LINE__` is NOT shielded by itself!
        let self_line = "namespace A {\nvoid moved();\n}\n#line __LINE__\nnamespace B { void f(char (*)[__LINE__]); }\n";
        let (_sm, file, _i, h) = collect_history(self_line, &[], false);
        let hazards = h.kept_hazards.get(&file).expect("kept_hazards");
        assert_eq!(hazards.len(), 2);
        let cut_end = (self_line.find("moved();").unwrap() + "moved();".len()) as u32;
        assert!(hazards[0].preprocessing, "#line __LINE__ is a preprocessing hazard");
        assert!(
            !h.has_line_reset_between(hazards[0], cut_end),
            "#line __LINE__ must NOT shield itself"
        );
        assert!(h.has_line_reset_between(hazards[1], cut_end));

        // 4. Repeated header: `#line 100` active only in first inclusion must NOT shield
        //    the second inclusion's `__LINE__`.
        let header = "#ifndef SECOND\nnamespace A {\nvoid moved();\n}\n#line 100\n#endif\nnamespace B { void f(char (*)[__LINE__]); }\n";
        let main = "#include \"h.h\"\n#define SECOND\n#include \"h.h\"\n";
        let (_sm, _main_file, _i, h) = collect_history(main, &[("h.h", header)], false);
        let (&h_file, hazards) =
            h.kept_hazards.iter().find(|(_, v)| v.len() == 2).expect("two inclusions of h.h");
        let _ = h_file;
        let cut_end = (header.find("moved();").unwrap() + "moved();".len()) as u32;
        let shielded: Vec<bool> =
            hazards.iter().map(|&site| h.has_line_reset_between(site, cut_end)).collect();
        assert_eq!(
            shielded.iter().filter(|&&b| b).count(),
            1,
            "only the inclusion that executed #line 100 should be shielded: {shielded:?}"
        );
    }
}
