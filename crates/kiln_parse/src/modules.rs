//! C++20 modules in the parser (spec/modules.md): module directive events,
//! export declarations ([module.interface]), and the cross-unit
//! deduplication of namespace-scope declarations by source position
//! (spec/modules.md §6).

use kiln_ast::DeclId;
use kiln_ast::decl_extents::{ModuleDeclExtent, ModuleDeclKind};
use kiln_lex::{Punct, TokKind};
use kiln_pp::DirectiveKind;
use kiln_sema::modules::Directive;
use kiln_source::fx::FxHashMap;
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, Span};

use crate::parser::Parser;
use crate::tokens::Event;

/// A token's position, stable across re-inclusions of its file: the
/// (file, offset) of its expansion and spelling locations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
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
    digest: u64,
    /// THROWAWAY: its identifiers and the ambient state before it.
    ids: (u32, u32),
    amb: u64,
    /// THROWAWAY (lazy): its shape, 255 unknown; its entries of `internals`.
    shape: u8,
    ints: (u32, u32),
    pos: usize,
}

/// THROWAWAY (lazy): one internal declaration.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
struct Internal {
    pos: usize,
    ntoks: u32,
    digest: u64,
    ids: (u32, u32),
    amb: u64,
    lo: u32,
    hi: u32,
}

/// The parser's module state (present once modules are active).
#[derive(Debug, Default)]
pub(crate) struct ParseModules {
    /// Module events not yet handed to sema: they are processed at the
    /// start of the next namespace-scope declaration.
    pending: Vec<Event>,
    /// Parsed declarations by start position.
    records: FxHashMap<Key, Vec<Rec>>,
    ix: kiln_sema::modules::NameIndex,
    /// THROWAWAY: a parsed function body's digest, by definition.
    bodies: FxHashMap<DeclId, (u32, u64)>,
    /// THROWAWAY: per unit, the records parsed again (by `lo`).
    must: FxHashMap<u16, std::collections::BTreeSet<u32>>,
    amb: (u64, u64),
    /// All records by unit.
    all: FxHashMap<u16, Vec<Rec>>,
    internals: Vec<Internal>,
    idlog: Vec<Symbol>,
    nrec: u32,
}

/// What [`Parser::module_before_decl`] saw at a declaration's start.
/// What `module_before_decl` decided about the next declaration.
pub(crate) enum BeforeDecl {
    /// Another unit already parsed this text: its tokens were consumed.
    Skipped,
    /// Parse it; `Some` when it is recorded for deduplication.
    Parse(Option<DeclStart>),
}

pub(crate) struct DeclStart {
    key: Key,
    pos: usize,
    first: DeclId,
    sum: u64,
    ids: u32,
    amb: u64,
    ints: u32,
    nrec: u32,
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
            let rec = Rec { end, ntoks: x.ntoks, lo: x.lo, hi: x.hi, unit, digest: x.digest, ids: (0, 0), amb: 0, shape: 255, ints: (0, 0), pos: 0 };
            if let Some(m) = &mut self.mods {
                m.records.entry(key).or_default().push(rec);
            }
        }
    }

    /// At a namespace-scope declaration's start in a snapshot prefix
    /// (WP-1395): its first token's index and location, and the next
    /// declaration.
    pub(crate) fn pch_key_start(&mut self) -> Option<(usize, Loc, DeclId, u64)> {
        let noted = self.s.records_prefix_keys();
        if !noted || self.at_eof() || self.in_replay() {
            return None;
        }
        let t = self.tok();
        if t.kind == TokKind::Punct(Punct::Semi) {
            return None;
        }
        Some((self.token_index(), t.span.lo, self.s.ast.decls.next_id(), self.p5893_sum(self.token_index())))
    }

    /// After it: notes the declaration for the prefix's keys.
    pub(crate) fn pch_key_end(&mut self, start: Option<(usize, Loc, DeclId, u64)>) {
        let Some((pos0, at, first, sum)) = start else { return };
        let pos = self.token_index();
        if self.in_replay() || pos <= pos0 {
            return;
        }
        let Ok(ntoks) = u32::try_from(pos - pos0) else { return };
        let end = self.tok_at(pos - 1).span.lo;
        let (lo, hi) = (first.index(), self.s.ast.decls.next_id().index());
        self.s.note_prefix_key(kiln_sema::modules::PrefixKey { start: at, end, ntoks, lo, hi, digest: self.p5893_digest(sum, pos, ntoks) });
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

    fn p5893_sum(&self, pos: usize) -> u64 {
        if crate::tokens::mode() & 1 == 0 { 0 } else { self.src.borrow_mut().sum_at(pos) }
    }

    /// `start`: the prefix hash at the first token; `end`: past the last.
    fn p5893_digest(&self, start: u64, end: usize, n: u32) -> u64 {
        if crate::tokens::mode() & 1 == 0 {
            return 0;
        }
        crate::tokens::digest(start, self.p5893_sum(end), n)
    }

    /// The body of `f` at the current token is one another unit defined
    /// `f` with: takes that definition and passes the body over.
    pub(crate) fn p5893_skip_body(&mut self, f: DeclId) -> bool {
        if crate::tokens::mode() & 512 == 0 || self.mods.is_none() || self.in_replay() {
            return false;
        }
        let Some(def) = self.s.p5893_other_def(f) else { return false };
        let at = self.token_index();
        let same = self.mods.as_ref().and_then(|m| m.bodies.get(&def)).is_some_and(|&(n, d)| {
            self.peek(n as usize - 1).kind != TokKind::Eof
                && self.p5893_digest(self.p5893_sum(at), at + n as usize, n) == d
        });
        if let Some(m) = &mut self.mods {
            m.ix.n[if same { 14 } else { 15 }] += 1;
        }
        if same {
            self.s.p5893_take_def(def);
            // The floating-point pragmas of the passed-over body go with it.
            let queued = self.fp_pragmas.len();
            self.skip_function_body();
            let here = self.loc();
            let mut i = 0;
            self.fp_pragmas.retain(|(at, _)| {
                i += 1;
                i <= queued || *at == here
            });
        }
        same
    }

    pub(crate) fn p5893_body_start(&self) -> (usize, u64) {
        (self.token_index(), if self.mods.is_some() { self.p5893_sum(self.token_index()) } else { 0 })
    }

    pub(crate) fn p5893_body_end(&mut self, f: DeclId, (pos, sum): (usize, u64)) {
        if crate::tokens::mode() & 512 == 0 || self.mods.is_none() || self.in_replay() {
            return;
        }
        let end = self.token_index();
        let n = (end - pos) as u32;
        let d = self.p5893_digest(sum, end, n);
        if let Some(m) = &mut self.mods
            && n > 0
        {
            m.bodies.insert(f, (n, d));
        }
    }

    fn p5893_amb(&mut self) -> u64 {
        if crate::tokens::mode() & 1024 == 0 {
            return 0;
        }
        let e = self.s.ambient_epoch() + 1;
        if self.mods.as_ref().is_some_and(|m| m.amb.0 != e) {
            let h = self.s.p5893_ambient();
            if let Some(m) = &mut self.mods {
                m.amb = (e, h);
            }
        }
        self.mods.as_ref().map_or(0, |m| m.amb.1)
    }

    /// THROWAWAY: a difference between `r` and the text here is seen:
    /// 1 tokens, 2 ambient state, 3 a name.
    fn p5893_seen(&mut self, r: &Rec) -> u8 {
        let at = self.token_index();
        if self.p5893_digest(self.p5893_sum(at), at + r.ntoks as usize, r.ntoks) != r.digest {
            return 1;
        }
        if self.p5893_amb() != r.amb {
            return 2;
        }
        let mut names = self.src.borrow().ids[r.ids.0 as usize..r.ids.1 as usize].to_vec();
        names.sort_unstable();
        names.dedup();
        let Some(mut x) = self.mods.take() else { return 0 };
        let ok = self.s.p5893_agree(&mut x.ix, &names, r.unit, r.lo, r.hi, true);
        self.mods = Some(x);
        if ok { 0 } else { 3 }
    }

    /// THROWAWAY (lazy): is a difference seen in an internal declaration of `r`?
    fn p5893_seen_lazy(&mut self, r: &Rec) -> u8 {
        let at = self.token_index();
        let Some(mut x) = self.mods.take() else { return 0 };
        let mut seen = 0;
        for i in r.ints.0..r.ints.1 {
            let e = x.internals[i as usize];
            let a = at + (e.pos - r.pos);
            if self.src.borrow().hash_of(a, a + e.ntoks as usize) != Some(e.digest) {
                seen = 1;
                break;
            }
            let mut names = x.idlog[e.ids.0 as usize..e.ids.1 as usize].to_vec();
            names.sort_unstable();
            names.dedup();
            if !self.s.p5893_agree(&mut x.ix, &names, r.unit, e.lo, e.hi, true) {
                seen = 3;
                break;
            }
        }
        // A block's own pragmas are not read yet: compare what is before it.
        self.mods = Some(x);
        if seen == 0 && self.p5893_amb() != r.amb { 2 } else { seen }
    }

    /// THROWAWAY: the narrow rule. True: skip `r` as main does.
    fn p5893_narrow(&mut self, r: &Rec) -> bool {
        let cur = self.s.module_current_unit();
        if self.mods.as_ref().and_then(|m| m.must.get(&cur)).is_some_and(|b| b.range(r.lo..r.hi).next().is_some()) {
            return false;
        }
        let lazy = crate::tokens::mode() & 4096 != 0;
        let shape = if lazy { r.shape } else { self.s.p5893_shape(r.lo, r.hi) };
        if shape == 0 || lazy && matches!(shape, 3 | 255) {
            return true;
        }
        let seen = if lazy { self.p5893_seen_lazy(r) } else { self.p5893_seen(r) };
        if let Some(m) = &mut self.mods {
            m.ix.n[7 + usize::from(seen)] += 1;
        }
        if seen == 0 {
            return true;
        }
        if shape == 1 {
            // A block that holds an internal declaration: look inside.
            return false;
        }
        // All or nothing: `r` and everything that names it.
        let Some(x) = self.mods.take() else { return true };
        let mut set = std::collections::BTreeSet::from([r.lo]);
        let mut names: kiln_source::fx::FxHashSet<Symbol> = self.s.p5893_names(r.lo, r.hi).into_iter().flatten().collect();
        let mut ok = self.s.p5893_names(r.lo, r.hi).is_some() && !self.s.p5893_passed(r.lo);
        let all = x.all.get(&r.unit).map_or(&[][..], Vec::as_slice);
        let mut again = true;
        while ok && again {
            again = false;
            for o in all {
                if set.contains(&o.lo) {
                    continue;
                }
                let (a, b) = (o.ids.0 as usize, o.ids.1 as usize);
                let uses = if lazy { x.idlog[a..b].iter().any(|s| names.contains(s)) } else { self.src.borrow().ids[a..b].iter().any(|s| names.contains(s)) };
                if !uses {
                    continue;
                }
                match self.s.p5893_shape(o.lo, o.hi) {
                    // A block: its declarations have records of their own.
                    1 | 3 => {}
                    2 if !self.s.p5893_passed(o.lo) => {
                        let Some(n) = self.s.p5893_names(o.lo, o.hi) else {
                            ok = false;
                            break;
                        };
                        set.insert(o.lo);
                        names.extend(n);
                        again = true;
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
        }
        self.mods = Some(x);
        if crate::tokens::mode() & 256 != 0 {
            let t: Vec<String> = (0..r.ntoks.min(12) as usize).map(|i| self.sm.span_text(self.peek(i).span).unwrap_or("?").to_owned()).collect();
            eprintln!("P5893 narrow seen {seen} ok {ok} set {} : {}", set.len(), t.join(" "));
        }
        if let Some(m) = &mut self.mods {
            m.ix.n[if ok { 11 } else { 12 }] += 1;
            if ok {
                m.must.entry(cur).or_default().extend(set);
            }
        }
        !ok
    }

    fn p5893_keep(&mut self, r: &Rec) -> bool {
        let m = crate::tokens::mode();
        let mut why = 0;
        if m & 1024 != 0 {
            let keep = !(m & 2048 != 0 && self.s.p5893_purview(r.lo)) && self.p5893_narrow(r);
            if let Some(x) = &mut self.mods {
                x.ix.n[0] += 1;
                x.ix.n[5] += u64::from(!keep);
            }
            return keep;
        }
        let kind = if m & 16 != 0 { self.s.p5893_definitions(r.lo, r.hi) } else { 1 };
        if m & 32 != 0 {
            why = 3;
        } else if m & 1 != 0 && self.p5893_digest(self.p5893_sum(self.token_index()), self.token_index() + r.ntoks as usize, r.ntoks) != r.digest {
            why = 3;
        } else if m & 2 != 0 && self.s.p5893_purview(r.lo) {
            why = 4;
        } else if m & 2 != 0 && self.s.p5893_internal(r.lo, r.hi) {
            why = 5;
        } else if kind == 0 {
            why = 6;
        } else if m & 4 != 0 || m & 64 != 0 && kind == 2 {
            let mut names: Vec<_> = (0..r.ntoks as usize)
                .filter_map(|i| match self.peek(i).kind {
                    TokKind::Identifier(s) => Some(s),
                    _ => None,
                })
                .collect();
            names.sort_unstable();
            names.dedup();
            if let Some(mut x) = self.mods.take() {
                if !self.s.p5893_agree(&mut x.ix, &names, r.unit, r.lo, r.hi, m & 8 != 0) {
                    why = 7;
                }
                self.mods = Some(x);
            }
        }
        if let Some(x) = &mut self.mods {
            x.ix.n[0] += 1;
            if why != 0 {
                x.ix.n[why] += 1;
                x.ix.n[why + 6] += u64::from(r.ntoks);
            }
        }
        if why != 0 && m & 256 != 0 {
            let t: Vec<String> = (0..r.ntoks.min(12) as usize).map(|i| self.sm.span_text(self.peek(i).span).unwrap_or("?").to_owned()).collect();
            eprintln!("P5893 refuse {why} {} {}", r.ntoks, t.join(" "));
        }
        why == 0
    }

    pub(crate) fn p5893_report(&self) {
        if crate::tokens::mode() & 128 != 0
            && let Some(x) = &self.mods
        {
            eprintln!("P5893 {:?} records {}", x.ix.n, x.records.values().map(Vec::len).sum::<usize>());
        }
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
        let hit = self.mods.as_ref().and_then(|m| {
            m.records.get(&key)?.iter().copied().find(|r| {
                r.unit != unit && {
                    let e = self.peek(r.ntoks as usize - 1);
                    e.kind != TokKind::Eof && self.module_key(e.span.lo) == Some(r.end)
                }
            })
        });
        let hit = hit.filter(|r| self.p5893_keep(r));
        if let Some(r) = hit {
            if let Some(m) = &mut self.mods {
                m.ix.n[1] += 1;
                m.ix.n[2] += u64::from(r.ntoks);
            }
            for _ in 0..r.ntoks {
                self.bump();
            }
            // Every parse of the same text (a header re-entered under
            // `__need_*` macros redeclares the same typedef) becomes
            // visible: lookup may find any of them.
            let same: Vec<(u32, u32)> = self.mods.as_ref().map_or_else(Vec::new, |m| {
                m.records.get(&key).map_or_else(Vec::new, |v| {
                    v.iter()
                        .filter(|o| if crate::tokens::mode() & 1024 != 0 && self.s.p5893_shape(o.lo, o.hi) == 2 { o.lo == r.lo } else { o.unit != unit && o.ntoks == r.ntoks && o.end == r.end })
                        .map(|o| (o.lo, o.hi))
                        .collect()
                })
            });
            for (lo, hi) in same {
                self.s.module_merge_range(DeclId::new(lo), DeclId::new(hi));
            }
            return BeforeDecl::Skipped;
        }
        if crate::tokens::mode() & 4096 != 0 {
            let p = self.token_index();
            self.src.borrow_mut().hold = p;
        }
        let (ints, nrec) = self.mods.as_ref().map_or((0, 0), |m| (m.internals.len() as u32, m.nrec));
        BeforeDecl::Parse(Some(DeclStart {
            ints,
            nrec,
            key,
            pos: self.token_index(),
            first: self.s.ast.decls.next_id(),
            sum: self.p5893_sum(self.token_index()),
            ids: self.src.borrow_mut().ids_at(self.token_index()),
            amb: self.p5893_amb(),
        }))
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
        let mut rec = Rec {
            shape: 255,
            ints: (st.ints, st.ints),
            pos: st.pos,
            end,
            ntoks,
            lo: st.first.index(),
            hi: self.s.ast.decls.next_id().index(),
            unit: self.s.module_current_unit(),
            digest: self.p5893_digest(st.sum, pos, ntoks),
            ids: (st.ids, self.src.borrow_mut().ids_at(pos)),
            amb: st.amb,
        };
        if crate::tokens::mode() & 4096 != 0
            && let Some(mut m) = self.mods.take()
        {
            m.nrec += 1;
            let block = m.nrec - 1 > st.nrec || rec.hi > rec.lo && self.s.p5893_block(rec.lo);
            if block {
                rec.ints.1 = m.internals.len() as u32;
                rec.shape = u8::from(rec.ints.1 > rec.ints.0);
            } else {
                let a = m.idlog.len() as u32;
                if self.src.borrow().idents_of(st.pos, pos, &mut m.idlog) {
                    rec.ids = (a, m.idlog.len() as u32);
                    rec.shape = self.s.p5893_shape(rec.lo, rec.hi);
                    if rec.shape == 2 {
                        if let Some(digest) = self.src.borrow().hash_of(st.pos, pos) {
                            m.internals.push(Internal { pos: st.pos, ntoks, digest, ids: rec.ids, amb: st.amb, lo: rec.lo, hi: rec.hi });
                            rec.ints.1 += 1;
                        } else {
                            rec.shape = 255;
                        }
                    }
                } else {
                    eprintln!("P5893 tokens not kept");
                }
            }
            self.mods = Some(m);
        }
        if let Some(m) = &mut self.mods {
            if crate::tokens::mode() & 1024 != 0 {
                m.all.entry(rec.unit).or_default().push(rec);
            }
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
            false
        };
        self.ext_locus(Some(e), loc);
        self.ext_finish_one(Some(e), begin);
        self.s.act_on_finish_export(e, block);
    }
}
