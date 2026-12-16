//! One scan of the read file instances. Argument collection is raw: a
//! delimiter supplied by a different arm, file or macro must not turn a
//! declaration prefix into a macro argument in another configuration.
mod object_endpoint;
use super::export_annotation::Controls;
use super::macro_closure::{Flags, MacroClosure};
use super::pieces::Pieces;
use super::{
    CondKind, FileId, FxHashMap, FxHashSet, IncKind, IncOutcome, Interner, LexOptions, LexSeverity,
    Lexer, Loc, PpRecord, Punct, SkippedIncResolution, SourceManager, Symbol, TokFlags, TokKind,
    Token,
};

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Exit {
    Dirty,
    #[default]
    Inherit,
    Clean,
}

#[derive(Default)]
pub(super) struct TextShape {
    pub(super) external: std::collections::BTreeSet<String>,
    pub(super) controls: Controls,
    /// Whole-TU boundary-exit exclusions retained for the general-attribute
    /// route, which does not narrow exclusions per declaration segment.
    pub(super) exclusions: super::A6Deps,
    entry_exclusions: FxHashMap<FileId, super::A6Deps>,
    site_exclusions: FxHashMap<Loc, super::A6Deps>,
    complete: bool,
    args: Pieces,
    escaped: bool,
    exits: FxHashMap<Loc, Exit>,
    dirty: FxHashSet<FileId>,
    odd: FxHashSet<FileId>,
    scratch_odd: FxHashSet<FileId>,
    unbalanced_brackets: bool,
}

impl TextShape {
    pub(super) fn allows(&self, graph: &MacroClosure, name: &str) -> bool {
        let flags = graph.all_flags();
        self.complete
            && graph.complete()
            && !flags.intersects(Flags::OPENS_PAREN | Flags::CLOSES_PAREN | Flags::ESCAPED)
            && !self.escaped
            && (!flags.contains(Flags::PASTE)
                || !graph.can_form(name, graph.all_pieces(), &self.args))
    }

    pub(super) fn odd_scratch(&self, file: FileId) -> bool {
        self.scratch_odd.contains(&file)
    }

    pub(super) fn brackets_balanced(&self, graph: &MacroClosure) -> bool {
        !self.unbalanced_brackets && graph.brackets_balanced()
    }

    pub(super) fn odd(&self, file: FileId) -> bool {
        self.odd.contains(&file)
    }

    pub(super) fn entry(&self, file: FileId) -> bool {
        !self.dirty.contains(&file)
    }

    pub(super) fn entry_exclusions(&self, file: FileId) -> Option<&super::A6Deps> {
        self.entry_exclusions.get(&file)
    }

    pub(super) fn after(&self, hash: Loc, before: bool) -> bool {
        match self.exits.get(&hash) {
            Some(Exit::Dirty) => false,
            Some(Exit::Clean) => true,
            _ => before,
        }
    }

    pub(super) fn exit_is_clean(&self, hash: Loc) -> bool {
        self.exits.get(&hash) == Some(&Exit::Clean)
    }

    pub(super) fn site_exclusions(&self, hash: Loc) -> Option<&super::A6Deps> {
        self.site_exclusions.get(&hash)
    }

    pub(super) fn build(
        index: &super::NeutralityIndex<'_>,
        pp: &PpRecord,
        graph: &MacroClosure,
        arms: &super::CondArmMap,
        scratch: Option<&SourceManager>,
    ) -> Self {
        #[cfg(test)]
        cost::SHAPES.with(|n| n.set(n.get() + 1));
        let syms = Interner::new();
        let sm = index.sm;
        let mut scan = Scan {
            scratch: false,
            sm,
            opts: index.opts,
            objects: object_endpoint::Objects::new(index, pp),
            pp,
            arms,
            skipped: FxHashSet::default(),
            graph,
            syms: &syms,
            text: Self { controls: Controls::collect(index, pp, graph), ..Self::default() },
            conditions: pp
                .conds()
                .iter()
                .map(|c| (c.hash, (c.kind(), c.outcome() != kiln_pp::CondOutcome::Taken)))
                .collect(),
            sites: FxHashMap::default(),
            prior: FxHashMap::default(),
            inherited: FxHashMap::default(),
            seen: FxHashSet::default(),
        };
        for inc in pp.incs().iter().filter(|i| i.kind != IncKind::Embed) {
            if let Some(file) = inc.file {
                let base = match inc.outcome {
                    IncOutcome::Entered { base } => Some(base),
                    _ => None,
                };
                scan.sites.insert(inc.hash, (file, base));
            }
        }
        for inc in pp.skipped_inclusions() {
            if inc.kind != IncKind::Embed
                && let SkippedIncResolution::Found(f) = inc.resolution
            {
                scan.skipped.insert(inc.hash);
                scan.sites.insert(inc.hash, (f, None));
            }
        }
        if graph.all_flags().contains(Flags::BUILTIN) {
            for digit in b'0'..=b'9' {
                scan.text.args.insert(&char::from(digit).to_string());
            }
        }
        let mut roots: Vec<_> = pp
            .prefix_main_files()
            .iter()
            .copied()
            .chain(pp.main_file())
            .map(|f| (f, sm.loc(f, 0)))
            .collect();
        // Forced includes have no directive in the main file.
        roots.extend(pp.incs().iter().filter_map(|inc| match inc.outcome {
            IncOutcome::Entered { base } => Some((inc.file?, base)),
            _ => None,
        }));
        for (file, base) in roots {
            if !scan.seen.contains(&base) && scan.file(file, base).is_none() {
                return scan.text;
            }
        }
        // A header beginning with another include passes on its own
        // incoming state. Resolve these edges after all sites are known.
        scan.propagate_inherited_entries();
        // Loc and FileId are local to a source manager. Never interpret
        // a skipped header's tokens as recorded expansions or includes.
        if let Some(sm) = scratch {
            scan.scratch = true;
            scan.sm = sm;
            scan.seen.clear();
            for file in sm.file_ids() {
                if scan.file(file, sm.loc(file, 0)).is_none() {
                    return scan.text;
                }
            }
        }
        scan.text.complete = true;
        scan.text
    }
}

#[derive(Default, Clone)]
struct State {
    depth: usize,
    brackets: usize,
    exit: Exit,
    exit_deps: super::A6Deps,
    paste_run: bool,
    after_call: bool,
}

struct Branch {
    entry: State,
    joined: Option<State>,
    has_else: bool,
}

impl Branch {
    fn add(&mut self, arm: &State, text: &mut TextShape) -> Option<()> {
        let joined = self.joined.get_or_insert_with(|| arm.clone());
        if joined.depth != arm.depth {
            return None;
        }
        text.unbalanced_brackets |= joined.brackets != arm.brackets;
        joined.exit = joined.exit.min(arm.exit);
        if joined.exit == Exit::Dirty {
            joined.exit_deps = super::A6Deps::None;
        } else {
            joined.exit_deps.merge(&arm.exit_deps);
        }
        joined.paste_run |= arm.paste_run;
        joined.after_call |= arm.after_call;
        Some(())
    }
}

/// A recorded empty invocation may restore only its incoming exit.
/// Reject directives, nested expressions, and non-numeric arguments.
struct Pending {
    before: Exit,
    before_deps: super::A6Deps,
    end: Loc,
    numeric: bool,
    opened: bool,
    number: bool,
}

#[derive(Default)]
struct Stream {
    state: State,
    stack: Vec<Branch>,
    group: Vec<Symbol>,
    fed: bool,
    control: Option<Pending>,
    tail: Option<object_endpoint::Tail>,
    skipped: Vec<bool>,
    escaped: bool,
}

impl Stream {
    fn control_exit(&mut self, tok: Token, controls: &Controls) -> Option<(Exit, super::A6Deps)> {
        use TokKind::Punct as P;
        if self.state.depth == 0
            && let Some(&(end, numeric)) = controls.calls.get(&tok.span.lo)
        {
            self.control = Some(Pending {
                before: self.state.exit,
                before_deps: self.state.exit_deps.clone(),
                end,
                numeric,
                opened: false,
                number: false,
            });
            return None;
        }
        let mut c = self.control.take()?;
        match tok.kind {
            P(Punct::LParen) if !c.opened => c.opened = true,
            TokKind::PpNumber if c.opened && c.numeric => c.number = true,
            P(Punct::RParen) if c.opened && c.numeric == c.number && c.end == tok.span.lo => {
                return Some((c.before, c.before_deps));
            }
            _ => return None,
        }
        self.control = Some(c);
        None
    }

    fn publish(&mut self, text: &mut TextShape, syms: &Interner) {
        if self.fed {
            text.escaped |= self.escaped;
            for id in self.group.drain(..) {
                text.args.insert(syms.as_str(id));
            }
        }
        self.group.clear();
        self.escaped = false;
    }

    fn arm(&mut self, kind: CondKind, text: &mut TextShape, syms: &Interner) -> Option<()> {
        if self.state.depth > 0 {
            self.fed = true;
            self.publish(text, syms);
        }
        if kind.is_opener() {
            self.stack.push(Branch { entry: self.state.clone(), joined: None, has_else: false });
        } else {
            let mut branch = self.stack.pop()?;
            branch.add(&self.state, text)?;
            if kind == CondKind::Endif {
                if !branch.has_else {
                    let entry = branch.entry.clone();
                    branch.add(&entry, text)?;
                }
                self.state = branch.joined?;
            } else {
                self.state = branch.entry.clone();
                branch.has_else |= kind == CondKind::Else;
                self.stack.push(branch);
            }
        }
        self.fed = self.state.depth > 0;
        Some(())
    }
}

pub(super) fn conditional(name: &str) -> Option<CondKind> {
    match name {
        "if" | "ifdef" | "ifndef" => Some(CondKind::If),
        "elif" | "elifdef" | "elifndef" => Some(CondKind::Elif),
        "else" => Some(CondKind::Else),
        "endif" => Some(CondKind::Endif),
        _ => None,
    }
}

struct Scan<'a> {
    scratch: bool,
    objects: object_endpoint::Objects<'a>,
    pp: &'a PpRecord,
    arms: &'a super::CondArmMap,
    skipped: FxHashSet<Loc>,
    sm: &'a SourceManager,
    graph: &'a MacroClosure,
    syms: &'a Interner,
    opts: LexOptions,
    text: TextShape,
    conditions: FxHashMap<Loc, (CondKind, bool)>,
    sites: FxHashMap<Loc, (FileId, Option<Loc>)>,
    prior: FxHashMap<FileId, (Exit, super::A6Deps)>,
    inherited: FxHashMap<FileId, Vec<FileId>>,
    seen: FxHashSet<Loc>,
}

impl Scan<'_> {
    fn propagate_inherited_entries(&mut self) {
        let mut pending: Vec<_> = self.text.dirty.iter().copied().collect();
        while let Some(parent) = pending.pop() {
            for &child in self.inherited.get(&parent).into_iter().flatten() {
                if self.text.dirty.insert(child) {
                    pending.push(child);
                }
            }
        }
        let mut dep_pending: Vec<_> = self.text.entry_exclusions.keys().copied().collect();
        while let Some(parent) = dep_pending.pop() {
            if self.text.dirty.contains(&parent) {
                continue;
            }
            let Some(parent_deps) = self.text.entry_exclusions.get(&parent).cloned() else {
                continue;
            };
            if parent_deps.is_none() {
                continue;
            }
            for &child in self.inherited.get(&parent).into_iter().flatten() {
                if self.text.dirty.contains(&child) {
                    continue;
                }
                let entry = self.text.entry_exclusions.entry(child).or_default();
                let before = entry.clone();
                entry.merge(&parent_deps);
                if *entry != before {
                    dep_pending.push(child);
                }
            }
        }
    }

    fn odd(&mut self, file: FileId) {
        if self.scratch {
            self.text.scratch_odd.insert(file);
        } else {
            self.text.odd.insert(file);
        }
    }

    fn token(&mut self, file: FileId, flow: &mut Stream, tok: Token) -> Option<()> {
        use TokKind::Punct as P;
        let prior = if self.scratch { None } else { flow.control_exit(tok, &self.text.controls) };
        let state = &mut flow.state;
        flow.tail = None;
        let mut paste = false;
        match tok.kind {
            TokKind::Identifier(id) => {
                let name = self.syms.as_str(id);
                paste =
                    self.graph.id(name).is_some_and(|m| self.graph.reach(m).contains(Flags::PASTE));
                let odd = self.sm.span_text(tok.span) != Some(name);
                if odd {
                    self.odd(file);
                }
                if !self.scratch && state.depth == 0 && !odd && !paste {
                    flow.tail = Some(object_endpoint::Tail {
                        id,
                        at: tok.span.lo,
                        before: state.exit,
                        before_deps: state.exit_deps.clone(),
                        skipped: flow.skipped.last().copied().unwrap_or(false),
                    });
                }
                if state.depth > 0 {
                    flow.escaped |= odd;
                    flow.fed |= paste;
                    flow.group.push(id);
                }
            }
            TokKind::PpNumber if state.depth > 0 => {
                let s = self.sm.span_text(tok.span)?;
                flow.escaped |= s.contains('\\');
                flow.group.push(self.syms.intern(s));
            }
            P(Punct::LParen) => {
                if state.depth == 0 {
                    flow.fed = state.paste_run || state.after_call;
                }
                state.depth += 1;
            }
            P(Punct::LSquare) => state.brackets += 1,
            P(Punct::RSquare) if state.brackets == 0 => self.text.unbalanced_brackets = true,
            P(Punct::RSquare) => state.brackets -= 1,
            P(Punct::RParen) => state.depth = state.depth.checked_sub(1)?,
            _ => {}
        }
        state.paste_run = paste || (state.paste_run && matches!(tok.kind, TokKind::Identifier(_)));
        state.exit = if matches!(tok.kind, P(Punct::Semi | Punct::LBrace | Punct::RBrace)) {
            Exit::Clean
        } else {
            Exit::Dirty
        };
        state.exit_deps = super::A6Deps::None;
        if let Some((before, before_deps)) = prior {
            state.exit = before;
            state.exit_deps = before_deps;
        }
        let finish = state.depth == 0 && tok.kind == P(Punct::RParen);
        state.after_call = finish && flow.fed;
        if finish {
            flow.publish(&mut self.text, self.syms);
        }
        Some(())
    }

    fn include(&mut self, file: FileId, state: &mut State, hash: Loc) -> Option<()> {
        if state.depth != 0 || state.paste_run {
            return None;
        }
        self.text.unbalanced_brackets |= state.brackets != 0;
        if self.scratch {
            return Some(());
        }
        let Some(&(target, base)) = self.sites.get(&hash) else { return Some(()) };
        // A skipped-arm include cannot change this boundary if its exact
        // site is excluded. Scope that receipt to this site's exit and to
        // `target`'s entry (when entered from a non-clean state) rather than
        // charging unrelated files in the TU.
        if self.skipped.contains(&hash)
            && let lookup @ super::ArmTargetLookup::Target(_) =
                super::skipped_inclusion_lookup(self.sm, self.pp, self.arms, hash)
        {
            let mut site_dep = super::A6Deps::None;
            site_dep.insert_lookup(lookup);
            self.text.exclusions.merge(&site_dep);
            self.text.site_exclusions.entry(hash).or_default().merge(&site_dep);
            if state.exit != Exit::Dirty {
                state.exit_deps.merge(&site_dep);
            }
            if state.exit != Exit::Clean {
                self.text.entry_exclusions.entry(target).or_default().merge(&site_dep);
            }
            return Some(());
        }
        match state.exit {
            Exit::Dirty => {
                self.text.dirty.insert(target);
            }
            Exit::Inherit => {
                self.inherited.entry(file).or_default().push(target);
                if !state.exit_deps.is_none() {
                    self.text.entry_exclusions.entry(target).or_default().merge(&state.exit_deps);
                }
            }
            Exit::Clean => {
                if !state.exit_deps.is_none() {
                    self.text.entry_exclusions.entry(target).or_default().merge(&state.exit_deps);
                }
            }
        }
        let (exit, child_deps) = if let Some(base) = base {
            self.file(target, base)?
        } else {
            self.prior.get(&target).cloned().unwrap_or((Exit::Dirty, super::A6Deps::None))
        };
        self.text.exits.insert(hash, exit);
        if exit != Exit::Dirty && !child_deps.is_none() {
            self.text.site_exclusions.entry(hash).or_default().merge(&child_deps);
        }
        match exit {
            Exit::Clean => {
                state.exit = Exit::Clean;
                state.exit_deps = child_deps;
            }
            Exit::Dirty => {
                state.exit = Exit::Dirty;
                state.exit_deps = super::A6Deps::None;
            }
            Exit::Inherit => {
                if state.exit != Exit::Dirty {
                    state.exit_deps.merge(&child_deps);
                }
            }
        }
        Some(())
    }

    fn endpoint(&mut self, flow: &mut Stream) {
        if let Some(tail) = flow.tail.take() {
            let (exit, deps) = self.objects.apply(
                &mut self.text,
                self.graph,
                self.pp,
                self.arms,
                self.syms.as_str(tail.id),
                tail,
            );
            flow.state.exit = exit;
            flow.state.exit_deps = deps;
        }
    }

    fn directive(
        &mut self,
        file: FileId,
        flow: &mut Stream,
        hash: Loc,
        lex: &mut Lexer<'_>,
    ) -> Option<()> {
        self.endpoint(flow);
        flow.control = None;
        lex.set_in_directive(true);
        let word = lex.next();
        if word.is_eof() || word.kind == TokKind::Eod {
            lex.set_in_directive(false);
            return Some(());
        }
        let name = match word.kind {
            TokKind::Identifier(id) => self.syms.as_str(id),
            _ => "",
        };
        let is_define = name == "define";
        let is_include = matches!(name, "include" | "include_next" | "import" | "embed");
        let cond = conditional(name);
        if let Some(raw) = cond {
            let (kind, skipped) =
                if self.scratch { (raw, true) } else { *self.conditions.get(&hash)? };
            if !kind.is_opener() {
                flow.skipped.pop()?;
            }
            if kind != CondKind::Endif {
                flow.skipped.push(skipped);
            }
            flow.arm(kind, &mut self.text, self.syms)?;
        }
        if is_include {
            self.include(file, &mut flow.state, hash)?;
        }
        let mut operand = Stream::default();
        loop {
            let token = lex.next();
            if token.is_eof() || token.kind == TokKind::Eod {
                break;
            }
            if is_define {
                if let TokKind::Identifier(id) = token.kind
                    && self.sm.span_text(token.span) != Some(self.syms.as_str(id))
                {
                    self.odd(file);
                }
            } else if is_include || cond.is_some() || matches!(name, "line" | "pragma") {
                self.token(file, &mut operand, token)?;
            }
        }
        lex.set_in_directive(false);
        (operand.state.depth == 0).then_some(())
    }

    fn file(&mut self, file: FileId, base: Loc) -> Option<(Exit, super::A6Deps)> {
        if !self.seen.insert(base) {
            return None;
        }
        let mut flow = Stream::default();
        let syms = self.syms;
        let mut lex = Lexer::new(self.sm, syms, file, base, self.opts);
        lex.set_keep_comments(false);
        lex.set_record_comments(false);
        loop {
            let tok = lex.next();
            if tok.is_eof() {
                break;
            }
            if tok.kind == TokKind::Punct(Punct::Hash)
                && tok.flags.contains(TokFlags::START_OF_LINE)
            {
                self.directive(file, &mut flow, tok.span.lo, &mut lex)?;
            } else {
                self.token(file, &mut flow, tok)?;
            }
        }
        if !flow.stack.is_empty()
            || flow.state.depth != 0
            || flow.state.paste_run
            || lex.diagnostics().iter().any(|d| d.kind.severity() == LexSeverity::Error)
        {
            return None;
        }
        self.endpoint(&mut flow);
        self.text.unbalanced_brackets |= flow.state.brackets != 0;
        let exit = flow.state.exit;
        let deps = if exit == Exit::Dirty { super::A6Deps::None } else { flow.state.exit_deps };
        self.prior
            .entry(file)
            .and_modify(|(old_exit, old_deps)| {
                *old_exit = (*old_exit).min(exit);
                if *old_exit == Exit::Dirty {
                    *old_deps = super::A6Deps::None;
                } else {
                    old_deps.merge(&deps);
                }
            })
            .or_insert_with(|| (exit, deps.clone()));
        Some((exit, deps))
    }
}

#[cfg(test)]
pub(in super::super) mod cost {
    use crate::front_end::{FrontEndOptions, run_front_end};
    use crate::{ExternalMacroNeutrality, PlacementOptions};
    use std::cell::Cell;

    thread_local! {
        pub(in super::super) static CLOSURES: Cell<usize> = const { Cell::new(0) };
        pub(in super::super) static SHAPES: Cell<usize> = const { Cell::new(0) };
        pub(in super::super) static BYTES: Cell<usize> = const { Cell::new(0) };
    }

    #[test]
    fn wp5309_reuses_both_summaries_and_lexes_only_spelling_files() {
        let dir = std::env::temp_dir().join(format!("kiln-wp5309-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = r#"#include "unrelated.h"
#ifndef API
#ifdef _MSC_VER
#define API __declspec(dllexport)
#elif __has_attribute(visibility)
#define API __attribute__((visibility("default")))
#else
#define API
#endif
#endif
API int annotate();
"#;
        std::fs::write(dir.join("unrelated.h"), "int unrelated();\n".repeat(256)).unwrap();
        let file = dir.join("main.cpp");
        std::fs::write(&file, src).unwrap();
        let args = vec!["-fsyntax-only".into(), "-std=c++17".into(), file.display().to_string()];
        let options = FrontEndOptions {
            decl_extents: true,
            pp_record_resolve_skipped: true,
            ..FrontEndOptions::default()
        };
        let result = run_front_end("kiln++", &args, options, |fe| {
            CLOSURES.set(0);
            SHAPES.set(0);
            BYTES.set(0);
            for _ in 0..2 {
                let answer =
                    fe.external_macro_neutrality_with_options("API", &PlacementOptions::with_a6());
                assert_eq!(answer.verdict, ExternalMacroNeutrality::HeadNeutral);
            }
            (CLOSURES.get(), SHAPES.get(), BYTES.get())
        });
        std::fs::remove_dir_all(dir).unwrap();
        let report = result.unwrap();
        assert_eq!(report.errors, 0);
        assert_eq!(report.value, Some((1, 1, src.len() * 2)));
    }
}
