//! The parser side of the declaration-extent table (spec/ast.md §19,
//! WP-2090).
//!
//! A declaration's first token is taken where the `declaration` (or
//! member-declaration, block declaration, parameter, ...) begins: the
//! outermost construct that starts it notes it as the pending lead
//! ([`Parser::ext_lead`]), a prefix construct (a template head, a
//! braceless `extern "C"` or `export`, `__extension__`) keeps an earlier
//! lead for the declaration nested in it, and the construct that makes
//! the declaration takes it ([`Parser::ext_begin`]). Each row is built
//! piecewise where its parts are known (the name at the declarator-id,
//! the body at its braces, the own range at the end of the
//! init-declarator) and completed at the declaration's last token
//! ([`Parser::ext_finish`]). Every helper is one branch when recording
//! is off; the lead bookkeeping (a `Loc` move) runs regardless.

use kiln_ast::decl_extents::{DeclEnd, DeclExtent, NamespaceHead};
use kiln_ast::ids::LambdaId;
use kiln_ast::{AttrId, DeclId};
use kiln_lex::{Punct, TokKind};
use kiln_sema::declspec::{DeclSpec, Declarator};
use kiln_sema::lambda::LambdaIntroducer;
use kiln_source::{Loc, Span};

use crate::keywords::Kw;
use crate::parser::Parser;

impl Parser<'_, '_> {
    /// True when the table records.
    #[inline]
    pub(crate) fn ext_on(&self) -> bool {
        self.s.ast.decl_extents.is_on()
    }

    /// Notes the current token as the first of the declaration about to
    /// be parsed, unless an enclosing prefix construct noted one.
    #[inline]
    pub(crate) fn ext_lead(&mut self) {
        if self.ext_lead.is_none() {
            let loc = self.loc();
            self.ext_lead = Some(loc);
            self.note_ambient_entry(loc);
        }
    }

    /// The first token of the declaration starting here: the pending
    /// lead (taken), or the current token.
    #[inline]
    pub(crate) fn ext_begin(&mut self) -> Loc {
        if let Some(loc) = self.ext_lead.take() {
            loc
        } else {
            let loc = self.loc();
            self.note_ambient_entry(loc);
            loc
        }
    }

    /// Drops a lead no declaration took (a construct that declares
    /// nothing, an error).
    #[inline]
    pub(crate) fn ext_drop_lead(&mut self) {
        if let Some(loc) = self.ext_lead.take()
            && self.ambient_lead_stack.last().is_some_and(|e| e.0 == loc)
        {
            self.ambient_lead_stack.pop();
        }
    }

    /// The end of the last token consumed and what it is.
    pub(crate) fn ext_last(&self) -> (Loc, DeclEnd) {
        let end = self.prev_end();
        let kind = match self.pos().checked_sub(1).map(|i| self.tok_at(i).kind) {
            Some(TokKind::Punct(Punct::Semi)) => DeclEnd::Semi,
            Some(TokKind::Punct(Punct::RBrace)) => DeclEnd::Brace,
            _ => DeclEnd::Other,
        };
        (end, kind)
    }

    /// Runs `f` inside a declaration-order exempt region (class body, delayed
    /// complete-class contexts, named enumeration's enum-base, or function's
    /// trailing requires-clause; spec/ast.md §4.6, WP-4760).
    #[inline]
    pub(crate) fn with_decl_order_exempt<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.decl_order_exempt_depth += 1;
        let r = f(self);
        self.decl_order_exempt_depth -= 1;
        r
    }

    /// Records `locus` as declaration `d`'s point of declaration
    /// ([basic.scope.pdecl], spec/ast.md §4.6, §19.2; WP-3930), unless the
    /// row already carries one.
    #[inline]
    pub(crate) fn ext_locus(&mut self, d: Option<DeclId>, locus: Loc) {
        if let Some(d) = d
            && locus.is_valid()
            && let Some(e) = self.ext_row(d)
            && !e.locus.is_valid()
        {
            e.locus = locus;
        }
    }

    /// [`Self::ext_locus`] for `d` and, when `d` is a structured binding
    /// declaration, each of its bindings.
    pub(crate) fn ext_locus_with_bindings(&mut self, d: Option<DeclId>, locus: Loc) {
        let Some(d) = d else { return };
        if !self.ext_on() || !locus.is_valid() {
            return;
        }
        self.ext_locus(Some(d), locus);
        if let Some(list) = self.s.ast.decls.decomp_bindings(d) {
            let bindings: Vec<DeclId> = self.s.ast.lists.iter::<DeclId>(list).collect();
            for b in bindings {
                self.ext_locus(Some(b), locus);
            }
        }
    }

    /// `d`'s row (created when missing, and shared with the template `d`
    /// is the pattern of), when recording.
    pub(crate) fn ext_row(&mut self, d: DeclId) -> Option<&mut DeclExtent> {
        if !self.ext_on() {
            return None;
        }
        if self.s.ast.decl_extents.get(d).is_none() {
            if let Some(e) = self.s.ast.decl_extents.entry(d) {
                e.order_exempt = self.decl_order_exempt_depth > 0;
            }
            if let Some(t) = self.s.ast.described_template(d) {
                self.s.ast.decl_extents.share(t, d);
            }
        }
        self.s.ast.decl_extents.get_mut(d)
    }

    /// A declaration of `d` written after an earlier one that the AST
    /// keeps under the same id (an explicit instantiation of a
    /// specialization, a repeated explicit or partial specialization, an
    /// opaque enumeration redeclared) begins: when `d` has a row, the
    /// writes that follow go to a new row of its own, and the earlier
    /// declaration keeps its row (spec/ast.md §19.1; WP-2470).
    pub(crate) fn ext_redecl(&mut self, d: DeclId) {
        if self.ext_on() && self.s.ast.decl_extents.get(d).is_some() {
            self.s.ast.decl_extents.redeclare(d);
            if let Some(e) = self.s.ast.decl_extents.get_mut(d) {
                e.order_exempt = self.decl_order_exempt_depth > 0;
            }
        }
    }

    /// Records `attrs`, written on the explicit instantiation of `d` whose
    /// row is `d`'s last, on that row as written: each one's kind and its
    /// extent ([`kiln_ast::decl_extents::WrittenAttr`]; spec/ast.md §19.2;
    /// WP-2541). Sema merges them onto the specialization, which keeps
    /// only their locations; an attribute dropped on the way (one clang
    /// ignores after the declarator) is still written here.
    pub(crate) fn ext_attrs<'a>(&mut self, d: DeclId, attrs: impl IntoIterator<Item = &'a AttrId>) {
        if !self.ext_on() {
            return;
        }
        for &a in attrs {
            let Some(&(_, end)) = self.attr_ends.iter().rev().find(|(x, _)| *x == a) else {
                continue;
            };
            let n = *self.s.ast.attrs.get(a);
            let w = kiln_ast::decl_extents::WrittenAttr {
                kind: n.kind,
                syntax: n.syntax,
                span: Span::new(n.loc, end),
            };
            self.s.ast.decl_extents.add_attr(d, w);
        }
    }

    /// The rows of the namespaces one definition opens (spec/ast.md
    /// §19.4): `namespace a::b::c { }` gives each the whole definition and
    /// the one brace pair, `b` and `c` qualified by the names before
    /// theirs.
    pub(crate) fn ext_namespace_rows(
        &mut self,
        opened: &[DeclId],
        name_spans: &[Span],
        open: Loc,
        rbrace: Loc,
        begin: Loc,
    ) {
        let first = name_spans.first().map_or(Loc::INVALID, |s| s.lo);
        for (i, &ns) in opened.iter().enumerate() {
            self.ext_body(Some(ns), open);
            self.s.ast.decl_extents.set_namespace_rbrace(ns, rbrace);
            let name = name_spans.get(i).copied().unwrap_or_default();
            let qual = if i == 0 { Loc::INVALID } else { first };
            if let Some(e) = self.ext_row(ns) {
                e.name = name;
                e.qual = qual;
                e.locus = if name.hi.is_valid() { name.hi } else { open };
            }
        }
        self.ext_finish(opened, begin);
    }

    /// The headers of the namespaces one definition opens, recorded
    /// together before its body (spec/ast.md §19.4; WP-3850): each
    /// opening's `inline` (`kws`, in `opened` order), the `namespace`
    /// keyword `ns_kw` and the header's `flags` they share.
    pub(crate) fn ext_namespace_heads(
        &mut self,
        opened: &[DeclId],
        kws: impl Iterator<Item = Option<Loc>>,
        ns_kw: Loc,
        flags: u8,
    ) {
        for (&ns, kw) in opened.iter().zip(kws) {
            let head = NamespaceHead {
                namespace_kw: ns_kw,
                inline_kw: kw.unwrap_or(Loc::INVALID),
                rbrace: Loc::INVALID,
                flags,
            };
            self.s.ast.decl_extents.set_namespace_head(ns, head);
        }
    }

    /// The flags of the namespace header starting at the current token
    /// (`inline` or `namespace`), read ahead up to its `{` (spec/ast.md
    /// §19.4; WP-3850): [`NamespaceHead::HAS_ATTRS`] for an
    /// attribute-specifier, [`NamespaceHead::NOT_SPELLED`] for a token from
    /// a macro or file text other than whitespace and comments between
    /// two tokens. Lookahead only (no token is consumed and no event
    /// fires before its token is); 0 when recording is off.
    pub(crate) fn ext_namespace_scan(&self) -> u8 {
        if !self.ext_on() {
            return 0;
        }
        let mut flags = 0;
        let mut depth = 0u32;
        let mut prev: Option<Span> = None;
        // A header is a handful of tokens; the cap bounds a runaway one.
        for k in 0..4096 {
            let t = self.peek(k);
            match t.kind {
                TokKind::Eof => break,
                TokKind::Punct(Punct::Semi | Punct::Equal) if depth == 0 => break,
                TokKind::Punct(Punct::LSquare) => {
                    flags |= NamespaceHead::HAS_ATTRS;
                    depth += 1;
                }
                TokKind::Punct(Punct::LParen) => depth += 1,
                TokKind::Punct(Punct::RParen | Punct::RSquare) => depth = depth.saturating_sub(1),
                _ => {}
            }
            if matches!(self.kw_of(t), Some(Kw::Attribute | Kw::Declspec | Kw::Alignas)) {
                flags |= NamespaceHead::HAS_ATTRS;
            }
            if self.sm.is_macro_loc(t.span.lo)
                || prev.is_some_and(|p| !self.only_blank_between(p.hi, t.span.lo))
            {
                flags |= NamespaceHead::NOT_SPELLED;
            }
            if depth == 0 && t.kind == TokKind::Punct(Punct::LBrace) {
                break;
            }
            prev = Some(t.span);
        }
        flags
    }

    /// True when the file text from `hi` to `lo` (the end of one token
    /// and the start of the next, both spelled in one file) holds only
    /// whitespace, comments and line splices.
    fn only_blank_between(&self, hi: Loc, lo: Loc) -> bool {
        if self.sm.is_macro_loc(hi) || hi.to_raw() > lo.to_raw() {
            return false;
        }
        let Some(text) = self.sm.span_text(Span::new(hi, lo)) else { return false };
        let b = text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            match (b[i], b.get(i + 1)) {
                (b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c', _) => i += 1,
                (b'\\', Some(b'\n' | b'\r')) => i += 2,
                (b'/', Some(b'/')) => {
                    while i < b.len() && b[i] != b'\n' {
                        i += if b[i] == b'\\' { 2 } else { 1 };
                    }
                }
                (b'/', Some(b'*')) => match text[i + 2..].find("*/") {
                    Some(e) => i += e + 4,
                    None => return false,
                },
                _ => return false,
            }
        }
        true
    }

    /// Completes the rows of `decls`, one declaration that began at
    /// `begin` and ends at the last token consumed: `full`, `end`, and
    /// `own` where no narrower part was recorded.
    pub(crate) fn ext_finish(&mut self, decls: &[DeclId], begin: Loc) {
        if !self.ext_on() || decls.is_empty() {
            return;
        }
        let (hi, end) = self.ext_last();
        let full = Span::new(begin, hi);
        for &d in decls {
            if let Some(e) = self.ext_row(d) {
                e.full = full;
                e.end = end;
                if !e.own.lo.is_valid() {
                    e.own = full;
                }
                if !e.locus.is_valid() {
                    e.locus = hi;
                }
            }
        }
        self.finish_ambient_for_decls(decls, begin);
    }

    /// [`Self::ext_finish`] for a declaration that ends without a `;`
    /// or `}` of its own (a parameter, a condition, an enumerator, a
    /// template parameter): its last token is never either, even when
    /// it is the `}` of an initializer.
    pub(crate) fn ext_finish_inner(&mut self, d: Option<DeclId>, begin: Loc) {
        let Some(d) = d else { return };
        self.ext_finish(&[d], begin);
        if let Some(e) = self.ext_row(d) {
            e.end = DeclEnd::Other;
        }
    }

    /// [`Self::ext_finish`] for one declaration.
    #[inline]
    pub(crate) fn ext_finish_one(&mut self, d: Option<DeclId>, begin: Loc) {
        if let Some(d) = d {
            self.ext_finish(&[d], begin);
        }
    }

    /// The declarator part of declarator `decl`'s entity `d`: its name,
    /// its own range from the declarator's start to the last token
    /// consumed, and the end of the decl-specifier-seq `specs_end`.
    pub(crate) fn ext_declarator(&mut self, d: Option<DeclId>, decl: &Declarator, specs_end: Loc) {
        let Some(d) = d else { return };
        if !self.ext_on() {
            return;
        }
        let own = Span::new(decl.loc, self.prev_end());
        let (name, qual) = (decl.id_span, decl.id_qual);
        if let Some(e) = self.ext_row(d) {
            // A `= default;` definition's own part ends with its body,
            // before the `;`.
            e.own = if e.body.lo.is_valid() { Span::new(own.lo, e.body.hi) } else { own };
            e.name = name;
            e.qual = qual;
            e.specs_end = specs_end;
        }
    }

    /// The for-range-declaration ([stmt.ranged]) of loop variable `v`
    /// (and its bindings): it began at `begin`, and its declarator ended
    /// at `end`, before the `:` and the range parsed ahead of the
    /// variable's declaration.
    pub(crate) fn ext_for_range_var(
        &mut self,
        v: Option<DeclId>,
        decl: &Declarator,
        (begin, specs_end, end): (Loc, Loc, Loc),
    ) {
        let Some(v) = v else { return };
        if !self.ext_on() {
            return;
        }
        let locus = self.prev_end();
        if let Some(e) = self.ext_row(v) {
            e.full = Span::new(begin, end);
            e.own = Span::new(decl.loc, end);
            e.name = decl.id_span;
            e.qual = decl.id_qual;
            e.specs_end = specs_end;
            e.locus = locus;
            e.end = DeclEnd::Other;
        }
        self.ext_bindings_inner(v);
    }

    /// The label `l` its labeled statement declares ([stmt.label]/1): its
    /// row runs from `begin` (its attribute-specifier-seq, or else its
    /// identifier `name`) to the last token consumed (the `:`, or the GNU
    /// attributes after it). A label declared by `__label__` before
    /// ([`Self::ext_local_labels`]) gets a second row; a redefinition (an
    /// error) leaves the first definition's row alone (WP-2630).
    pub(crate) fn ext_label(&mut self, l: DeclId, begin: Loc, name: Span) {
        if !self.ext_on() {
            return;
        }
        match self.s.ast.decl_extents.get(l).map(|e| e.end) {
            Some(DeclEnd::Other) => return,
            Some(_) => self.ext_redecl(l),
            None => {}
        }
        let full = Span::new(begin, self.prev_end());
        if let Some(e) = self.ext_row(l) {
            e.full = full;
            e.own = full;
            e.name = name;
            e.locus = if name.hi.is_valid() { name.hi } else { full.hi };
            e.end = DeclEnd::Other;
        }
    }

    /// The labels of a GNU local label declaration (`__label__ a, b;`)
    /// that began at `begin` and ends at the last token consumed: each
    /// shares the declaration's range, its own part its identifier
    /// (WP-2630).
    pub(crate) fn ext_local_labels(&mut self, labels: &[(DeclId, Span)], begin: Loc) {
        if !self.ext_on() {
            return;
        }
        for &(l, name) in labels {
            if let Some(e) = self.ext_row(l) {
                e.own = name;
                e.name = name;
                e.locus = name.hi;
            }
        }
        let decls: Vec<DeclId> = labels.iter().map(|&(l, _)| l).collect();
        self.ext_finish(&decls, begin);
    }

    /// The result name `r` of a postcondition ([dcl.contract.res]/1): its
    /// row is its result-name-introducer, from the identifier `name` to
    /// the `:` just consumed (WP-2630).
    pub(crate) fn ext_contract_result(&mut self, r: DeclId, name: Span) {
        if !self.ext_on() {
            return;
        }
        let full = Span::new(name.lo, self.prev_end());
        if let Some(e) = self.ext_row(r) {
            e.full = full;
            e.own = full;
            e.name = name;
            e.locus = full.hi;
            e.end = DeclEnd::Other;
        }
    }

    /// The init-captures of lambda `id` ([expr.prim.lambda.capture]/6),
    /// as written in `intro`: each declares a variable as if by `auto
    /// name initializer`, so its row has its name, and its own and full
    /// range from its first token (`&`, `...` or the name) to its
    /// initializer's last.
    pub(crate) fn ext_init_captures(&mut self, id: LambdaId, intro: &LambdaIntroducer) {
        if !self.ext_on() {
            return;
        }
        let locus = self.prev_end();
        let vars: Vec<(Loc, DeclId)> = self
            .s
            .ast
            .exprs
            .lambdas
            .get(id)
            .captures
            .iter()
            .filter(|c| c.init)
            .filter_map(|c| Some((c.loc, c.var?)))
            .collect();
        for cap in &intro.captures {
            let (Some((sym, nloc)), Some(_)) = (cap.name, &cap.init) else { continue };
            let Some(&(_, v)) = vars.iter().find(|&&(l, _)| l == nloc) else { continue };
            let len = u32::try_from(self.s.ast.symbols().as_str(sym).len()).unwrap_or(0);
            let name = Span::new(nloc, nloc.with_offset(len));
            let full = Span::new(cap.loc, self.token_span_at(cap.end).hi);
            if let Some(e) = self.ext_row(v) {
                e.full = full;
                e.own = full;
                e.name = name;
                e.locus = locus;
                e.end = DeclEnd::Other;
            }
        }
    }

    /// The declarator part of member declarator `decl` and of the
    /// function `target` it declares or befriends (when another decl),
    /// each pushed to `out`.
    pub(crate) fn ext_member(
        &mut self,
        decl: Option<DeclId>,
        target: Option<DeclId>,
        d: &Declarator,
        specs_end: Loc,
        out: &mut Vec<DeclId>,
    ) {
        // A friend naming a function declared before it (`friend B::~B();`
        // naming B's destructor) made no declaration of its own: the
        // earlier declaration keeps its row.
        let earlier = |t: DeclId| {
            self.s.ast.decl_extents.get(t).is_some()
                && self.s.ast.decls.get(t).loc().to_raw() < d.loc.to_raw()
        };
        let target = target.filter(|&t| Some(t) != decl && !earlier(t));
        for x in [decl, target].into_iter().flatten() {
            if let Some(b) = target.and_then(|t| self.s.ast.decl_extents.get(t)).map(|e| e.body)
                && b.lo.is_valid()
                && let Some(e) = self.ext_row(x)
            {
                e.body = b;
            }
            self.ext_declarator(Some(x), d, specs_end);
            out.push(x);
        }
    }

    /// [`Self::ext_member`] and [`Self::ext_finish`] for a member function
    /// definition that began at `begin`.
    pub(crate) fn ext_member_finish(
        &mut self,
        decl: Option<DeclId>,
        target: Option<DeclId>,
        d: &Declarator,
        (begin, specs_end): (Loc, Loc),
    ) {
        if !self.ext_on() {
            return;
        }
        let mut out = Vec::new();
        self.ext_member(decl, target, d, specs_end, &mut out);
        self.ext_finish(&out, begin);
    }

    /// The body of `d`, from `lo` to the last token consumed.
    pub(crate) fn ext_body(&mut self, d: Option<DeclId>, lo: Loc) {
        let Some(d) = d else { return };
        self.s.note_lexical_body(d, lo, self.prev_lo());
        if !self.ext_on() {
            return;
        }
        let body = Span::new(lo, self.prev_end());
        if let Some(e) = self.ext_row(d) {
            e.body = body;
        }
    }

    /// The body of `d`, from `first` to `last` (a late-parsed body's saved
    /// tokens).
    pub(crate) fn ext_set_body(&mut self, d: Option<DeclId>, first: Span, last: Span) {
        let Some(d) = d else { return };
        self.s.note_lexical_body(d, first.lo, last.lo);
        if let Some(e) = self.ext_row(d) {
            e.body = Span::new(first.lo, last.hi);
        }
    }

    /// The end of a decl-specifier-seq that began at token index `start`:
    /// the end of the last token consumed, or invalid when it took none.
    #[inline]
    pub(crate) fn ext_specs_end(&self, start: usize) -> Loc {
        if self.pos() > start { self.prev_end() } else { Loc::INVALID }
    }

    /// The name of `d`, `name`, after a qualifier starting at `qual`
    /// (invalid when unqualified).
    pub(crate) fn ext_name_span(&mut self, d: DeclId, qual: Loc, name: Span) {
        if let Some(e) = self.ext_row(d) {
            e.name = name;
            e.qual = qual;
        }
    }

    /// The name of `d` when it is an identifier at `d`'s location.
    pub(crate) fn ext_ident_name(&mut self, d: DeclId) {
        let n = self.s.ast.decls.get(d);
        let (loc, name) = (n.loc(), n.name());
        let Some(sym) = name.as_ident() else { return };
        let Ok(len) = u32::try_from(self.s.ast.symbols().as_str(sym).len()) else { return };
        if len == 0 || !loc.is_valid() {
            return;
        }
        if let Some(e) = self.ext_row(d) {
            e.name = Span::new(loc, loc.with_offset(len));
        }
    }

    /// [`Self::ext_bindings`] for a structured binding declaration whose
    /// row is complete (a condition, a for-range-declaration): each
    /// binding's `full` and `end` are the declaration's.
    pub(crate) fn ext_bindings_inner(&mut self, v: DeclId) {
        self.ext_bindings(v);
        let Some((full, end, locus)) =
            self.s.ast.decl_extents.get(v).map(|e| (e.full, e.end, e.locus))
        else {
            return;
        };
        let Some(list) = self.s.ast.decls.decomp_bindings(v) else { return };
        let bindings: Vec<DeclId> = self.s.ast.lists.iter::<DeclId>(list).collect();
        for b in bindings {
            if let Some(e) = self.ext_row(b) {
                e.full = full;
                e.end = end;
                if !e.locus.is_valid() {
                    e.locus = locus;
                }
            }
        }
    }

    /// The bindings of structured binding declaration `v` (when it is
    /// one): each its name, as its name and own range.
    pub(crate) fn ext_bindings(&mut self, v: DeclId) {
        if !self.ext_on() {
            return;
        }
        let Some(list) = self.s.ast.decls.decomp_bindings(v) else { return };
        let bindings: Vec<DeclId> = self.s.ast.lists.iter::<DeclId>(list).collect();
        for b in bindings {
            let n = self.s.ast.decls.get(b);
            let (loc, name) = (n.loc(), n.name());
            let len = name.as_ident().map_or(0, |s| self.s.ast.symbols().as_str(s).len());
            let len = u32::try_from(len).unwrap_or(0);
            let name = Span::new(loc, loc.with_offset(len));
            if let Some(e) = self.ext_row(b) {
                e.name = name;
                e.own = name;
            }
        }
    }

    /// `group` with the bindings of its structured binding declarations
    /// after each.
    pub(crate) fn ext_with_bindings(&self, group: Vec<DeclId>) -> Vec<DeclId> {
        if !self.ext_on() {
            return group;
        }
        let mut out = Vec::with_capacity(group.len());
        for d in group {
            out.push(d);
            if let Some(list) = self.s.ast.decls.decomp_bindings(d) {
                out.extend(self.s.ast.lists.iter::<DeclId>(list));
            }
        }
        out
    }

    /// The head of tag `d`'s specifier at `kw` (its class-key or `enum`):
    /// its own range starts there, with its name after qualifier `qual`.
    pub(crate) fn ext_tag_head(&mut self, d: DeclId, kw: Loc, qual: Loc, name: Span) {
        let locus = if name.hi.is_valid() { name.hi } else { self.prev_end() };
        if let Some(e) = self.ext_row(d) {
            e.own = Span::new(kw, Loc::INVALID);
            e.name = name;
            e.qual = qual;
            if !e.locus.is_valid() {
                e.locus = locus;
            }
        }
    }

    /// The end of the tag specifier at `kw` just parsed into `ds`: its
    /// own range ends here, and is its full range until a declaration
    /// containing it completes the row.
    pub(crate) fn ext_tag_specifier_end(&mut self, ds: &DeclSpec, kw: Loc) {
        let Some(t) = ds.tag_extent else { return };
        let hi = self.prev_end();
        if let Some(e) = self.ext_row(t) {
            e.own = Span::new(kw, hi);
            if !e.full.lo.is_valid() {
                e.full = e.own;
            }
        }
    }

    /// The decls of a declaration whose decl-specifier-seq is `ds`: the
    /// tag whose extent it completes ([`DeclSpec::tag_extent`]) first,
    /// followed by `decls`.
    pub(crate) fn ext_group(ds: &DeclSpec, decls: &[DeclId]) -> Vec<DeclId> {
        let mut out = Vec::with_capacity(decls.len() + 1);
        if let Some(t) = ds.tag_extent {
            out.push(t);
        }
        out.extend(decls.iter().copied().filter(|&d| Some(d) != ds.tag_extent));
        out
    }
}
