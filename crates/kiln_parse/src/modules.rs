//! C++20 modules in the parser (spec/modules.md): module directive events,
//! export declarations ([module.interface]), and the cross-unit
//! deduplication of namespace-scope declarations by source position
//! (spec/modules.md §6).

use kiln_ast::DeclId;
use kiln_ast::names::DeclName;
use kiln_ast::decl_extents::{ModuleDeclExtent, ModuleDeclKind};
use kiln_lex::{Punct, TokKind};
use kiln_pp::DirectiveKind;
use kiln_sema::modules::{Directive, TextScope};
use kiln_source::fx::FxHashMap;
use kiln_source::{FileId, Loc, Span};

use crate::parser::Parser;
use crate::same_text::{TextMark, text_between};
use crate::tokens::Event;

/// A token's position, stable across re-inclusions of its file: the
/// (file, offset) of its expansion and spelling locations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    exp: (FileId, u32),
    spell: (FileId, u32),
}

/// One parsed namespace-scope declaration.
#[derive(Clone, Copy, Debug)]
struct Rec {
    end: Key,
    ntoks: u32,
    lo: u32,
    hi: u32,
    unit: u16,
    /// No other record is of a part of it: not a namespace, a linkage
    /// specification or an export.
    leaf: bool,
    /// The hash of its tokens, of what its names mean, and where it stands.
    text: u64,
    seen: u64,
    scope: TextScope,
}

/// The parser's module state (present once modules are active).
#[derive(Debug, Default)]
pub(crate) struct ParseModules {
    /// Module events not yet handed to sema: they are processed at the
    /// start of the next namespace-scope declaration.
    pending: Vec<Event>,
    /// Parsed declarations by start position.
    records: FxHashMap<Key, Vec<Rec>>,
    /// How many there are.
    count: u32,
    /// A unit came as a declaration image: its templates are not known to
    /// ask, or not to ([`crate::text_names`]), and nothing is skipped.
    image: bool,
}

/// What `module_before_decl` decided about the next declaration.
pub(crate) enum BeforeDecl {
    /// Another unit already declared the same entities with this text: its
    /// tokens were consumed.
    Skipped,
    /// Parse it; `Some` when it is recorded for deduplication.
    Parse(Option<DeclStart>),
}

/// What [`Parser::module_before_decl`] saw at a declaration's start.
pub(crate) struct DeclStart {
    key: Key,
    pos: usize,
    first: DeclId,
    text: TextMark,
    scope: TextScope,
    /// [`ParseModules::count`] before it.
    count: u32,
}

/// [`DeclStart`] in a snapshot prefix (WP-1395): the first token's index
/// and location, and the next declaration.
pub(crate) struct PchStart {
    pos: usize,
    at: Loc,
    first: DeclId,
    text: TextMark,
    scope: TextScope,
    /// How many keys were noted before it.
    count: usize,
}

impl Parser<'_, '_> {
    /// Turns module tracking on (once).
    pub(crate) fn module_activate(&mut self) {
        if self.mods.is_none() {
            self.mods = Some(Box::default());
            self.s.module_activate();
            self.prefix_keys();
        }
    }

    /// The main file is a header unit being built (spec/modules.md
    /// §11.6): module tracking is on and unit 0 is a header unit.
    pub(crate) fn main_header_unit(&mut self) {
        self.module_activate();
        self.s.act_on_main_header_unit();
    }

    /// Records the keys of a restored snapshot's prefix (WP-1395), as a
    /// replay of it would have recorded its declarations.
    fn prefix_keys(&mut self) {
        let keys = self.s.take_prefix_keys();
        if keys.is_empty() {
            return;
        }
        let unit = self.s.module_current_unit();
        for x in keys {
            let (Some(key), Some(end)) = (self.module_key(x.start), self.module_key(x.end)) else {
                continue;
            };
            let rec = Rec {
                end,
                ntoks: x.ntoks,
                lo: x.lo,
                hi: x.hi,
                unit,
                leaf: x.leaf,
                text: x.text,
                seen: x.seen,
                scope: x.scope,
            };
            if let Some(m) = &mut self.mods {
                m.records.entry(key).or_default().push(rec);
            }
        }
    }

    /// At a namespace-scope declaration's start in a snapshot prefix
    /// (WP-1395).
    pub(crate) fn pch_key_start(&mut self) -> Option<PchStart> {
        let noted = self.s.records_prefix_keys();
        if !noted || self.at_eof() || self.in_replay() {
            return None;
        }
        let t = self.tok();
        if t.kind == TokKind::Punct(Punct::Semi) {
            return None;
        }
        let pos = self.token_index();
        let text = self.text_mark(pos);
        self.token_source_mut().text_open();
        Some(PchStart {
            pos,
            at: t.span.lo,
            first: self.s.ast.decls.next_id(),
            text,
            scope: self.s.module_text_scope(),
            count: self.s.prefix_key_count(),
        })
    }

    /// After it: notes the declaration for the prefix's keys.
    pub(crate) fn pch_key_end(&mut self, start: Option<PchStart>) {
        if let Some(st) = start {
            self.pch_key_note(&st);
            self.token_source_mut().text_close();
        }
    }

    fn pch_key_note(&mut self, st: &PchStart) {
        let pos = self.token_index();
        if self.in_replay() || pos <= st.pos {
            return;
        }
        let Ok(ntoks) = u32::try_from(pos - st.pos) else { return };
        let end = self.tok_at(pos - 1).span.lo;
        let mark = self.text_mark(pos);
        let mut names = self.token_source().text_names(st.text);
        let seen = self.s.module_names_seen(&mut names, st.first, None);
        let k = kiln_sema::modules::PrefixKey {
            start: st.at,
            end,
            ntoks,
            lo: st.first.index(),
            hi: self.s.ast.decls.next_id().index(),
            leaf: self.s.prefix_key_count() == st.count,
            text: text_between(st.text, mark, ntoks),
            seen,
            scope: st.scope,
        };
        self.s.note_prefix_key(k);
    }

    /// Queues a module event for the next declaration start.
    pub(crate) fn module_event(&mut self, e: Event) {
        self.module_activate();
        if let Some(m) = &mut self.mods {
            m.pending.push(e);
        }
    }

    /// Whether module events are waiting.
    pub(crate) fn module_pending(&self) -> bool {
        self.mods.as_ref().is_some_and(|m| !m.pending.is_empty())
    }

    /// Hands the queued module events to sema.
    pub(crate) fn module_flush(&mut self) {
        let Some(m) = &mut self.mods else { return };
        if m.pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut m.pending);
        for e in pending {
            match e {
                Event::ModuleDirective(d) => {
                    let lo = d.span.lo;
                    if let Some(at) = d.after_directive
                        && matches!(
                            d.kind,
                            DirectiveKind::GlobalFragment | DirectiveKind::Module { .. }
                        )
                    {
                        self.s.module_note_pp_directive(at);
                    }
                    self.ext_module_decl(&d);
                    let dir = match &d.kind {
                        DirectiveKind::Invalid => continue,
                        DirectiveKind::GlobalFragment => Directive::GlobalFragment,
                        DirectiveKind::Module { name, partition, .. } => Directive::Module {
                            name,
                            partition: partition.as_deref(),
                            kw_loc: d.kw.lo,
                        },
                        DirectiveKind::Private { span } => Directive::Private(span.lo),
                        DirectiveKind::Import { key, display, .. } => {
                            Directive::Import { key, display }
                        }
                    };
                    self.s.act_on_module_directive(lo, d.export, dir);
                    self.s.module_note_directive_end(d.end);
                }
                Event::UnitBegin { key, header, span, carried, image } => {
                    self.s.act_on_unit_begin(&key, header);
                    if let Some(c) = carried {
                        self.s.install_carried_constants(&c.path, &c.bytes, span.lo);
                    }
                    if let Some(i) = image {
                        self.mods.get_or_insert_default().image = true;
                        self.s.load_module_image(&i.path, &i.bytes, &i.files, span.lo, false);
                    }
                }
                Event::UnitEnd { key, image } => {
                    if let Some((i, span)) = image {
                        self.s.load_module_image(&i.path, &i.bytes, &i.files, span.lo, true);
                    }
                    self.s.act_on_unit_end(&key);
                }
                other => self.on_event(other),
            }
        }
    }

    /// The declaration-extent row of a module or import declaration
    /// (spec/ast.md §19.9); nothing when the table is off.
    fn ext_module_decl(&mut self, d: &kiln_pp::ModuleDirective) {
        if !self.ext_on() {
            return;
        }
        let kind = match &d.kind {
            DirectiveKind::Module { .. } => ModuleDeclKind::Module,
            DirectiveKind::Import { header: false, .. } => ModuleDeclKind::Import,
            DirectiveKind::Import { header: true, .. } => ModuleDeclKind::HeaderImport,
            _ => return,
        };
        let p = d.parts;
        let last = [p.semi, p.attrs, p.partition, p.name, d.kw]
            .into_iter()
            .find(|s| s.hi.is_valid())
            .unwrap_or(d.kw);
        let e = ModuleDeclExtent {
            full: Span::new(d.span.lo, last.hi),
            export: if d.export { d.span } else { Span::INVALID },
            keyword: d.kw,
            name: p.name,
            partition: p.partition,
            attrs: p.attrs,
            semi: p.semi,
            before: self.s.ast.decls.next_id().index(),
            kind,
        };
        self.s.ast.decl_extents.push_module_decl(e);
    }

    fn module_key(&self, loc: Loc) -> Option<Key> {
        let exp = self.sm.offset_of(self.sm.expansion_loc(loc))?;
        let spell = self.sm.offset_of(self.sm.spelling_loc(loc))?;
        Some(Key { exp, spell })
    }

    /// At the start of a namespace-scope declaration: processes the
    /// pending module events, then skips the declaration if another unit
    /// already declared the same entities with the same text
    /// (spec/modules.md §6).
    pub(crate) fn module_before_decl(&mut self) -> BeforeDecl {
        self.module_flush();
        if self.at_eof() {
            return BeforeDecl::Parse(None);
        }
        let t = self.tok();
        self.s.module_note_decl(t.span.lo);
        if self.in_replay() || t.kind == TokKind::Punct(Punct::Semi) {
            return BeforeDecl::Parse(None);
        }
        let Some(key) = self.module_key(t.span.lo) else { return BeforeDecl::Parse(None) };
        let unit = self.s.module_current_unit();
        let at = self.token_index();
        let text = self.text_mark(at);
        let scope = self.s.module_text_scope();
        if let Some((r, names)) = self.module_recorded(key, unit, scope) {
            self.token_source_mut().text_pass(at + r.ntoks as usize, r.text, &names);
            for _ in 0..r.ntoks {
                self.bump();
            }
            // Every parse of the same text (a header re-entered under
            // `__need_*` macros redeclares the same typedef) becomes
            // visible: lookup may find any of them.
            let same: Vec<(u32, u32)> = self.mods.as_ref().map_or_else(Vec::new, |m| {
                m.records.get(&key).map_or_else(Vec::new, |v| {
                    v.iter()
                        .filter(|o| {
                            o.unit != unit
                                && (o.ntoks, o.text, o.seen, o.scope)
                                    == (r.ntoks, r.text, r.seen, r.scope)
                        })
                        .map(|o| (o.lo, o.hi))
                        .collect()
                })
            });
            for (lo, hi) in same {
                self.s.module_merge_range(DeclId::new(lo), DeclId::new(hi));
            }
            return BeforeDecl::Skipped;
        }
        self.token_source_mut().text_open();
        BeforeDecl::Parse(Some(DeclStart {
            key,
            pos: at,
            first: self.s.ast.decls.next_id(),
            text,
            scope,
            count: self.mods.as_ref().map_or(0, |m| m.count),
        }))
    }

    /// The record of another unit whose declarations the tokens here
    /// declare again: the same tokens in the same namespace, and entities
    /// that the two units share. Anything else is parsed, and sema tells
    /// whether it declares the same entity.
    fn module_recorded(&mut self, key: Key, unit: u16, scope: TextScope) -> Option<(Rec, Vec<(DeclName, bool)>)> {
        self.s.module_text_differs(None);
        self.s.module_text_again(None);
        let recs: Vec<Rec> = {
            let all = self.mods.as_ref().filter(|m| !m.image)?.records.get(&key)?;
            all.iter().filter(|r| r.unit != unit).copied().collect()
        };
        // The last token of what is parsed again.
        let last = recs.iter().filter(|r| r.leaf && r.end.exp.0 == key.exp.0);
        let last = last.map(|r| r.end.exp.1).max();
        let at = self.token_index();
        let mut differs = !recs.is_empty();
        for r in recs {
            let e = self.peek(r.ntoks as usize - 1);
            if e.kind == TokKind::Eof || self.module_key(e.span.lo) != Some(r.end) {
                continue;
            }
            let text = self.token_source().text_ahead(at, at + r.ntoks as usize);
            if text != Some(r.text) {
                continue;
            }
            differs = false;
            if r.scope != scope || !self.s.module_text_shared(r.lo, r.hi) {
                continue;
            }
            let written = self.text_names_ahead(at, at + r.ntoks as usize);
            let now = self.s.ast.decls.next_id();
            let seen =
                self.s.module_names_seen(&mut written.clone(), now, Some(DeclId::new(r.lo)));
            if seen == r.seen && seen != 0 {
                return Some((r, written));
            }
            self.s.module_text_again(Some((r.lo, r.hi)));
        }
        let start = differs.then(|| self.loc());
        self.s.module_text_differs(start);
        if let Some(last) = last {
            self.s.module_note_text_differs(key.exp.0, key.exp.1, last);
        }
        None
    }

    /// After a namespace-scope declaration: records it and checks the
    /// redeclarations it made.
    pub(crate) fn module_after_decl(&mut self, start: Option<DeclStart>) {
        self.s.module_check_links();
        if let Some(st) = start {
            self.module_record(&st);
            self.token_source_mut().text_close();
        }
    }

    fn module_record(&mut self, st: &DeclStart) {
        let pos = self.token_index();
        if self.in_replay() || pos <= st.pos {
            return;
        }
        let Ok(ntoks) = u32::try_from(pos - st.pos) else { return };
        let end_tok = self.tok_at(pos - 1);
        let Some(end) = self.module_key(end_tok.span.lo) else { return };
        let mark = self.text_mark(pos);
        let mut names = self.token_source().text_names(st.text);
        let seen = self.s.module_names_seen(&mut names, st.first, None);
        let rec = Rec {
            end,
            ntoks,
            lo: st.first.index(),
            hi: self.s.ast.decls.next_id().index(),
            unit: self.s.module_current_unit(),
            leaf: self.mods.as_ref().is_some_and(|m| m.count == st.count),
            text: text_between(st.text, mark, ntoks),
            seen,
            scope: st.scope,
        };
        if let Some(m) = &mut self.mods {
            m.count += 1;
            m.records.entry(st.key).or_default().push(rec);
        }
    }

    /// `export` declaration ([module.interface]/1): `export { ... }` or
    /// `export declaration`.
    pub(crate) fn parse_export_declaration(&mut self) {
        self.module_activate();
        // A braceless `export` leaves the lead to the declaration it
        // contains (spec/ast.md §19.3).
        let begin = self.ext_lead.unwrap_or_else(|| self.loc());
        let loc = self.bump().span.lo;
        let e = self.s.act_on_start_export(loc);
        let block = if let Some(open) = self.eat(Punct::LBrace) {
            self.ext_drop_lead();
            while !self.at(Punct::RBrace) && !self.at_eof() {
                self.parse_external_declaration();
            }
            self.reject_unused_pragmas_unqualified_id();
            self.expect_closing(Punct::RBrace, Punct::LBrace, open);
            self.ext_body(Some(e), open);
            true
        } else {
            self.parse_external_declaration();
            self.s.note_lexical_body(e, loc, self.prev_lo());
            false
        };
        self.ext_locus(Some(e), loc);
        self.ext_finish_one(Some(e), begin);
        self.s.act_on_finish_export(e, block);
    }
}
