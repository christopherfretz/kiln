//! C++20 modules in the parser (spec/modules.md): module directive events,
//! export declarations ([module.interface]), and the cross-unit
//! deduplication of namespace-scope declarations by source position
//! (spec/modules.md §6).

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::decl_extents::{ModuleDeclExtent, ModuleDeclKind};
use kiln_lex::{Punct, TokKind};
use kiln_pp::DirectiveKind;
use kiln_sema::modules::Directive;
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
pub(crate) struct Rec {
    end: Key,
    pub(crate) ntoks: u32,
    pub(crate) lo: u32,
    pub(crate) hi: u32,
    pub(crate) unit: u16,
    /// No other record is of a part of it: not a namespace, a linkage
    /// specification or an export.
    pub(crate) leaf: bool,
    /// The hash of its tokens; `None` for a snapshot prefix's.
    text: Option<u64>,
    /// A function's signature ([`crate::same_text::signature`]).
    pub(crate) sig: Option<u64>,
    /// Its identifiers (`TokenSource::text_ids`).
    pub(crate) ids: (u32, u32),
}

/// A function's signature as its body starts; `None`: not understood.
#[derive(Clone, Copy, Debug)]
struct Head(Option<u64>);

/// The parser's module state (present once modules are active).
#[derive(Debug, Default)]
pub(crate) struct ParseModules {
    /// Module events not yet handed to sema: they are processed at the
    /// start of the next namespace-scope declaration.
    pending: Vec<Event>,
    /// Parsed declarations by start position.
    pub(crate) records: FxHashMap<Key, Vec<Rec>>,
    /// How many there are, and how many per unit.
    count: u32,
    pub(crate) counts: FxHashMap<u16, u32>,
    /// The signature of the function being defined, taken before its body
    /// while its tokens are still kept.
    head: Option<Head>,
    pub(crate) differing: crate::same_text::Differing,
}

/// What `module_before_decl` decided about the next declaration.
pub(crate) enum BeforeDecl {
    /// Another unit already parsed this text: its tokens were consumed.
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
    /// [`ParseModules::count`] before it.
    count: u32,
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
                leaf: false,
                text: None,
                sig: None,
                ids: (0, 0),
            };
            if let Some(m) = &mut self.mods {
                m.records.entry(key).or_default().push(rec);
            }
        }
    }

    /// At a namespace-scope declaration's start in a snapshot prefix
    /// (WP-1395): its first token's index and location, and the next
    /// declaration.
    pub(crate) fn pch_key_start(&mut self) -> Option<(usize, Loc, DeclId)> {
        let noted = self.s.records_prefix_keys();
        if !noted || self.at_eof() || self.in_replay() {
            return None;
        }
        let t = self.tok();
        if t.kind == TokKind::Punct(Punct::Semi) {
            return None;
        }
        Some((self.token_index(), t.span.lo, self.s.ast.decls.next_id()))
    }

    /// After it: notes the declaration for the prefix's keys.
    pub(crate) fn pch_key_end(&mut self, start: Option<(usize, Loc, DeclId)>) {
        let Some((pos0, at, first)) = start else { return };
        let pos = self.token_index();
        if self.in_replay() || pos <= pos0 {
            return;
        }
        let Ok(ntoks) = u32::try_from(pos - pos0) else { return };
        let end = self.tok_at(pos - 1).span.lo;
        let (lo, hi) = (first.index(), self.s.ast.decls.next_id().index());
        self.s.note_prefix_key(kiln_sema::modules::PrefixKey { start: at, end, ntoks, lo, hi });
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
    /// already parsed the same text (spec/modules.md §6).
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
        let text = self.token_source_mut().text_mark(at);
        if let Some((r, same_text)) = self.module_recorded(key, unit) {
            if let Some(h) = same_text {
                self.token_source_mut().text_pass(at + r.ntoks as usize, h);
            }
            for _ in 0..r.ntoks {
                self.bump();
            }
            // Every parse of the same text (a header re-entered under
            // `__need_*` macros redeclares the same typedef) becomes
            // visible: lookup may find any of them. If the text is not
            // known to be the same, every one of the same length.
            let same: Vec<(u32, u32)> = self.mods.as_ref().map_or_else(Vec::new, |m| {
                m.records.get(&key).map_or_else(Vec::new, |v| {
                    v.iter()
                        .filter(|o| {
                            o.unit != unit
                                && o.ntoks == r.ntoks
                                && o.end == r.end
                                && (same_text.is_none() || o.text.is_none() || o.text == same_text)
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
        self.token_source_mut().hold_from(at);
        let count = self.mods.as_mut().map_or(0, |m| {
            m.head = None;
            m.count
        });
        BeforeDecl::Parse(Some(DeclStart {
            key,
            pos: at,
            first: self.s.ast.decls.next_id(),
            text,
            count,
        }))
    }

    /// The record of another unit the declaration here is passed over
    /// for, and the hash of its tokens if they are the same.
    fn module_recorded(&mut self, key: Key, unit: u16) -> Option<(Rec, Option<u64>)> {
        let all = self.mods.as_ref()?.records.get(&key)?.iter().filter(|r| r.unit != unit);
        let recs: Vec<Rec> = all
            .clone()
            .filter(|r| {
                let e = self.peek(r.ntoks as usize - 1);
                e.kind != TokKind::Eof && self.module_key(e.span.lo) == Some(r.end)
            })
            .copied()
            .collect();
        // The last token of what is not the same text here.
        let last = all.filter(|r| r.leaf && r.end.exp.0 == key.exp.0).map(|r| r.end.exp.1).max();
        let note = |s: &mut kiln_sema::Sema| {
            if let Some(last) = last {
                s.module_note_text_differs(key.exp.0, key.exp.1, last);
            }
        };
        let Some(&first) = recs.first() else {
            note(&mut self.s);
            return None;
        };
        let again =
            |r: &Rec| self.mods.as_ref().is_some_and(|m| m.differing.is_again(unit, r.lo, r.hi));
        if recs.iter().any(again) {
            note(&mut self.s);
            return None;
        }
        let at = self.token_index();
        let text = self.token_source().text_ahead(at, at + first.ntoks as usize);
        let same = |r: &&Rec| r.ntoks == first.ntoks && r.text == text && text.is_some();
        if let Some(&r) = recs.iter().find(same) {
            return Some((r, text));
        }
        // A snapshot prefix's declaration: its text is not known.
        if let Some(&r) = recs.iter().find(|r| r.text.is_none()) {
            return Some((r, None));
        }
        note(&mut self.s);
        for r in &recs {
            if !self.text_differs(r, unit) {
                if unit == 0 {
                    self.s.module_warn_text_kept(r.lo, r.hi, self.loc());
                }
                return Some((first, None));
            }
        }
        None
    }

    /// Before the body of function `f`, defined at namespace scope: notes
    /// what tells it from other functions.
    pub(crate) fn module_before_body(&mut self, f: DeclId) {
        if self.mods.as_ref().is_none_or(|m| m.head.is_some()) || self.in_replay() {
            return;
        }
        let sig = self.module_signature(f, self.token_index());
        self.token_source_mut().hold_from(usize::MAX);
        if let Some(m) = &mut self.mods {
            m.head = Some(Head(sig));
        }
    }

    /// The signature of `f`, whose tokens up to `to` are kept.
    fn module_signature(&self, f: DeclId, to: usize) -> Option<u64> {
        let n = self.s.ast.decls.get(f);
        let all =
            n.kind() == DeclKind::FunctionTemplate || self.s.ast.described_template(f).is_some();
        let src = self.token_source();
        let toks = src.window(src.held(), to)?;
        crate::same_text::signature(toks, n.name().as_ident(), all, &self.kw, self.sm)
    }

    /// After a namespace-scope declaration: records it and checks the
    /// redeclarations it made.
    pub(crate) fn module_after_decl(&mut self, start: Option<DeclStart>) {
        self.s.module_check_links();
        let Some(st) = start else { return };
        let pos = self.token_index();
        if self.in_replay() || pos <= st.pos {
            return;
        }
        let Ok(ntoks) = u32::try_from(pos - st.pos) else { return };
        let end_tok = self.tok_at(pos - 1);
        let Some(end) = self.module_key(end_tok.span.lo) else { return };
        let mark = self.token_source_mut().text_mark(pos);
        let (lo, hi) = (st.first.index(), self.s.ast.decls.next_id().index());
        let (count, head) = self.mods.as_ref().map_or((0, None), |m| (m.count, m.head));
        let leaf = count == st.count;
        // A function that is only declared here.
        let declared = || {
            let is_fn = |k| matches!(k, DeclKind::Function | DeclKind::FunctionTemplate);
            let f = (lo..hi)
                .map(DeclId::new)
                .find(|&d| self.s.ast.decls.get(d).kind() != DeclKind::ParmVar)?;
            (leaf && is_fn(self.s.ast.decls.get(f).kind()))
                .then(|| self.module_signature(f, pos))
                .flatten()
        };
        let sig = head.map_or_else(declared, |h| h.0);
        self.token_source_mut().hold_from(usize::MAX);
        let rec = Rec {
            end,
            ntoks,
            lo,
            hi,
            unit: self.s.module_current_unit(),
            leaf,
            text: Some(text_between(st.text, mark, ntoks)),
            sig,
            ids: (st.text.ids, mark.ids),
        };
        if let Some(m) = &mut self.mods {
            m.count += 1;
            *m.counts.entry(rec.unit).or_default() += 1;
            m.head = None;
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
