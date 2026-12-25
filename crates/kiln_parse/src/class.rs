//! Classes ([class], [class.mem], [class.derived], [class.base.init];
//! spec/parse.md §2.4, §4.1): class-specifier bodies, base clauses,
//! member-declarations, ctor-initializers, and the delayed parsing of
//! complete-class contexts ([class.mem.general]/7).
//!
//! Inside the outermost class being defined, member function bodies (with
//! their ctor-initializers), default arguments, *noexcept-specifier*s and
//! default member initializers are saved as tokens and re-parsed after the
//! outermost `}` (clang's `LateParsedDeclaration`s), in clang's three
//! phases: method declarations, member initializers, method bodies.

use std::mem;

use kiln_ast::decl::{Access, DeclFlags, DeclKind, FriendTarget, InitStyle};
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::types::TagKeyword;
use kiln_ast::written_refs::{RefQualifier, RefRole};
use kiln_ast::{DeclId, QualType};
use kiln_diag::DiagId;
use kiln_lex::{Punct, TokFlags, TokKind, Token};
use kiln_sema::{
    BaseSpecInfo, Chunk, DeclSpec, Declarator, DeclaratorContext, Initializer, MemInitId,
    MemInitInfo, NameClass, SpecialName, StorageSpec, TypeSpecKind,
};
use kiln_sema::{ContractDeclKind, DeclSite, MeasuredName};
use kiln_source::symbol::Symbol;
use kiln_source::trace;
use kiln_source::{Loc, Span};

use crate::decl::{is_deduction_guide, is_untyped_special};
use crate::fp_pragma::FpAt;
use crate::keywords::Kw;
use crate::parser::{Parser, quote};
use crate::templ::TemplateDeclKind;

/// Saved tokens, their deferred preprocessor events (keyed by local token
/// index in `toks`), and the location of the `Eof` sentinel that ends their
/// replay.
pub(crate) struct LateToks {
    pub(crate) toks: Vec<Token>,
    pub(crate) events: Vec<(usize, crate::tokens::Event)>,
    pub(crate) end: Loc,
}

impl LateToks {
    /// Where the saved tokens after the first start (a default
    /// argument's expression after its `=`), else `or`.
    pub(crate) fn second_loc(&self, or: Loc) -> Loc {
        self.toks.get(1).map_or(or, |t| t.span.lo)
    }

    /// Moves the saved tokens and deferred events out, leaving `self` empty.
    pub(crate) fn take(&mut self) -> Self {
        Self { toks: mem::take(&mut self.toks), events: mem::take(&mut self.events), end: self.end }
    }
}

/// Accumulator for tokens and their deferred pragma events during capture.
#[derive(Default)]
pub(crate) struct TokBuf {
    pub(crate) toks: Vec<Token>,
    pub(crate) events: Vec<(usize, crate::tokens::Event)>,
}

impl TokBuf {
    /// Finishes the capture with `Eof` sentinel location `end`.
    pub(crate) fn finish(self, end: Loc) -> LateToks {
        LateToks { toks: self.toks, events: self.events, end }
    }
}

/// The saved parts of a member function declarator: its default
/// arguments (by parameter index) and its *noexcept-specifier*. The
/// `delay_*` switches tell the declarator parser whether to save them.
#[derive(Default)]
pub(crate) struct LateFnParts {
    pub(crate) default_args: Vec<(usize, LateToks)>,
    pub(crate) noexcept: Option<LateToks>,
    /// The *function-contract-specifier-seq* and what the declaration
    /// is ([dcl.contract.func]/6), replayed with the noexcept-specifier.
    pub(crate) contracts: Option<(LateToks, ContractDeclKind)>,
    /// The enclosing `Friend` declaration when these late parts belong to a
    /// friend declarator (WP-3784).
    pub(crate) friend_decl: Option<DeclId>,
    /// Parameter declarations of a `FriendTarget::Type` friend declarator
    /// (such as a dependent friend specialization) re-entered for late
    /// `noexcept` / contract replay (WP-3784).
    pub(crate) friend_params: Vec<DeclId>,
    /// The namespace qualifier of a namespace-qualified friend declarator,
    /// re-entered for unqualified lookup during late `noexcept` replay
    /// ([basic.lookup.unqual]/6, WP-4234b).
    pub(crate) friend_ns_qual: Option<DeclId>,
    pub(crate) delay_args: bool,
    pub(crate) delay_noexcept: bool,
}

impl LateFnParts {
    pub(crate) fn is_empty(&self) -> bool {
        self.default_args.is_empty() && self.noexcept.is_none() && self.contracts.is_none()
    }
}

/// A class being defined and its saved complete-class contexts (clang's
/// `ParsingClass`).
pub(crate) struct LateClass {
    pub(crate) record: DeclId,
    items: Vec<LateItem>,
    /// Thread-safety attribute arguments saved while the table records
    /// (spec/ast.md §18.8), waiting for the member declarator they
    /// belong to.
    pub(crate) attrs: Vec<LateToks>,
}

/// One saved complete-class context, in declaration order.
enum LateItem {
    /// Default arguments and the *noexcept-specifier* of `f`.
    Method { f: DeclId, parts: LateFnParts },
    /// The default member initializer of `field` (from its `=` or `{`).
    Nsdmi { field: DeclId, toks: LateToks },
    /// The body of `f`, from its `:`, `try` or `{`.
    Body { f: DeclId, ctor: bool, toks: LateToks },
    /// The *function-contract-specifier-seq* of an inline definition `f`
    /// with a deduced return type, replayed after its body
    /// ([dcl.contract.res]/2).
    Contracts { f: DeclId, toks: LateToks },
    /// The arguments of a thread-safety attribute of member `decl`
    /// (`None`: of no member declarator), from their `(`, parsed after
    /// the class for the written-reference table only (spec/ast.md
    /// §18.8; clang's `LateParsedAttribute`).
    Attr { decl: Option<DeclId>, toks: LateToks },
    /// A nested class with saved contexts of its own.
    Nested(LateClass),
}

/// The replay phases, in clang's order.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Phase {
    Method,
    Nsdmi,
    Body,
}

impl LateClass {
    /// True if this class or a nested one has items of phase `ph`.
    fn has(&self, ph: Phase) -> bool {
        self.items.iter().any(|i| match i {
            LateItem::Method { .. } | LateItem::Attr { .. } => ph == Phase::Method,
            LateItem::Nsdmi { .. } => ph == Phase::Nsdmi,
            LateItem::Body { .. } | LateItem::Contracts { .. } => ph == Phase::Body,
            LateItem::Nested(c) => c.has(ph),
        })
    }
}

/// What a saved initializer ends at (clang's `CachedInitKind`).
#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) enum InitKind {
    /// A default argument: ends at `,` or `)`.
    DefaultArg,
    /// A default member initializer: ends at `,` or `;`.
    Nsdmi,
}

/// True for an opening bracket; returns its closer.
fn closer_of(p: Punct) -> Option<Punct> {
    match p {
        Punct::LParen => Some(Punct::RParen),
        Punct::LSquare => Some(Punct::RSquare),
        Punct::LBrace => Some(Punct::RBrace),
        _ => None,
    }
}

impl Parser<'_, '_> {
    // -- token capture --------------------------------------------------------------

    /// Runs `f` to capture tokens (and their deferred pragma events) into a
    /// [`TokBuf`], then handles any events pending at the token where capture
    /// stopped so post-capture pragmas take effect immediately.
    pub(crate) fn capture_tokens<R>(
        &mut self,
        f: impl FnOnce(&mut Self, &mut TokBuf) -> R,
    ) -> (TokBuf, R) {
        let mut buf = TokBuf::default();
        let r = f(self, &mut buf);
        self.handle_pending_events();
        (buf, r)
    }

    /// Consumes the current token into `out`, saving any deferred events that
    /// preceded it at its local index in `out` (and running eager events
    /// immediately).
    pub(crate) fn take_into(&mut self, out: &mut TokBuf) {
        let idx = out.toks.len();
        while let Some((_, e)) = self.take_pending_event_at() {
            if e.is_deferred() {
                out.events.push((idx, e));
            } else {
                self.on_event(e);
            }
        }
        let t = self.bump_deferring_events();
        out.toks.push(t);
    }

    /// clang's `ConsumeAndStoreUntil`: moves tokens into `out` until one
    /// of `stops` (moved too when `consume_final`), balancing brackets.
    /// Returns false at end of input, at a `;` when `stop_at_semi`, or at
    /// a closer of a bracket opened before the capture began.
    pub(crate) fn capture_until(
        &mut self,
        stops: &[Punct],
        out: &mut TokBuf,
        stop_at_semi: bool,
        consume_final: bool,
    ) -> bool {
        let mut first = true;
        loop {
            let t = self.tok();
            let p = Self::punct_of(t);
            if let Some(p) = p
                && stops.contains(&p)
            {
                if consume_final {
                    self.take_into(out);
                }
                return true;
            }
            if t.kind == TokKind::Eof {
                return false;
            }
            match p {
                Some(open) if closer_of(open).is_some() => {
                    self.take_into(out);
                    if let Some(close) = closer_of(open) {
                        self.capture_until(&[close], out, false, true);
                    }
                }
                Some(close @ (Punct::RParen | Punct::RSquare | Punct::RBrace)) => {
                    if self.depth_of(close) > 0 && !first {
                        return false;
                    }
                    self.take_into(out);
                }
                Some(Punct::Semi) if stop_at_semi => return false,
                _ => self.take_into(out),
            }
            first = false;
        }
    }

    /// clang's `ConsumeAndStoreConditional`: at `?`, moves the
    /// conditional's middle operand and the `:` into `out`.
    fn capture_conditional(&mut self, out: &mut TokBuf) -> bool {
        self.take_into(out);
        while !self.at(Punct::Colon) {
            if !self.capture_until(&[Punct::Question, Punct::Colon], out, true, false) {
                return false;
            }
            if self.at(Punct::Question) && !self.capture_conditional(out) {
                return false;
            }
        }
        self.take_into(out);
        true
    }

    /// clang's `ConsumeAndStoreInitializer`: moves a default argument or
    /// default member initializer into `out`, up to (not including) the
    /// `,`, `)` or `;` that ends it. A `,` after an unclosed `<` may be a
    /// template argument separator: a tentative parse of what follows
    /// decides ([`Parser::comma_ends_saved_initializer`]); once one such
    /// comma did not end it, the `<` is known to open a template argument
    /// list. Returns false at end of input or at an unbalanced closer.
    pub(crate) fn capture_initializer(&mut self, kind: InitKind, out: &mut TokBuf) -> bool {
        let mut first = true;
        // clang's `AngleCount` (possible unclosed `<`s) and
        // `KnownTemplateCount`.
        let (mut angles, mut known) = (0u32, 0u32);
        loop {
            let t = self.tok();
            match Self::punct_of(t) {
                Some(Punct::Comma) => {
                    if angles == 0 {
                        return true;
                    }
                    if known == 0 {
                        if self.comma_ends_saved_initializer(kind == InitKind::Nsdmi) {
                            return true;
                        }
                        known += 1;
                    }
                    self.take_into(out);
                }
                Some(Punct::Less) => {
                    angles += 1;
                    self.take_into(out);
                }
                Some(p @ (Punct::Greater | Punct::GreaterGreater)) => {
                    let n = if p == Punct::Greater { 1 } else { 2 };
                    angles = angles.saturating_sub(n);
                    known = known.saturating_sub(n);
                    self.take_into(out);
                }
                Some(Punct::Question) => {
                    if !self.capture_conditional(out) {
                        return false;
                    }
                }
                Some(open @ (Punct::LParen | Punct::LSquare | Punct::LBrace)) => {
                    self.take_into(out);
                    // Nested brackets may hold a lambda body's `;`.
                    if let Some(close) = closer_of(open) {
                        self.capture_until(&[close], out, false, true);
                    }
                }
                Some(Punct::RParen) if kind == InitKind::DefaultArg => return true,
                Some(close @ (Punct::RParen | Punct::RSquare | Punct::RBrace)) => {
                    if self.depth_of(close) > 0 && !first {
                        return false;
                    }
                    self.take_into(out);
                    // clang keeps `IsFirstToken` here (`continue`).
                    continue;
                }
                Some(Punct::Semi) if kind == InitKind::Nsdmi => return true,
                _ if t.kind == TokKind::Eof => return false,
                _ if self.kw_of(t) == Some(Kw::Template) => {
                    // `template name <` certainly opens template arguments.
                    self.take_into(out);
                    if self.ident().is_some() {
                        self.take_into(out);
                        if self.at(Punct::Less) {
                            angles += 1;
                            known += 1;
                            self.take_into(out);
                        }
                    }
                }
                _ if self.kw_of(t) == Some(Kw::Operator) => {
                    // `operator,` and friends: the punctuator is a name.
                    self.take_into(out);
                    if matches!(
                        Self::punct_of(self.tok()),
                        Some(
                            Punct::Comma
                                | Punct::Greater
                                | Punct::GreaterGreater
                                | Punct::Less
                                | Punct::LessLess
                        )
                    ) {
                        self.take_into(out);
                    }
                }
                _ => self.take_into(out),
            }
            first = false;
        }
    }

    /// Saves a delayed default argument at `=` (spec/parse.md §2.4; clang's
    /// `ParseParameterDeclarationClause` in a member declarator). The
    /// sentinel sits at the token that ends it.
    pub(crate) fn capture_default_arg(&mut self) -> LateToks {
        let (buf, ()) = self.capture_tokens(|p, out| {
            p.take_into(out);
            p.capture_initializer(InitKind::DefaultArg, out);
        });
        buf.finish(self.loc())
    }

    /// Saves a delayed `noexcept ( ... )` / `throw ( ... )` at the keyword
    /// (clang's `tryParseExceptionSpecification` with `Delayed`).
    pub(crate) fn capture_exception_spec(&mut self) -> LateToks {
        let (buf, ()) = self.capture_tokens(|p, out| {
            p.take_into(out);
            p.take_into(out);
            p.capture_until(&[Punct::RParen], out, true, true);
        });
        let end = buf.toks.last().map_or(self.loc(), |t| t.span.hi);
        buf.finish(end)
    }

    /// clang's `ConsumeAndStoreFunctionPrologue`: moves an optional `try`,
    /// a ctor-initializer and the body's `{` into `out`. Returns false
    /// (reported) if no body was found.
    /// Captures a `[typename] [: r :]` naming a base (P2996).
    fn capture_splice_base(&mut self, out: &mut TokBuf) {
        if self.at_kw(Kw::Typename) && self.peek_is(1, Punct::SpliceOpen) {
            self.take_into(out);
        }
        if let Some(end) = self.splice_end(self.pos()) {
            while self.pos() < end {
                self.take_into(out);
            }
        }
    }

    /// At `[typename] [: r :]` or `[: r :] < args >` not followed by `::`
    /// (which qualifies a class-name instead), parses the
    /// splice-type-specifier (`QualType::ERROR` when it is malformed);
    /// `None` when not at one.
    fn parse_splice_type_spec_here(&mut self) -> Option<QualType> {
        let typename_splice = self.at_kw(Kw::Typename)
            && Self::punct_of(self.tok_at(self.pos() + 1)) == Some(Punct::SpliceOpen);
        let at = self.pos() + usize::from(typename_splice);
        let end = self.splice_spec_end(at)?;
        if Self::punct_of(self.tok_at(end)) == Some(Punct::ColonColon) {
            return None;
        }
        if typename_splice {
            self.bump();
        }
        Some(self.parse_splice_type().unwrap_or(QualType::ERROR))
    }

    fn capture_function_prologue(&mut self, out: &mut TokBuf) -> bool {
        if self.at_kw(Kw::Try) {
            self.take_into(out);
        }
        if !self.at(Punct::Colon) {
            self.capture_until(&[Punct::LBrace, Punct::RBrace], out, true, false);
            if !self.at(Punct::LBrace) {
                self.expected_here("'{'");
                return false;
            }
            self.take_into(out);
            return true;
        }
        self.take_into(out);
        let mut might_be_template = false;
        loop {
            if self.at_kw(Kw::Decltype) {
                let open = self.loc();
                self.take_into(out);
                if !self.at(Punct::LParen) {
                    let d = self
                        .s
                        .diag(DiagId::parse_expected_after, self.loc())
                        .arg("'decltype'")
                        .arg("'('");
                    self.emit(d);
                    return false;
                }
                self.take_into(out);
                if !self.capture_until(&[Punct::RParen], out, true, true) {
                    self.expected_closer(Punct::RParen, Punct::LParen, open);
                    return false;
                }
            }
            self.capture_splice_base(out);
            loop {
                if self.at(Punct::ColonColon) {
                    self.take_into(out);
                    if self.at_kw(Kw::Template) {
                        self.take_into(out);
                    }
                }
                if self.ident().is_none() {
                    break;
                }
                self.take_into(out);
                if !self.at(Punct::ColonColon) {
                    break;
                }
            }
            if self.at(Punct::Comma) {
                // A missing initializer: diagnosed on replay.
                self.take_into(out);
                continue;
            }
            if self.at(Punct::Less) {
                might_be_template = true;
            }
            if might_be_template {
                if !self.capture_until(&[Punct::LParen, Punct::LBrace], out, true, false) {
                    self.expected_here("'{'");
                    return false;
                }
            } else if !self.at(Punct::LParen) && !self.at(Punct::LBrace) {
                self.expected_here("'(' or '{'");
                return false;
            }
            let is_paren = self.at(Punct::LParen);
            let open = self.loc();
            let prev = out.toks.last().copied();
            self.take_into(out);
            if !is_paren && !might_be_template {
                let named = prev.is_some_and(|t| {
                    self.ident_of(t).is_some()
                        || matches!(Self::punct_of(t), Some(Punct::Greater | Punct::GreaterGreater))
                });
                if !named && self.brace_starts_body() {
                    // A malformed initializer before the body: the `{`
                    // is the body (diagnosed on replay).
                    return true;
                }
            }
            let (close, open_p) = if is_paren {
                (Punct::RParen, Punct::LParen)
            } else {
                (Punct::RBrace, Punct::LBrace)
            };
            if !self.capture_until(&[close], out, true, true) {
                self.expected_closer(close, open_p, open);
                return false;
            }
            if self.at(Punct::Ellipsis) {
                self.take_into(out);
            }
            if self.at(Punct::Comma) {
                self.take_into(out);
            } else if self.at(Punct::LBrace) {
                self.take_into(out);
                return true;
            } else if !might_be_template {
                self.expected_here("'{' or ','");
                return false;
            }
        }
    }

    /// After a `{` with no mem-initializer-id before it: true if the token
    /// after its matching `}` is not `,`, `...` or `{` (so the `{` is more
    /// likely the function body; clang's tentative `SkipUntil`).
    fn brace_starts_body(&self) -> bool {
        let mut depth = 1u32;
        let mut i = self.pos();
        loop {
            let t = self.tok_at(i);
            match Self::punct_of(t) {
                _ if t.kind == TokKind::Eof => return false,
                Some(Punct::LBrace) => depth += 1,
                Some(Punct::RBrace) => {
                    depth -= 1;
                    if depth == 0 {
                        return !matches!(
                            Self::punct_of(self.tok_at(i + 1)),
                            Some(Punct::Comma | Punct::Ellipsis | Punct::LBrace)
                        );
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    /// Reports `expected {what}` at the current token.
    pub(crate) fn expected_here(&self, what: &str) {
        let d = self.s.diag(DiagId::parse_expected, self.loc()).arg(what);
        self.emit(d);
    }

    /// Reports a missing `close` at the current token, with a note at the
    /// `open` at `open_loc`.
    fn expected_closer(&self, close: Punct, open: Punct, open_loc: Loc) {
        let note = self.s.diag(DiagId::note_matching, open_loc).arg(quote(open));
        let d = self.s.diag(DiagId::parse_expected, self.loc()).arg(quote(close)).with_note(note);
        self.emit(d);
    }

    // -- skipping -------------------------------------------------------------------

    /// Skips a function body (an optional `try`, a ctor-initializer, the
    /// compound statement and handlers) that will not be parsed.
    pub(crate) fn skip_function_body(&mut self) {
        let is_try = self.eat_kw(Kw::Try).is_some();
        if self.at(Punct::Colon) {
            self.skip_until(&[Punct::LBrace], true, false);
        }
        if self.at(Punct::LBrace) {
            self.bump();
            self.skip_until(&[Punct::RBrace], false, true);
        }
        if is_try {
            while self.eat_kw(Kw::Catch).is_some() {
                if self.at(Punct::LParen) {
                    self.bump();
                    self.skip_until(&[Punct::RParen], false, true);
                }
                if self.at(Punct::LBrace) {
                    self.bump();
                    self.skip_until(&[Punct::RBrace], false, true);
                }
            }
        }
    }

    /// clang's `SkipDeletedFunctionBody`: after `= delete` where it is not
    /// allowed, skips a following `( message )`.
    pub(crate) fn skip_deleted_function_body(&mut self) {
        if self.at(Punct::LParen) {
            self.bump();
            self.skip_until(&[Punct::RParen, Punct::Comma], true, false);
            self.eat(Punct::RParen);
        }
    }

    /// "expected member name" at the current token, highlighting the
    /// decl-specifier-seq `ds_range` (clang's `DS.getSourceRange()`, from
    /// a leading attribute-specifier-seq).
    pub(crate) fn error_expected_member_name(&mut self, ds_range: Span) {
        let e = self.s.diag(DiagId::parse_expected_member_name, self.loc()).range(ds_range);
        self.emit(e);
    }

    /// clang's `SkipMalformedDecl`: skips to the end of a broken member
    /// declaration (through a `;` or a function body, or up to a `}`).
    pub(crate) fn skip_malformed_decl(&mut self) {
        loop {
            match Self::punct_of(self.tok()) {
                Some(Punct::LBrace) => {
                    self.bump();
                    self.skip_until(&[Punct::RBrace], false, true);
                    if self.at(Punct::Comma) || self.at(Punct::LBrace) || self.at_kw(Kw::Try) {
                        continue;
                    }
                    self.eat(Punct::Semi);
                    return;
                }
                Some(Punct::LParen | Punct::LSquare) => {
                    let close = if self.at(Punct::LParen) { Punct::RParen } else { Punct::RSquare };
                    self.bump();
                    self.skip_until(&[close], false, true);
                }
                Some(Punct::RBrace) => return,
                Some(Punct::Semi) => {
                    self.bump();
                    return;
                }
                _ if self.at_eof() => return,
                _ => {
                    self.bump();
                }
            }
        }
    }

    // -- class bodies -----------------------------------------------------------------

    /// The name of the innermost class being defined (for constructor
    /// declarators, [class.ctor.general]/1).
    /// The class being defined, innermost.
    pub(crate) fn current_class_record(&self) -> Option<DeclId> {
        Some(self.late.last()?.record)
    }

    pub(crate) fn current_class_name(&self) -> Option<Symbol> {
        let r = self.late.last()?.record;
        self.s.ast.decls.get(r).name().as_ident()
    }

    /// The spelling of a declaration's name, for traces.
    pub(crate) fn decl_name(&self, d: DeclId) -> String {
        self.s
            .ast
            .decls
            .get(d)
            .name()
            .as_ident()
            .map_or_else(|| "<anon>".to_owned(), |n| self.s.ast.symbols().as_str(n).to_owned())
    }

    /// Record the parsed base-clause extents and bind any per-base attribute
    /// ranges on `r`.
    fn record_base_clause_extents(
        &mut self,
        r: DeclId,
        base_colon: Loc,
        base_items: Vec<(kiln_ast::clause_extents::BaseItemExtent, u32, u32)>,
    ) {
        let mut items = Vec::with_capacity(base_items.len());
        for (i, (item, amark, amark_end)) in base_items.into_iter().enumerate() {
            self.s.ast.clause_extents.bind_attrs_range(
                amark,
                amark_end,
                kiln_ast::clause_extents::AttrTarget::Base(r, u32::try_from(i).unwrap_or(u32::MAX)),
            );
            items.push(item);
        }
        self.s.ast.clause_extents.record_bases(r, base_colon, items);
    }

    /// The base-clause and `{ member-specification }` of class `r`
    /// ([class.pre], [class.mem]; spec/sema-class.md §2.1), at `:` or
    /// `{`; `final_loc` is its class-virt-specifier. For the outermost
    /// class, then replays the saved complete-class contexts. `in_type_id`
    /// says the class is defined in a type-id (`using A = struct {...};`),
    /// where a following `;` does not make it an anonymous struct or
    /// union ([class.union.anon]/1 needs a declaration with no
    /// declarators).
    pub(crate) fn parse_record_body(
        &mut self,
        r: DeclId,
        final_loc: Option<Loc>,
        in_type_id: bool,
    ) {
        // The member-specification and the replayed members start their
        // own region (spec/ast.md §18.12.8).
        self.in_mangle_region(false, |p| p.parse_record_body_in(r, final_loc, in_type_id));
    }

    #[allow(clippy::too_many_lines)]
    fn parse_record_body_in(&mut self, r: DeclId, final_loc: Option<Loc>, in_type_id: bool) {
        // `-ftime-trace` (spec/driver.md "Time trace"): clang's
        // `ParseClass`, the late-parsed member bodies included.
        let _trace = trace::Scope::with_detail("ParseClass", || self.decl_name(r));
        let saved = mem::take(&mut self.late_fn);
        // A class is nested in an enclosing class being defined only when the
        // current semantic context IS that class (matching `note_tsa_args`): a
        // local class inside a lambda in a non-late-parsed member context
        // (`static constexpr` initializer, `decltype(...)` alias, base-clause)
        // is a local class whose bodies and pragmas replay at its own `}`,
        // rather than being deferred to the enclosing class.
        let nested = self.late.last().is_some_and(|c| self.s.context() == c.record);
        self.late.push(LateClass { record: r, items: Vec::new(), attrs: Vec::new() });
        self.trace(|p| format!("start_record_definition({})", p.decl_name(r)));
        self.s.act_on_start_record_definition(r);
        if let Some(l) = final_loc {
            self.trace(|_| "class_final".to_owned());
            self.s.act_on_class_final(r, l);
        }
        let mut bases = Vec::new();
        let record_clauses = self.s.ast.clause_extents.is_on();
        let mut base_colon = Loc::INVALID;
        let mut base_items = Vec::new();
        if self.at(Punct::Colon) {
            base_colon = self.loc();
            let base_wmark = self.s.ast.written_refs.len() as u32;
            self.parse_base_clause(r, &mut bases, record_clauses.then_some(&mut base_items));
            self.s.note_base_clause_region(r, base_wmark);
        }
        self.trace(|_| format!("base_specifiers({})", bases.len()));
        self.s.act_on_base_specifiers(r, &bases);
        if record_clauses && base_colon.is_valid() {
            self.record_base_clause_extents(r, base_colon, base_items);
        }
        // A lead pending outside (a class defined in a template head's
        // default argument) waits for the class's end (spec/ast.md §19.3).
        let outer_lead = self.ext_lead.take();
        if self.at(Punct::LBrace) {
            let lexical = self.s.open_lexical_class(r);
            let open = self.bump().span.lo;
            let members_mark = self.s.written_ref_len();
            self.with_decl_order_exempt(|p| {
                while !p.at(Punct::RBrace) && !p.at_eof() {
                    p.parse_member_declaration();
                    p.s.act_on_end_abbreviated();
                }
                p.take_fp_pragmas(FpAt::Class(p.class_key_name()));
                p.reject_unused_pragmas_in_class();
                // For an outermost class, defer pragmas appearing between `}` (or
                // trailing GNU attributes) and `;` until after complete-class
                // contexts finish replaying, matching Clang 19/22.
                if !nested && p.at(Punct::RBrace) {
                    p.bump_deferring_events();
                } else {
                    p.expect_closing(Punct::RBrace, Punct::LBrace, open);
                }
            });
            // The attributes after the `}` are not in the body.
            self.s.close_lexical_class(lexical);
            self.s.note_member_spec_region(r, members_mark);
            self.ext_body(Some(r), open);
            // clang `ParseCXXMemberSpecification`: GNU attributes after
            // the `}` appertain to the class.
            if self.at_kw(Kw::Attribute) {
                if !nested {
                    self.handle_pending_events();
                }
                let amark = self.s.ast.clause_extents.attr_mark();
                let mut attrs = Vec::new();
                let reads = self.s.begin_tag_head_reads();
                if nested {
                    self.parse_gnu_attr_seq(&mut attrs);
                } else {
                    self.parse_gnu_attr_seq_deferring(&mut attrs);
                }
                self.s.end_tag_head_reads(reads, Some(r));
                self.s
                    .ast
                    .clause_extents
                    .bind_attrs_from(amark, kiln_ast::clause_extents::AttrTarget::Decl(r));
                self.trace(|_| format!("record_trailing_attrs({})", attrs.len()));
                self.s.act_on_record_trailing_attrs(r, &attrs);
            }
        } else {
            self.s.error(DiagId::parse_expected_lbrace_after_base, self.prev_end());
        }
        let then_semi = !in_type_id && self.at(Punct::Semi);
        self.trace(|p| {
            format!(
                "finish_record_definition({}, {})",
                p.decl_name(r),
                if then_semi { "semi" } else { "nosemi" }
            )
        });
        self.s.act_on_finish_record_definition(r, then_semi);
        let class = self.late.pop();
        if let Some(mut class) = class {
            // Saved attribute arguments no member declarator took.
            let attrs = mem::take(&mut class.attrs);
            class.items.extend(attrs.into_iter().map(|toks| LateItem::Attr { decl: None, toks }));
            if nested {
                if !class.items.is_empty()
                    && let Some(parent) = self.late.last_mut()
                {
                    parent.items.push(LateItem::Nested(class));
                }
            } else {
                self.with_decl_order_exempt(|p| {
                    for ph in [Phase::Method, Phase::Nsdmi, Phase::Body] {
                        p.replay_phase(&mut class, ph);
                    }
                });
                self.trace(|p| format!("finish_class_contexts({})", p.decl_name(r)));
                self.s.act_on_finish_class_contexts(r);
                self.handle_pending_events();
            }
        }
        self.late_fn = saved;
        self.ext_lead = outer_lead;
    }

    /// Replays the items of phase `ph` of `class` and its nested classes,
    /// in declaration order, each class's inside its re-entered scope
    /// (clang's `ParseLexedMethodDeclarations` / `ParseLexedMemberInitializers`
    /// / `ParseLexedMethodDefs`).
    fn replay_phase(&mut self, class: &mut LateClass, ph: Phase) {
        if !class.has(ph) {
            return;
        }
        let r = class.record;
        // A member class template of a non-template class is replayed
        // after its head closed: its parameters are visible again.
        let heads = self.s.act_on_reenter_template_scopes(r);
        self.trace(|p| format!("start_delayed_class({})", p.decl_name(r)));
        let prev_ctx = self.s.act_on_start_delayed_class(r);
        let lexical = self.s.open_lexical_class(r);
        // Default arguments, exception specifications and default member
        // initializers are parts of the class's declarations: they replay
        // under its re-opened extent; member bodies do not, except the body
        // of a member with a placeholder return type (spec/ast.md
        // §18.14.11, WP-5055 addendum A2, r3 F6).
        let decl_parts = ph != Phase::Body;
        if decl_parts {
            self.s.act_on_start_late_member_parts(r);
        }
        for item in &mut class.items {
            match item {
                LateItem::Method { f, parts } if ph == Phase::Method => {
                    let parts = mem::take(parts);
                    let n = self.s.act_on_reenter_template_scopes(*f);
                    self.replay_method(*f, parts);
                    self.s.act_on_exit_reentered_template_scopes(n);
                }
                LateItem::Nsdmi { field, toks } if ph == Phase::Nsdmi => {
                    let f = *field;
                    let toks = toks.take();
                    self.with_late_ambient(f, kiln_sema::AmbientPart::LateMemberInit, |p| {
                        p.replay_nsdmi(f, toks);
                    });
                }
                LateItem::Body { f, ctor, toks } if ph == Phase::Body => {
                    let f = *f;
                    let ctor = *ctor;
                    let toks = toks.take();
                    // The body of a member with a placeholder return type
                    // decides its declared type: it replays under the
                    // class's re-opened extent (WP-5055 r3 F6).
                    self.s.act_on_start_late_member_body(r, f);
                    self.with_late_ambient(f, kiln_sema::AmbientPart::LateBody, |p| {
                        p.begin_replay_late(toks);
                        let n = p.s.act_on_reenter_template_scopes(f);
                        p.parse_function_definition(f, ctor);
                        p.s.act_on_exit_reentered_template_scopes(n);
                        p.finish_replay();
                    });
                    self.s.act_on_finish_late_member_parts(r);
                }
                LateItem::Contracts { f, toks } if ph == Phase::Body => {
                    let f = *f;
                    let toks = toks.take();
                    self.with_late_ambient(f, kiln_sema::AmbientPart::LateContracts, |p| {
                        let n = p.s.act_on_reenter_template_scopes(f);
                        p.s.act_on_start_delayed_method(f);
                        p.replay_member_contract_specs(f, toks, ContractDeclKind::Definition);
                        p.s.act_on_finish_delayed_method(f);
                        p.s.act_on_exit_reentered_template_scopes(n);
                    });
                }
                LateItem::Attr { decl, toks } if ph == Phase::Method => {
                    let decl = *decl;
                    let toks = toks.take();
                    if let Some(d) = decl {
                        self.with_late_ambient(d, kiln_sema::AmbientPart::LateAttrArgs, |p| {
                            p.replay_member_tsa_args(Some(d), toks);
                        });
                    } else {
                        self.replay_member_tsa_args(None, toks);
                    }
                }
                LateItem::Nested(c) => self.replay_phase(c, ph),
                _ => {}
            }
        }
        if decl_parts {
            self.s.act_on_finish_late_member_parts(r);
        }
        self.trace(|p| format!("finish_delayed_class({})", p.decl_name(r)));
        self.s.close_lexical_class(lexical);
        self.s.act_on_finish_delayed_class(r, prev_ctx);
        self.s.act_on_exit_reentered_template_scopes(heads);
    }

    /// A friend function redeclaration `f` without a seq is still
    /// checked against the seq of its first declaration: the const rule
    /// on postcondition parameters holds on every declaration
    /// ([dcl.contract.func]/7).
    fn check_friend_without_contracts(
        &mut self,
        is_fn: bool,
        ds: &DeclSpec,
        parts: &LateFnParts,
        f: Option<DeclId>,
        d: &Declarator,
    ) {
        if is_fn && ds.friend.is_some() && parts.contracts.is_none() && f.is_some() {
            self.s.act_on_function_contracts(f, &[], ContractDeclKind::Declaration, d.loc);
        }
    }

    /// A member function declarator's *function-contract-specifier-seq*,
    /// captured with what the declaration is ([dcl.contract.func]/6).
    fn capture_member_contract_specs(&mut self) -> Option<(LateToks, ContractDeclKind)> {
        let t = self.capture_contract_specs()?;
        let how = if self.at(Punct::Equal) {
            match self.kw_of(self.peek(1)) {
                Some(Kw::Delete) => ContractDeclKind::Deleted,
                Some(Kw::Default) => ContractDeclKind::Defaulted,
                _ => ContractDeclKind::Declaration,
            }
        } else if self.at_function_definition() {
            ContractDeclKind::Definition
        } else {
            ContractDeclKind::Declaration
        };
        Some((t, how))
    }

    /// Skips what is left of the saved tokens and ends the replay.
    pub(crate) fn finish_replay(&mut self) {
        while !self.at_eof() {
            self.bump();
        }
        self.end_replay();
    }

    /// The default arguments and *noexcept-specifier* of `f`
    /// (clang's `ParseLexedMethodDeclaration`).
    fn replay_method(&mut self, f: DeclId, parts: LateFnParts) {
        self.trace(|p| format!("start_delayed_method({})", p.decl_name(f)));
        self.s.act_on_start_delayed_method_params(f, &parts.friend_params);
        let params: Vec<DeclId> = self.s.ast.decls.function(f).map_or_else(
            || parts.friend_params.clone(),
            |x| self.s.ast.lists.iter::<DeclId>(x.params).collect(),
        );
        let templated = self.s.ast.decls.get(f).has(DeclFlags::DEPENDENT_CTX);
        for (i, t) in parts.default_args {
            let target_decl = params.get(i).copied().unwrap_or(f);
            self.with_late_ambient(target_decl, kiln_sema::AmbientPart::LateDefaultArg, |p| {
                p.begin_replay_late(t);
                let wmark = p.s.written_ref_mark();
                let eq = p.bump().span.lo;
                if let Some(&param) = params.get(i) {
                    p.s.act_on_start_delayed_default_arg(param);
                }
                let mark = p.s.begin_default_arg_uses();
                let reads = p.s.begin_part_extent_reads(
                    kiln_sema::PartRead::DefaultArg,
                    params.get(i).copied(),
                    !templated,
                );
                if p.at(Punct::LBrace) {
                    // `= { ... }` ([dcl.fct.default]/1: an initializer-clause).
                    if let Ok(l) = p.parse_init_list() {
                        if !p.at_eof() {
                            p.error_here(DiagId::parse_default_arg_unparsed);
                        }
                        if let Some(&param) = params.get(i) {
                            p.trace(|_| format!("default_arg({i})"));
                            let pty = p.s.ast.decls.get(param).ty().unwrap_or(QualType::ERROR);
                            if !p.s.reject_param_pack_default(pty, eq) {
                                p.s.act_on_param_default_list(param, &l);
                            }
                        }
                    }
                } else if let Some(e) = p.parse_assignment_expr() {
                    if !p.at_eof() {
                        p.error_here(DiagId::parse_default_arg_unparsed);
                    }
                    if let Some(&param) = params.get(i) {
                        p.trace(|_| format!("default_arg({i})"));
                        // [dcl.fct.default]/9 (checked on the written
                        // argument, as for one parsed in place).
                        if p.s.check_default_arg_refs(e) {
                            p.s.act_on_param_default_arg(param, e, eq);
                        } else {
                            p.s.invalidate(param);
                        }
                    }
                }
                let arg = params
                    .get(i)
                    .filter(|&&param| !p.s.ast.decls.get(param).has(DeclFlags::INVALID))
                    .and_then(|&param| p.s.ast.decls.param(param))
                    .and_then(|x| x.default_arg);
                p.s.end_part_extent_reads(
                    reads,
                    kiln_sema::PartRead::DefaultArg,
                    params.get(i).copied(),
                );
                p.s.end_default_arg_uses(mark, arg);
                p.s.act_on_end_delayed_default_arg();
                p.s.claim_written_refs(wmark, params.get(i).copied());
                if let (Some(&param), Some(wmark)) = (params.get(i), wmark) {
                    p.s.note_function_default_region(param, wmark.entries);
                }
                p.finish_replay();
            });
        }
        if let Some(t) = parts.noexcept {
            self.replay_method_noexcept(f, t, parts.friend_decl, parts.friend_ns_qual);
        }
        if let Some((t, how)) = parts.contracts {
            self.with_late_ambient(f, kiln_sema::AmbientPart::LateContracts, |p| {
                p.replay_member_contract_specs(f, t, how);
            });
        }
        self.trace(|p| format!("finish_delayed_method({})", p.decl_name(f)));
        self.s.act_on_finish_delayed_method(f);
    }

    fn replay_method_noexcept(
        &mut self,
        f: DeclId,
        t: LateToks,
        friend_decl: Option<DeclId>,
        friend_ns_qual: Option<DeclId>,
    ) {
        self.with_late_ambient(f, kiln_sema::AmbientPart::LateExceptionSpec, |p| {
            p.begin_replay_late(t);
            let wmark = p.s.written_ref_mark();
            let ns_entered = friend_ns_qual.is_some_and(|ns| p.s.act_on_enter_friend_ns_scope(ns));
            // [expr.prim.this]/2: `this` may appear in a member
            // function's noexcept-specifier.
            let scope = p.s.act_on_start_delayed_noexcept_replay(f);
            let exc_lo = p.s.written_ref_len();
            let reads =
                p.s.begin_part_extent_reads(kiln_sema::PartRead::ExceptionSpec, Some(f), true);
            let spec = p.parse_exception_spec();
            let exc_missed =
                p.s.end_part_extent_reads(reads, kiln_sema::PartRead::ExceptionSpec, None);
            let exc_hi = p.s.written_ref_len();
            p.s.act_on_end_delayed_noexcept_replay(scope);
            p.s.act_on_exit_friend_ns_scope(ns_entered);
            if !p.at_eof() {
                p.error_here(DiagId::parse_except_spec_unparsed);
            }
            p.trace(|_| "exception_spec".to_owned());
            let owner = if let Some(fd) = friend_decl {
                p.s.act_on_friend_exception_spec(fd, f, spec)
            } else {
                p.s.act_on_exception_spec(f, spec);
                f
            };
            if exc_missed {
                p.s.note_exc_spec_read_miss(owner);
            }
            p.s.note_function_template_noexcept_region(owner, exc_lo, exc_hi);
            p.s.claim_written_refs(wmark, Some(owner));
            p.finish_replay();
        });
    }

    /// The default member initializer of `field` (clang's
    /// `ParseLexedMemberInitializer`).
    fn replay_nsdmi(&mut self, field: DeclId, toks: LateToks) {
        if self.s.ast.decls.get(field).has(DeclFlags::INVALID) {
            return;
        }
        self.begin_replay_late(toks);
        let wmark = self.s.written_ref_mark();
        self.trace(|p| format!("start_field_init({})", p.decl_name(field)));
        self.s.act_on_start_field_init(field);
        let mark = self.s.begin_default_arg_uses();
        // clang 19's `ActOnFinishCXXInClassMemberInitializer` corrects the
        // delayed typos before the initialization, with no filter (WP-408).
        let typos = self.begin_typo_correction();
        // A read scope and extent (spec/ast.md §18.14.11, WP-5078, WP-5095):
        // the field's bit.
        let reads =
            self.s.begin_part_extent_reads(kiln_sema::PartRead::MemberInit, Some(field), true);
        // No mangled type holds a default member initializer (spec/ast.md
        // §18.12.8).
        let init = self.in_mangle_region(true, |p| p.parse_member_initializer(false));
        self.correct_typos(typos, init.is_some());
        if let Some(init) = init {
            self.trace(|p| format!("field_init({})", p.decl_name(field)));
            self.s.act_on_field_init(field, init);
            if !self.at_eof() {
                self.s.error(DiagId::parse_expected_semi_decl_list, self.prev_end());
            }
        } else {
            self.s.act_on_failed_field_init(field);
        }
        self.s.end_part_extent_reads(reads, kiln_sema::PartRead::MemberInit, Some(field));
        let arg = (!self.s.ast.decls.get(field).has(DeclFlags::INVALID))
            .then(|| self.s.ast.decls.field(field).and_then(|x| x.init))
            .flatten();
        self.s.end_default_arg_uses(mark, arg);
        self.s.claim_written_refs(wmark, Some(field));
        self.finish_replay();
    }

    /// brace-or-equal-initializer of a member declarator (clang's
    /// `ParseCXXMemberInitializer`), at `=` or `{`. `= delete` and
    /// `= default` are reported here: they can only define the first
    /// declarator of a function.
    fn parse_member_initializer(&mut self, is_fn: bool) -> Option<Initializer> {
        if self.at(Punct::Equal) {
            self.bump();
            if self.at_kw(Kw::Delete)
                && (is_fn
                    || matches!(Self::punct_of(self.peek(1)), Some(Punct::Semi | Punct::Comma))
                    || self.peek(1).kind == TokKind::Eof)
            {
                let l = self.bump().span.lo;
                if is_fn {
                    let d = self
                        .s
                        .diag(DiagId::parse_default_delete_in_multiple_declaration, l)
                        .arg("delete");
                    self.emit(d);
                } else {
                    self.s.error(DiagId::parse_deleted_non_function, l);
                }
                self.skip_deleted_function_body();
                return None;
            }
            if self.at_kw(Kw::Default) {
                if is_fn {
                    let d = self
                        .s
                        .diag(DiagId::parse_default_delete_in_multiple_declaration, self.loc())
                        .arg("default");
                    self.emit(d);
                } else {
                    let l = self.bump().span.lo;
                    let d = self
                        .s
                        .diag(DiagId::parse_default_special_members, l)
                        .arg(u8::from(self.std >= kiln_lex::Std::Cxx20));
                    self.emit(d);
                }
                return None;
            }
        }
        if self.at(Punct::LBrace) {
            self.parse_init_list().ok().map(Initializer::List)
        } else {
            self.parse_assignment_expr().map(Initializer::Expr)
        }
    }

    // -- function definitions -----------------------------------------------------------

    /// The function-body of the function definition `f` ([dcl.fct.def.general],
    /// [class.base.init]), at `:`, `try` or `{`; `ctor` if `f` declares a
    /// constructor.
    pub(crate) fn parse_function_definition(&mut self, f: DeclId, ctor: bool) {
        // A body is not part of a namespace-scope declaration unless it
        // deduces the function's return type (spec/ast.md §18.14.11,
        // WP-5062). A `constexpr` body is read by every constant evaluation
        // that calls the function: its body extent records what it reads.
        // The body of a templated function, ctor-initializers included, is
        // also a read scope: its non-dependent parts are resolved here,
        // once, for every specialization (WP-5078).
        let suspended = self.s.act_on_start_definition_body(f);
        self.s.act_on_start_body_extent(f);
        let templated = self.s.ast.decls.get(f).has(DeclFlags::DEPENDENT_CTX);
        let reads = self.s.begin_part_reads(kiln_sema::PartRead::Body, templated);
        let body_wmark = self.s.written_ref_len();
        // No mangled type holds a function body (spec/ast.md §18.12.8).
        self.in_mangle_region(true, |p| p.parse_function_definition_body(f, ctor));
        // The body's part for selection coverage (spec/ast.md §18.19).
        self.s.note_body_region(f, body_wmark);
        self.s.end_part_reads(reads, kiln_sema::PartRead::Body, Some(f));
        self.s.act_on_finish_body_extent(f);
        self.s.act_on_finish_definition_body(suspended);
    }

    /// [`Self::parse_function_definition`] within its extents and its read
    /// scope.
    #[allow(
        clippy::too_many_lines,
        reason = "parses function body with constructor init, try block, and ConstexprBody region"
    )]
    fn parse_function_definition_body(&mut self, f: DeclId, ctor: bool) {
        // function-try-block ([except.pre]/1): `try ctor-initializer?
        // compound-statement handler-seq` (clang `ParseFunctionTryBlock`).
        let fn_try = self.eat_kw(Kw::Try);
        self.trace(|p| format!("start_function_def({})", p.decl_name(f)));
        self.s.act_on_start_function_def(f);
        // A constructor's mem-initializers are part of its body
        // ([dcl.fct.def.general]/1).
        let lexical = self.s.open_lexical_stmt();
        let had_colon = self.at(Punct::Colon);
        if had_colon {
            let colon = self.bump().span.lo;
            let mut count = 0usize;
            let record_clauses = ctor && self.s.ast.clause_extents.is_on();
            let mut clause_items = Vec::new();
            loop {
                let (info, ok) = self.parse_mem_initializer();
                // clang's sema rejects every mem-initializer of a
                // non-constructor (reported once, below).
                let valid = ok && ctor;
                // Each mem-initializer is a full-expression, built as soon
                // as it is parsed ([class.base.init]/7). Its `...` is the
                // last token it took.
                let mut pushed_item = false;
                if let Some(mut info) = info
                    && ctor
                {
                    let mi_place = Some(self.s.performer_from_type_head_or_unswept(info.head));
                    count += 1;
                    let ellipsis = info.pack_expansion.then(|| self.prev_lo());
                    if self.s.check_mem_initializer_packs(f, &mut info, ellipsis) {
                        if record_clauses {
                            clause_items.push(kiln_ast::clause_extents::MemInitItemExtent {
                                first: info.loc,
                                last: info.end,
                                comma: Loc::INVALID,
                            });
                            pushed_item = true;
                        }
                        self.s.note_mem_init_place(f, info.loc, mi_place);
                        self.s
                            .with_selection_place(mi_place, |s| s.act_on_mem_initializer(f, &info));
                    }
                }
                if let Some(comma) = self.eat(Punct::Comma) {
                    if pushed_item && let Some(last) = clause_items.last_mut() {
                        last.comma = comma;
                    }
                    continue;
                }
                if self.at(Punct::LBrace) {
                    break;
                }
                if valid && (self.ident().is_some() || self.at(Punct::ColonColon)) {
                    self.s.error(DiagId::parse_ctor_init_missing_comma, self.prev_end());
                    continue;
                }
                if valid {
                    self.expected_here("'{' or ','");
                }
                self.skip_until(&[Punct::LBrace], true, false);
                break;
            }
            if ctor {
                if record_clauses {
                    self.s.ast.clause_extents.record_mem_inits(f, colon, clause_items);
                }
                self.trace(|_| format!("mem_initializers({count})"));
                self.s.act_on_mem_initializers(f, &[], Some(colon));
            } else {
                self.s.error(DiagId::parse_only_constructors_take_base_inits, colon);
            }
        } else if ctor {
            self.trace(|_| "mem_initializers(0)".to_owned());
            self.s.act_on_mem_initializers(f, &[], None);
        }
        if !self.at(Punct::LBrace) {
            if !had_colon {
                self.expected_here("'{'");
            }
            let l = self.loc();
            let body = self.s.act_on_compound(&[], l, l);
            self.s.close_lexical_stmt(lexical, Some(body));
            self.trace(|p| format!("finish_function_def({})", p.decl_name(f)));
            self.s.act_on_finish_function_def(f, body, l);
            return;
        }
        if let Some(try_loc) = fn_try {
            let body_wmark = self.s.ast.written_refs.len() as u32;
            let (body, end) = self.fn_body_fp(|p| match p.parse_try_block_common(try_loc, true) {
                Some(t) => {
                    // The `}` of the last handler ends the definition.
                    let st = &p.s.ast.stmts;
                    let last = p.s.ast.lists.iter::<kiln_ast::StmtId>(st.try_handlers(t)).last();
                    let end = last.map_or(try_loc, |h| st.rbrace(st.catch_block(h)));
                    (t, end)
                }
                None => (p.s.act_on_compound(&[], try_loc, try_loc), try_loc),
            });
            self.s.close_lexical_stmt(lexical, Some(body));
            self.trace(|p| format!("finish_function_def({})", p.decl_name(f)));
            self.sync_attr_macros();
            self.s.act_on_finish_function_def(f, body, end);
            if !ctor {
                self.s.note_constexpr_body_region(f, body_wmark);
            }
            return;
        }
        let body_wmark = self.s.ast.written_refs.len() as u32;
        let (body, rbrace) = self.fn_body_fp(|p| p.parse_compound(false));
        self.s.close_lexical_stmt(lexical, Some(body));
        self.trace(|p| format!("finish_function_def({})", p.decl_name(f)));
        self.sync_attr_macros();
        self.s.act_on_finish_function_def(f, body, rbrace);
        if !ctor {
            self.s.note_constexpr_body_region(f, body_wmark);
        }
    }

    /// mem-initializer ([class.base.init]): the initializer (when sema can
    /// take it) and whether it parsed.
    /// A mem-initializer whose id is a simple-template-id class-name,
    /// possibly qualified (`Leaf<I, T>(u)...`, [class.base.init]/2): it
    /// names the base as a base-specifier would.
    fn parse_template_mem_initializer(&mut self) -> (Option<MemInitInfo>, bool) {
        let loc = self.loc();
        let wmark = self.s.written_ref_mark();
        let (ty, head) = self.parse_base_type_name(false);
        // The class name is the mem-initializer-id (spec/ast.md §18.4).
        self.rerole_type_name(wmark, RefRole::MemInit);
        let Some(ty) = ty else {
            return (None, false);
        };
        let Some(init) = self.parse_mem_init_args() else {
            return (None, false);
        };
        let pack_expansion = self.eat(Punct::Ellipsis).is_some();
        (
            Some(MemInitInfo {
                id: MemInitId::Type(ty),
                loc,
                end: self.prev_lo(),
                init,
                pack_expansion,
                head,
            }),
            true,
        )
    }

    /// `decltype(e) (args)` as a mem-initializer, at `decltype` (`loc`).
    fn parse_decltype_mem_initializer(&mut self, loc: Loc) -> (Option<MemInitInfo>, bool) {
        let (kind, ty) = self.parse_decltype_specifier();
        let Some(init) = self.parse_mem_init_args() else {
            return (None, false);
        };
        let pack_expansion = self.eat(Punct::Ellipsis).is_some();
        if kind == TypeSpecKind::DecltypeAuto {
            self.s.error(DiagId::parse_decltype_auto_invalid, loc);
        }
        // After an error the initializer is still counted, as failed
        // (no implicit base or member initializers are added).
        let ty = ty.filter(|_| kind != TypeSpecKind::DecltypeAuto).unwrap_or(QualType::ERROR);
        (
            Some(MemInitInfo {
                id: MemInitId::Type(ty),
                loc,
                end: self.prev_lo(),
                init,
                pack_expansion,
                head: None,
            }),
            true,
        )
    }

    fn parse_mem_initializer(&mut self) -> (Option<MemInitInfo>, bool) {
        if self.at_template_type_name(DeclaratorContext::TypeName) {
            return self.parse_template_mem_initializer();
        }
        // `[typename] [: r :] (args)`: a splice-type-specifier names the
        // base as in a base-specifier (P2996 [class.base.init]/1).
        let loc = self.loc();
        if let Some(ty) = self.parse_splice_type_spec_here() {
            let Some(init) = self.parse_mem_init_args() else {
                return (None, false);
            };
            let pack_expansion = self.eat(Punct::Ellipsis).is_some();
            return (
                Some(MemInitInfo {
                    id: MemInitId::Type(ty),
                    loc,
                    end: self.prev_lo(),
                    init,
                    pack_expansion,
                    head: None,
                }),
                true,
            );
        }
        let qloc = self.loc();
        let Ok(qual) = self.parse_nested_name_nns() else {
            return (None, false);
        };
        let q = qual.map(|q| q.ctx);
        let loc = self.loc();
        // class-or-decltype ([class.base.init]/1): `decltype(e)` names
        // the base by type (a dependent one is resolved at instantiation).
        if qual.is_none() && self.at_kw(Kw::Decltype) {
            return self.parse_decltype_mem_initializer(loc);
        }
        let Some(name) = self.ident() else {
            self.error_here(DiagId::parse_expected_member_or_base_name);
            return (None, false);
        };
        let link = if qual.is_some() { self.nns_link } else { RefQualifier::NONE };
        let id_span = self.bump().span;
        // The id's entry is made before its arguments' (they may be
        // dropped below); its entity once the id is resolved.
        let wid = if self.s.records_written_refs() {
            self.s.note_written_type(id_span, None, None, RefRole::MemInit, link)
        } else {
            None
        };
        let Some(init) = self.parse_mem_init_args() else {
            return (None, false);
        };
        let pack_expansion = self.eat(Punct::Ellipsis).is_some();
        let end = self.prev_lo();
        // [class.access]/4: a mem-initializer-id naming a type (a base,
        // through a typedef or its injected-class-name) is access-checked.
        if let NameClass::Type(_, d) = self.s.classify_name(name, q) {
            self.s.check_type_name_access(name, q, d, loc);
        }
        let id = match q {
            // `Bs(args)...` names a pack: resolve the type now so that
            // instantiation can expand it ([temp.variadic]/5).
            None if pack_expansion => match self.s.classify_name(name, None) {
                NameClass::Type(ty, d) => MemInitId::Type(self.named_type(ty, d)),
                _ => MemInitId::Ident(name),
            },
            // A template type parameter cannot be redeclared by a member
            // ([temp.local]/6), so naming one is a base: resolve it now,
            // since instantiation re-resolves identifiers in the
            // instantiated class, where the parameter is not in scope.
            None => match self.s.classify_name(name, None) {
                NameClass::Type(ty, d)
                    if self.s.ast.decls.get(d).kind() == DeclKind::TemplateTypeParm =>
                {
                    MemInitId::Type(self.named_type(ty, d))
                }
                _ => MemInitId::Ident(name),
            },
            Some(q) => {
                if let NameClass::Type(ty, d) = self.s.classify_name(name, Some(q)) {
                    if self.s.diagnose_ambiguous_name(name, Some(q), loc) {
                        MemInitId::Type(QualType::ERROR)
                    } else {
                        MemInitId::Type(self.named_type(ty, d))
                    }
                } else if let Some(d) = self.s.inherited_injected_class(name, Some(q)) {
                    // `D::B()` naming the injected-class-name of a base
                    // class template specialization ([temp.local]/1-2,
                    // [class.base.init]/2).
                    self.s.mark_type_referenced(d);
                    MemInitId::Type(self.s.elaborated_tag_type(d, TagKeyword::None))
                } else if let Some(ty) = qual.and_then(|qual| {
                    self.s.act_unknown_specialization_type(qual, name, TagKeyword::None, loc)
                }) {
                    // `T::B(1)`, or `D::B(1)` reaching a dependent base:
                    // a type resolved at instantiation ([class.base.init]/2).
                    MemInitId::Type(ty)
                } else {
                    // [class.base.init]/2: a qualified mem-initializer-id
                    // is looked up as a type only (a member is named
                    // unqualified); naming no type it names neither a
                    // member nor a base (clang's
                    // `err_mem_init_not_member_or_class`, at the name).
                    // Counted as a failed initializer, so no implicit
                    // base or member initializers are added.
                    let d = self
                        .s
                        .diag(DiagId::sema_init_mem_not_member_or_base, loc)
                        .arg(self.s.ast.symbols().as_str(name).to_owned());
                    self.emit(d);
                    MemInitId::Type(QualType::ERROR)
                }
            }
        };
        if let Some(w) = wid {
            self.s.resolve_written_mem_init(w, &id);
        }
        let head = wid.map(|w| kiln_sema::performer::TypeHead::written(w, id_span.lo));
        // A qualified base is written from its nested-name-specifier
        // (clang: the `ElaboratedTypeLoc`'s begin, where the initializer
        // and its construction start).
        let loc = if q.is_some() { qloc } else { loc };
        (Some(MemInitInfo { id, loc, end, init, pack_expansion, head }), true)
    }

    /// The `( expression-list )` or braced-init-list of a mem-initializer.
    fn parse_mem_init_args(&mut self) -> Option<Initializer> {
        if self.at(Punct::LBrace) {
            return self.parse_init_list().ok().map(Initializer::List);
        }
        if self.at(Punct::LParen) {
            return self.parse_initializer(Some(InitStyle::Call), false).ok().flatten();
        }
        self.expected_here("'(' or '{'");
        None
    }

    /// The type a class-name names, as a type-specifier would write it.
    fn named_type(&mut self, ty: QualType, d: DeclId) -> QualType {
        self.s.mark_type_referenced(d);
        if kiln_sema::lookup::is_tag_kind(self.s.ast.decls.get(d).kind()) {
            self.s.elaborated_tag_type(d, TagKeyword::None)
        } else {
            ty
        }
    }

    /// `= default ;` / `= delete ;` / `= delete ( string-literal ) ;` after
    /// the first declarator of a function ([dcl.fct.def.general]), at `=`;
    /// `f` is the function (`None` when sema made none).
    pub(crate) fn parse_defaulted_or_deleted(&mut self, f: Option<DeclId>) {
        if let Some(f) = f {
            self.s.act_on_function_definition_declarator(f);
        }
        let eq = self.bump().span.lo;
        let kw = self.bump();
        let is_delete = self.kw_of(kw) == Some(Kw::Delete);
        let what = if is_delete { "delete" } else { "default" };
        let mut msg = None;
        if is_delete && self.at(Punct::LParen) {
            let open = self.bump().span.lo;
            if self.at_string() {
                msg = self.parse_string_literal(true);
            } else {
                let d = self
                    .s
                    .diag(DiagId::parse_expected_string_literal_in, self.loc())
                    .arg("'delete'");
                self.emit(d);
                self.skip_until(&[Punct::RParen], true, false);
            }
            self.expect_closing(Punct::RParen, Punct::LParen, open);
        }
        // `= default`, `= delete ("why")`: the body's extent (spec/ast.md §19).
        self.ext_body(f, eq);
        if let Some(f) = f {
            if is_delete {
                self.trace(|_| "deleted".to_owned());
                self.s.act_on_deleted(f, kw.span.lo, msg);
            } else {
                self.trace(|_| "defaulted".to_owned());
                self.s.act_on_defaulted(f, kw.span.lo);
            }
        } else if !is_delete {
            self.s.act_on_defaulted_rejected_friend_spec(kw.span.lo);
        }
        match Self::punct_of(self.tok()) {
            Some(Punct::Comma) => {
                let d = self
                    .s
                    .diag(DiagId::parse_default_delete_in_multiple_declaration, kw.span.lo)
                    .arg(what);
                self.emit(d);
                self.skip_until(&[Punct::Semi], false, true);
            }
            Some(Punct::Semi) => {
                self.bump();
            }
            Some(Punct::Colon) => {
                let d = self.s.diag(DiagId::parse_expected_after, self.loc()).arg(what).arg("';'");
                self.emit(d);
                self.bump();
            }
            _ => {
                let d =
                    self.s.diag(DiagId::parse_expected_after, self.prev_end()).arg(what).arg("';'");
                self.emit(d);
                self.skip_until(&[Punct::Semi], false, true);
            }
        }
    }

    // -- member declarations ------------------------------------------------------------

    /// The member-declarations that a leading token decides (empty
    /// declarations, access specifiers, `static_assert`, `using`,
    /// templates): parses one and returns true, or returns false.
    /// The class-key of the class being defined, as clang's
    /// `err_pragma_misplaced_in_decl` names it.
    pub(crate) fn class_key_name(&self) -> &'static str {
        let tag = self.late.last().and_then(|c| self.s.ast.decls.record(c.record));
        match tag.map(|r| r.tag) {
            Some(kiln_ast::decl::TagKind::Class) => "class",
            Some(kiln_ast::decl::TagKind::Union) => "union",
            _ => "struct",
        }
    }

    fn parse_member_declaration_leader(&mut self) -> bool {
        let loc = self.loc();
        // A loop-hint or FP pragma in a class (clang
        // `ParseCXXClassMemberDeclarationWithPragmas`): only the pragma is
        // skipped.
        if let Some(h) = self.take_loop_hints() {
            let tag = self.class_key_name();
            let d = self.s.diag(DiagId::parse_pragma_misplaced_in_decl, h[0].start).arg(tag);
            self.emit(d);
            return true;
        }
        if self.reject_unused_pragmas_in_class() {
            return true;
        }
        if self.take_fp_pragmas(FpAt::Class(self.class_key_name())) {
            return true;
        }
        match (Self::punct_of(self.tok()), self.kw()) {
            (Some(Punct::Semi), _) => {
                self.bump();
                // clang `ConsumeExtraSemi(InsideStruct)`: one report for the
                // `;`s of a line. Only before C++11, where GCC rejects it too.
                if self.cxx98_extra_semis() {
                    let d = self
                        .s
                        .diag(DiagId::parse_ext_extra_semi_in_class, loc)
                        .arg(self.class_key_name());
                    self.emit(d);
                }
                true
            }
            (_, Some(k @ (Kw::Public | Kw::Private | Kw::Protected))) => {
                let access = match k {
                    Kw::Public => Access::Public,
                    Kw::Protected => Access::Protected,
                    _ => Access::Private,
                };
                self.bump();
                if self.eat(Punct::Colon).is_none() {
                    if self.at(Punct::Semi) {
                        self.expected_here("':'");
                        self.bump();
                    } else {
                        let d = self.s.diag(DiagId::parse_expected, self.prev_end()).arg("':'");
                        self.emit(d);
                    }
                }
                self.trace(|_| "access_spec".to_owned());
                let a = self.s.act_on_access_spec(access, loc);
                let begin = self.ext_begin();
                self.ext_finish_one(a, begin);
                true
            }
            (_, Some(Kw::StaticAssert)) => {
                self.parse_static_assert();
                true
            }
            _ if self.at_consteval_block() => {
                self.parse_consteval_block();
                true
            }
            (_, Some(Kw::Using)) => {
                // Non-template member `using` declarations are not delayed in
                // clang's `ParseCXXClassMemberDeclaration`.
                if let Some(level) = self.member_depr.take() {
                    self.s.end_delayed_deprecation_to(level, None);
                }
                if self.kw_of(self.peek(1)) == Some(Kw::Namespace) {
                    self.error_here(DiagId::parse_using_namespace_in_class);
                    self.skip_to_semi();
                    return true;
                }
                self.parse_using();
                true
            }
            _ if self.at_attributed_using() => {
                if let Some(level) = self.member_depr.take() {
                    self.s.end_delayed_deprecation_to(level, None);
                }
                self.parse_attributed_using_in(DeclaratorContext::Member);
                true
            }
            (_, Some(Kw::Template))
                if !self.peek_is(1, Punct::SpliceOpen) && !self.peek_is(1, Punct::Less) =>
            {
                // A member-declaration has no explicit instantiation
                // ([class.mem.general]/1, [temp.explicit]/3: it appears
                // in a namespace scope); clang parses a template head and
                // reports the missing `<` (WP-1692).
                self.bump();
                let d = self.s.diag(DiagId::parse_expected_after, self.loc()).arg("'template'");
                let d = d.arg("'<'");
                self.emit(d);
                self.skip_unsupported_declaration();
                true
            }
            (_, Some(Kw::Template)) if !self.peek_is(1, Punct::SpliceOpen) => {
                self.parse_template_declaration(DeclaratorContext::Member);
                self.s.act_on_end_abbreviated();
                true
            }
            _ => match self.at_access_declaration() {
                Some(name) => {
                    self.parse_access_declaration(loc, name);
                    true
                }
                None => false,
            },
        }
    }

    /// C++98 [class.access.dcl]: `A::f;` in a member-specification is an
    /// access declaration, `qualified-id ;` (clang's tentative parse in
    /// `ParseCXXClassMemberDeclaration`). Returns the index of the
    /// unqualified-id. Only `name ::` pairs are walked, with no template
    /// argument skipped, so a member whose type is qualified
    /// (`std::vector<int> v;`) costs a few token peeks. A template-id in
    /// the qualifier (`I<T>::B::f;`) is walked too, its arguments skipped:
    /// deprecated before C++11, and from C++11 on the error clang gives
    /// rather than a parse error (WP-1513).
    fn at_access_declaration(&self) -> Option<usize> {
        if self.s.is_c()
            || self.ident().is_none()
            || !(self.peek_is(1, Punct::ColonColon) || self.peek_is(1, Punct::Less))
        {
            return None;
        }
        let mut i = self.pos();
        while self.ident_of(self.tok_at(i)).is_some() {
            let mut j = i + 1;
            if Self::punct_of(self.tok_at(j)) == Some(Punct::Less) {
                match self.skip_template_args(j) {
                    Some((close, false)) => j = close + 1,
                    _ => return None,
                }
            }
            if Self::punct_of(self.tok_at(j)) != Some(Punct::ColonColon) {
                break;
            }
            i = j + 1;
        }
        if i == self.pos() {
            return None;
        }
        if self.ident_of(self.tok_at(i)).is_some() {
            return (Self::punct_of(self.tok_at(i + 1)) == Some(Punct::Semi)).then_some(i);
        }
        if self.kw_of(self.tok_at(i)) != Some(Kw::Operator) {
            return None;
        }
        // `A::operator int;`, `A::operator+;`, `A::operator();`: a `;`
        // before any `{` or `(` (but the `()` of `operator()`).
        let mut j = i + 1;
        if Self::punct_of(self.tok_at(j)) == Some(Punct::LParen)
            && Self::punct_of(self.tok_at(j + 1)) == Some(Punct::RParen)
        {
            j += 2;
        }
        loop {
            if self.tok_at(j).is_eof() {
                return None;
            }
            match Self::punct_of(self.tok_at(j)) {
                Some(Punct::Semi) => return Some(i),
                Some(Punct::LBrace | Punct::RBrace | Punct::LParen) => return None,
                _ => j += 1,
            }
        }
    }

    /// An access declaration ([`Parser::at_access_declaration`]): ill-formed
    /// since C++11 (removed from [class.access]), deprecated in C++98
    /// ([depr.access.dcl]). Reported
    /// at the unqualified-id as clang does, and recovered as the
    /// using-declaration it means ([namespace.udecl]).
    /// A constructor named so (`B::B;`, [class.qual]/2) is, before
    /// C++11, only sema's "using declaration cannot refer to a
    /// constructor" (clang `ActOnUsingDeclaration` returns before its
    /// deprecation warning).
    fn parse_access_declaration(&mut self, loc: Loc, name: usize) {
        let at = self.tok_at(name).span.lo;
        let cxx11 = self.std >= kiln_lex::Std::Cxx11;
        if cxx11 || !self.access_declaration_names_ctor(name) {
            let id = if cxx11 {
                DiagId::parse_access_decl
            } else {
                DiagId::parse_access_decl_deprecated
            };
            let d = self.s.diag(id, at);
            self.emit(d);
        }
        self.trace(|_| "access_decl".to_owned());
        self.parse_using_declaration(loc, false);
    }

    /// Whether the unqualified-id at token `name` of an access declaration
    /// spells the qualifier's last component (`D<T>::D;`).
    fn access_declaration_names_ctor(&self, name: usize) -> bool {
        let (mut i, mut last) = (self.pos(), None);
        while i < name {
            let Some(id) = self.ident_of(self.tok_at(i)) else { return false };
            let mut j = i + 1;
            if Self::punct_of(self.tok_at(j)) == Some(Punct::Less) {
                match self.skip_template_args(j) {
                    Some((close, false)) => j = close + 1,
                    _ => return false,
                }
            }
            last = Some(id);
            i = j + 1;
        }
        last.is_some() && last == self.ident_of(self.tok_at(name))
    }

    /// The part of a member-declarator after the declarator itself, up to
    /// its initializer ([class.mem.general]; clang's
    /// `ParseCXXMemberDeclaratorBeforeInitializer`): a bit-width or
    /// virt-specifiers, an asm label and attributes. Returns whether a
    /// bit-width was present and whether it failed to parse.
    fn parse_member_declarator_tail(&mut self, d: &mut Declarator, friend: bool) -> (bool, bool) {
        let mut has_width = false;
        let mut width_failed = false;
        if !d.is_function_declarator() && self.at(Punct::Colon) {
            self.bump();
            has_width = true;
            if let Some(w) = self.parse_constant_expr() {
                d.bit_width = Some(w);
            } else {
                width_failed = true;
                self.skip_until(&[Punct::Comma], true, false);
            }
        } else {
            self.parse_virt_specifiers(d, friend);
        }
        match self.parse_asm_label() {
            Ok(l) => {
                if l.is_some() {
                    d.end = self.prev_lo();
                }
                d.asm_label = l;
            }
            Err(()) => {
                self.skip_until(&[Punct::Comma], true, false);
            }
        }
        self.gnu_attr_end = Loc::INVALID;
        if d.is_function_declarator()
            && d.asm_label.is_none()
            && d.virt_final.is_none()
            && d.virt_override.is_none()
        {
            // `void f() [[a]];`: the function type's (not yet checked),
            // parsed with the function declarator in clang
            // (`ParseFunctionDeclarator`), so only a C++11 specifier-seq
            // right after it; one after the GNU attributes is reported.
            self.parse_cxx11_attr_seq(&mut d.attrs);
        }
        self.parse_member_tail_attrs(d);
        // GNU attributes (closed by `))`) extend the declarator's range;
        // C++11 ones (`]]`) do not (clang `MaybeParseGNUAttributes(D)`).
        if self.gnu_attr_end != Loc::INVALID {
            d.end = self.gnu_attr_end;
        }
        if !has_width && d.virt_final.is_none() && d.virt_override.is_none() {
            self.parse_virt_specifiers(d, friend);
        }
        // So does the last virt-specifier, wherever it was written.
        if let Some(v) = d.virt_final.max(d.virt_override) {
            d.end = v;
        }
        (has_width, width_failed)
    }

    /// Saves a default member initializer (`= x` or `{x}`) for replay
    /// after the outermost class ([class.mem.general]/7, spec/parse.md
    /// §4.1).
    fn save_nsdmi(&mut self, decl: Option<DeclId>) {
        let (buf, ()) = self.capture_tokens(|p, out| {
            if p.at(Punct::Equal) {
                p.take_into(out);
                p.capture_initializer(InitKind::Nsdmi, out);
            } else {
                p.take_into(out);
                p.capture_until(&[Punct::RBrace], out, true, true);
            }
        });
        let end = self.loc();
        if let Some(field) = decl
            && self.s.ast.decls.get(field).kind() == DeclKind::Field
        {
            self.push_late(LateItem::Nsdmi { field, toks: buf.finish(end) });
        }
    }

    /// A member initializer parsed in place: a static data member's
    /// ([class.static.data]/3) or a function's non-pure `= x`. With no
    /// initializer, a static data member is uninitialized.
    fn parse_member_init_in_place(
        &mut self,
        d: &Declarator,
        decl: Option<DeclId>,
        init: bool,
        is_static: bool,
        ds_place: Option<kiln_sema::performer::Performer>,
    ) {
        let is_fn = d.is_function_declarator();
        let var = decl.filter(|&v| self.s.ast.decls.get(v).kind() == DeclKind::Var);
        if !init {
            if is_static && let Some(v) = var {
                self.s.with_selection_place(ds_place, |s| s.act_on_uninit(v));
            }
            return;
        }
        let saved_depr = self.s.enter_member_depr_init(var);
        let depr_level = (!is_fn).then(|| self.s.begin_delayed_init_deprecation(var));
        let access_level = (!is_fn).then(|| self.s.begin_delayed_init_access());
        let init_wmark = self.s.ast.written_refs.len() as u32;
        let reads = self.s.begin_written_var_init_reads(var);
        match self.parse_member_initializer(is_fn) {
            Some(_) if is_fn => {
                if !d.invalid {
                    self.s.error(DiagId::parse_bad_pure_specifier, d.name_loc());
                }
            }
            Some(i) => {
                if let Some(v) = var {
                    self.trace(|_| "init".to_owned());
                    self.s.with_selection_place(ds_place, |s| s.act_on_init(v, i));
                    self.s.note_var_init_region(v, init_wmark);
                }
            }
            None => {
                if let Some(v) = var {
                    self.s.with_selection_place(ds_place, |s| s.act_on_uninit(v));
                }
                self.skip_until(&[Punct::Comma], true, false);
            }
        }
        if let Some(v) = var {
            self.s.end_var_init_reads(reads, v);
        }
        self.s.end_delayed_init_diagnostics(depr_level, access_level, var);
        self.s.exit_member_depr_init(saved_depr);
    }

    /// The type named by a member declaration's decl-specifiers, formed
    /// once the first declarator is known: clang reports a missing type
    /// specifier at its name.
    /// clang forms each member declarator's type anew: a decl-specifier
    /// error is repeated per declarator ([`Parser::repeat_declspec_errors`])
    /// and every later declarator without a type is reported
    /// (`static y, z;`).
    fn repeat_member_declspec_errors(
        &mut self,
        ds: &DeclSpec,
        d: &Declarator,
        first: bool,
        restrict_error: &mut Option<(Loc, QualType)>,
    ) {
        self.repeat_declspec_errors(restrict_error, first);
        let untyped = !ds.has_type_specifier() && !ds.invalid;
        if !first && untyped && !d.invalid && d.special.is_none() {
            self.s.error(DiagId::parse_missing_type_specifier, d.name_loc());
        }
    }

    fn member_base_type(&mut self, ds: &DeclSpec, d: &Declarator) -> QualType {
        if !ds.has_type_specifier() && is_deduction_guide(d) {
            self.s.plain_auto_type()
        } else if !ds.has_type_specifier() && is_untyped_special(d) {
            QualType::VOID
        } else if !ds.has_type_specifier()
            && (d.invalid || (!d.has_name() && !self.at(Punct::Colon)))
        {
            // A malformed special declarator-id (`operator;`) is reported;
            // clang adds nothing about the type. Nor does it for a
            // declarator with no name (`static "C" ...`): clang reports only
            // "expected member name" and never builds the type.
            QualType::ERROR
        } else {
            self.s.type_from_declspec_at(ds, d.name_loc())
        }
    }

    /// `decl-specifier-seq ;` in a class: a friend class declaration or a
    /// declaration with no declarator ([class.mem.general]/3).
    fn act_on_member_decl_spec_only(&mut self, ds: &DeclSpec) -> Option<DeclId> {
        if let Some(fl) = ds.friend {
            self.trace(|_| "friend".to_owned());
            let base = self.s.type_from_declspec(ds);
            self.s.act_on_friend(ds, base, None, fl)
        } else {
            self.trace(|_| "decl_spec_only".to_owned());
            self.s.act_on_decl_spec_only(ds)
        }
    }

    /// `friend friend-type-specifier-list ;` with a `...` or `,` after its
    /// first friend-type-specifier ([class.friend]/3, P2893; clang's
    /// variadic friend path in `ParseCXXClassMemberDeclaration`): one
    /// friend declaration per friend-type-specifier, each optionally a
    /// pack expansion. `ds` holds the first specifier; the `friend` at
    /// `fl` applies to all of them.
    fn parse_friend_type_list(&mut self, mut ds: DeclSpec, fl: Loc, begin: Loc) {
        if self.std < kiln_lex::Std::Cxx26 {
            let d = self.s.diag(DiagId::parse_ext_variadic_friend, self.loc());
            self.emit(d);
        }
        let mut friends = Vec::new();
        loop {
            let lo = ds.loc;
            if !ds.has_type_specifier() {
                // `friend A, f;`: not a type (clang: the free-standing
                // decl-specifier-seq is invalid; the rest is skipped).
                self.error_here(DiagId::parse_missing_type_specifier);
                self.skip_to_semi();
                return;
            }
            let ellipsis = self.eat(Punct::Ellipsis);
            let base = self.s.type_from_declspec(&ds);
            let f = self.s.act_on_friend_type(&ds, base, ellipsis, fl);
            // Each friend-type-specifier's own range (spec/ast.md §19.5).
            if let Some(f) = f {
                let own = Span::new(lo, self.prev_end());
                if let Some(e) = self.ext_row(f) {
                    e.own = own;
                }
                friends.push(f);
            }
            if self.eat(Punct::Comma).is_none() {
                break;
            }
            ds = self.parse_decl_specifiers_from(DeclaratorContext::Member, Some(fl));
        }
        // clang's `ExpectAndConsume`: nothing is skipped.
        if self.eat(Punct::Semi).is_none() {
            let at = self.expected_loc();
            let d =
                self.s.diag(DiagId::parse_expected_semi_after_stmt, at).arg("friend declaration");
            self.emit(d);
        }
        self.ext_finish(&friends, begin);
    }

    /// A member declaration with no decl-specifiers that is neither a
    /// special member nor a declarator without a type
    /// ([`Parser::at_implicit_int_declarator`]), skipped to its `;`
    /// ([dcl.spec.general]/3; also how a friend-type-specifier-list that
    /// lacks its `;` recovers, since nothing is skipped after it). `()` is
    /// clang's parenthesized declarator wanting a name, reported at the
    /// `)`. Anything else is "expected member name or ';'".
    /// A member declaration with no type-specifier whose declarator-id
    /// is a qualified name ([`Parser::at_qualified_implicit_int_declarator`]),
    /// except `R::g;`: an access declaration (not implemented), which
    /// keeps the "expected member name" recovery.
    fn at_qualified_member_declarator(&self) -> bool {
        let access = matches!(self.scan_name_qual_at(self.pos()),
            Some((end, false, _, _, Some(_))) if Self::punct_of(self.tok_at(end)) == Some(Punct::Semi));
        !access && self.at_qualified_implicit_int_declarator()
    }

    fn member_without_type(&mut self) {
        if self.at(Punct::LParen) && Self::punct_of(self.peek(1)) == Some(Punct::RParen) {
            self.bump();
        }
        self.error_here(DiagId::parse_expected_member_name);
        self.skip_to_semi();
    }

    /// True at a name that does not name a type followed by `;`, `=`,
    /// `,`, `[`, `(` or `{`, where no decl-specifier was written: a
    /// declarator without a type (`y;`, `y();`). clang declares it as an
    /// invalid `int` after "a type specifier is required for all
    /// declarations" at the name (`err_missing_type_specifier`), so later
    /// uses of the name are not diagnosed again.
    pub(crate) fn at_implicit_int_declarator(&self) -> bool {
        self.ident_of(self.tok()).is_some()
            && matches!(
                Self::punct_of(self.peek(1)),
                Some(
                    Punct::Semi
                        | Punct::Equal
                        | Punct::Comma
                        | Punct::LSquare
                        | Punct::LParen
                        | Punct::LBrace
                )
            )
    }

    /// The default member initializer of `decl`, saved for the complete
    /// class. [dcl.array]/3: for an array of unknown bound (`unbounded`)
    /// it is not an initializer that can deduce a bound (clang
    /// `err_incomplete_array_member_init`), at the initializer; the member
    /// is invalid (no flexible array member checks, spec/sema.md §5.8).
    fn save_member_nsdmi(&mut self, unbounded: bool, decl: Option<DeclId>) {
        // C++11 added default member initializers; before it clang's
        // `ext_nonstatic_member_init` at the `=` or `{`. A function declared
        // through a typedef of function type takes `= 0` as its
        // pure-specifier (clang `isDeclarationOfFunction`).
        if self.std < kiln_lex::Std::Cxx11
            && !decl.is_some_and(|x| self.s.ast.decls.get(x).kind().is_function())
        {
            self.error_here(DiagId::parse_ext_nonstatic_member_init);
        }
        if !unbounded {
            self.save_nsdmi(decl);
            return;
        }
        self.error_here(DiagId::parse_incomplete_array_member_init);
        self.skip_until(&[Punct::Comma], true, false);
        if let Some(x) = decl {
            self.s.invalidate(x);
        }
    }

    /// [dcl.attr.grammar]/5: an attribute-specifier-seq appertaining to
    /// a friend declaration requires it to be a definition: before a
    /// friend type or friend function declaration clang reports `an
    /// attribute list cannot appear here` at its start and drops it.
    fn prohibit_friend_lead_attrs(&mut self, ds: &mut DeclSpec) {
        if ds.friend.is_none() {
            return;
        }
        let Some(at) = ds.lead_cxx11 else { return };
        self.s.error(DiagId::parse_attributes_not_allowed, at);
        Self::drop_lead_cxx11(&self.s.ast.attrs, ds);
    }

    /// member-declaration ([class.mem]; clang's
    /// `ParseCXXClassMemberDeclaration`).
    pub(crate) fn parse_member_declaration(&mut self) {
        // Deprecation warnings in the template-head, decl-specifiers and
        // first declarator wait for the member they declare (clang's
        // `ParsingDeclRAIIObject`).
        let level = self.s.begin_delayed_deprecation();
        let saved = self.member_depr.replace(level);
        self.parse_member_declaration_body();
        self.member_depr = saved;
        self.s.end_delayed_deprecation_to(level, None);
    }

    /// Member declaration after an already-opened template head, reusing the
    /// enclosing `member_depr` delay point so template-head warnings wait for
    /// the declared member.
    pub(crate) fn parse_member_declaration_after_template(&mut self) {
        self.parse_member_declaration_body();
    }

    fn parse_member_declaration_body(&mut self) {
        // The member's declarators claim its written names (spec/ast.md
        // §18.3).
        let wmark = self.member_ref_mark;
        self.member_ref_mark = self.s.written_ref_mark();
        // The member's first token (spec/ast.md §19.3).
        let read_mark = self.s.decl_read_scope_mark();
        // In a class template's definition, each member-declaration is an
        // extent of its own (spec/ast.md §18.14.11).
        self.s.act_on_start_member_declaration();
        self.ext_lead();
        self.parse_member_declaration_inner();
        self.ext_drop_lead();
        self.s.act_on_finish_member_declaration();
        self.s.truncate_decl_read_scopes(read_mark);
        self.member_ref_mark = wmark;
    }

    /// After empty decl-specifiers: no declarator that may omit them
    /// (a special member, an implicit-int declarator, or a qualified
    /// member name) follows.
    fn at_member_without_type(&mut self) -> bool {
        !self.at_special_declarator(DeclaratorContext::Member, false)
            && !self.at_implicit_int_declarator()
            && !self.at_qualified_member_declarator()
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one member-declarator list, each kind handled inline"
    )]
    fn parse_member_declaration_inner(&mut self) {
        if self.at_kw(Kw::Extension) {
            // `__extension__ member-declaration`, silenced as a whole.
            let entered = self.enter_extension();
            self.parse_member_declaration_inner();
            self.leave_extension(entered);
            return;
        }
        let tmpl_kind = self.template_decl_kind.take();
        if !self.stack_ok() || self.parse_member_declaration_leader() {
            return;
        }
        let ds_depr_mark = self.s.delayed_deprecation_mark();
        let begin = self.ext_begin();
        let specs_pos = self.pos();
        let specs_mark = self.s.selection_mark();
        let mut ds = self.parse_decl_specifiers(DeclaratorContext::Member);
        let ds_place = self.s.performer_from_type_head(ds.type_head);
        let specs_end = self.ext_specs_end(specs_pos);
        // C23 6.7.2.1p1: a member takes a specifier-qualifier-list, no
        // storage class (clang `ParseStructDeclaration`).
        if self.s.is_c() {
            self.reject_type_name_specifiers(&mut ds, false);
        }
        if let Some(fl) = ds.friend
            && (self.at(Punct::Ellipsis) || self.at(Punct::Comma))
        {
            self.prohibit_friend_lead_attrs(&mut ds);
            self.parse_friend_type_list(ds, fl, begin);
            return;
        }
        let mut tmpl_group = self.template_group(tmpl_kind);
        if self.at(Punct::Semi) {
            if ds.tag.is_some() && tmpl_kind == Some(TemplateDeclKind::ExplicitSpecialization) {
                self.s.discard_delayed_deprecations_since(ds_depr_mark);
            }
            self.prohibit_friend_lead_attrs(&mut ds);
            self.bump();
            let d = self.act_on_member_decl_spec_only(&ds);
            if let Some(level) = self.member_depr.take() {
                self.s.end_delayed_deprecation_to(level, d);
            }
            let group = Self::ext_group(&ds, d.as_slice());
            self.ext_finish(&group, begin);
            return;
        }
        if ds.is_empty() && self.at_member_without_type() {
            self.member_without_type();
            return;
        }
        let is_static = matches!(ds.storage, Some((StorageSpec::Static, _)));
        let is_typedef = ds.is_typedef();
        let ds_range = Span::new(ds.lead_cxx11.unwrap_or(ds.loc), self.prev_end());
        let mut base_ty: Option<QualType> = None;
        let mut restrict_error = None;
        let mut first = true;
        let mut group = self.s.group_after_specifiers(self.member_ref_mark);
        let mut ext_decls = Vec::new();
        loop {
            if !first {
                let level = self.s.begin_delayed_deprecation();
                self.member_depr = Some(level);
            }
            let mut d = Declarator::new(DeclaratorContext::Member, self.loc());
            d.friend = ds.friend.is_some();
            d.typedef = is_typedef;
            d.typed = ds.has_type_specifier();
            self.late_fn = LateFnParts {
                delay_args: !is_typedef,
                // A friend function's noexcept-specifier is a
                // complete-class context too ([class.mem.general]/7), as
                // in clang 19, unless it names a member of another class.
                delay_noexcept: !is_typedef,
                ..LateFnParts::default()
            };
            // clang's `ParseCXXClassMemberDeclaration` and
            // `ParseStructDeclaration`: a later member-declarator may
            // begin with GNU attributes.
            d.attr_mark.0 = self.s.ast.clause_extents.attr_mark();
            let before_attrs = self.attr_serial;
            let before_other_attrs = self.other_attr_serial;
            if !first {
                self.parse_declarator_gnu_attr_seq(&mut d);
            }
            // [class.mem.general]/1: a member-declarator is never a
            // structured binding declaration (clang `err_decomp_decl_context`
            // at the `[`); the rest of the declaration is skipped, so its
            // names are not looked up.
            if self.at_member_decomposition() {
                self.s.error(DiagId::sema_decomp_decl_context, self.loc());
                self.skip_to_semi();
                return;
            }
            let mut decl_locus = self.prev_end();
            if !self.at(Punct::Colon) {
                let saved = self.member_ds_range.replace(ds_range);
                // The type's selections go with the first declarator. Without
                // a type they are the class's: `explicit(sizeof(C(1)) > 0)`.
                let mark = if first && d.typed { specs_mark } else { self.s.selection_mark() };
                self.parse_declarator_in_group(&ds, &mut d);
                if d.is_function_declarator()
                    && !d.friend
                    && !is_typedef
                    && tmpl_kind != Some(TemplateDeclKind::Template)
                {
                    self.s.hold_declarator_selections(mark);
                }
                self.member_ds_range = saved;
                decl_locus = self.prev_end();
                if tmpl_kind == Some(TemplateDeclKind::ExplicitSpecialization) {
                    self.s.discard_delayed_deprecations_since(ds_depr_mark);
                }
                self.parse_trailing_requires(&mut d);
                self.set_declarator_end(&mut d);
            }
            let mut parts = mem::take(&mut self.late_fn);
            let base = *base_ty.get_or_insert_with(|| self.member_base_type(&ds, &d));
            self.repeat_member_declspec_errors(&ds, &d, first, &mut restrict_error);
            let is_fn = d.is_function_declarator();
            let fn_place = ds_place;
            let (has_width, width_failed) =
                self.parse_member_declarator_tail(&mut d, ds.friend.is_some());
            if !d.has_name() && has_width {
                decl_locus = self.prev_end();
            }
            d.attr_mark.1 = self.s.ast.clause_extents.attr_mark();
            d.had_attr_syntax = self.attr_serial != before_attrs;
            d.had_other_attr_syntax = self.other_attr_serial != before_other_attrs;
            // [dcl.contract.func]/1: after the virt-specifiers; a
            // complete-class context ([class.mem.general]/7).
            parts.contracts = if is_fn { self.capture_member_contract_specs() } else { None };
            if !d.has_name() && !has_width {
                if !d.invalid {
                    self.error_expected_member_name(ds_range);
                }
                self.skip_until(&[Punct::RBrace], true, false);
                if first {
                    self.eat(Punct::Semi);
                    return;
                }
                break;
            }
            if first && is_fn && self.at_function_definition() {
                d.defaulted = self.at_eq_default();
                self.parse_member_function_definition(
                    &ds,
                    base,
                    &d,
                    parts,
                    (begin, specs_end, decl_locus),
                    fn_place,
                );
                return;
            }
            if first {
                self.prohibit_friend_lead_attrs(&mut ds);
            }
            // A member variable template specialization is static ([temp.expl.spec]/3).
            let is_static = is_static || d.spec_id.is_some();
            let data_member = !is_static && !is_typedef && ds.friend.is_none();
            let eq = self.loc();
            let (nsdmi, init) = self.classify_member_init(&mut d, has_width, is_fn, data_member);
            // A pure-specifier `= 0` is the body (spec/ast.md §19.2).
            let pure = d.pure.map(|_| Span::new(eq, self.prev_end()));
            let (decl, target) = if width_failed {
                (None, None)
            } else {
                let decl_place = Some(
                    d.id_ref
                        .map(|id| kiln_sema::performer::Performer::written_type(id, d.id_ref_loc))
                        .or(ds_place)
                        .unwrap_or(kiln_sema::performer::Performer::unswept(
                            kiln_sema::performer::SiteKind::TypeHead,
                        )),
                );
                let pushed = self.s.push_selection_place(decl_place);
                let res = self.act_on_member(&ds, base, &d);
                self.s.pop_selection_place(pushed);
                res
            };
            if let Some(fd) = decl
                && ds_place.is_some()
                && matches!(
                    self.s.ast.decls.get(fd).kind(),
                    DeclKind::Field
                        | DeclKind::Function
                        | DeclKind::CXXMethod
                        | DeclKind::CXXConversion
                        | DeclKind::Var
                )
            {
                self.s.note_decl_type_place(fd, ds_place);
            }
            self.record_declarator_end(target, &d);
            self.check_friend_without_contracts(is_fn, &ds, &parts, target, &d);
            if is_fn && ds.friend.is_some() {
                self.s.reject_friend_param_annotations(target);
            }
            if let Some(x) = decl {
                self.s.act_on_group_declarator(&mut group, x);
            }
            if nsdmi {
                self.save_member_nsdmi(d.is_array_of_unknown_bound(), decl);
            } else {
                self.parse_member_init_in_place(&d, decl, init, is_static, ds_place);
                self.s.claim_written_refs(self.member_ref_mark, decl);
            }
            if self.ext_on() {
                if let Some(pure) = pure {
                    self.ext_set_body(target, pure, pure);
                }
                self.ext_locus(decl, decl_locus);
                if target != decl {
                    self.ext_locus(target, decl_locus);
                }
                self.ext_member(decl, target, &d, specs_end, &mut ext_decls);
            }
            if !parts.is_empty() {
                if let Some(fd) = decl
                    && self.s.ast.decls.get(fd).kind() == DeclKind::Friend
                {
                    parts.friend_decl = Some(fd);
                    if let Some(q) = d.qualifier
                        && self.s.ast.decls.get(q).kind() == DeclKind::Namespace
                    {
                        parts.friend_ns_qual = Some(q);
                    }
                    if target.is_none()
                        && let Some(ps) = d.function_params()
                    {
                        parts.friend_params = ps.iter().filter_map(|p| p.decl).collect();
                    }
                }
                if let Some(f) = target.or(parts.friend_decl) {
                    self.push_late(LateItem::Method { f, parts });
                }
            }
            if let Some(level) = self.member_depr.take() {
                self.s.end_delayed_deprecation_to(level, None);
            }
            if !self.next_declarator(&mut tmpl_group) {
                break;
            }
            first = false;
        }
        self.s.act_on_end_group(group, &ds);
        if self.eat(Punct::Semi).is_none() {
            self.s.error(DiagId::parse_expected_semi_decl_list, self.expected_loc());
            self.skip_until(&[Punct::RBrace], true, false);
            self.eat(Punct::Semi);
        }
        if self.ext_on() {
            let group = Self::ext_group(&ds, &ext_decls);
            self.ext_finish(&group, begin);
        }
    }

    /// clang's in-class initializer classification of a member
    /// declarator `d` at `=` or `{`: (a default member initializer of a
    /// non-static data member, an initializer parsed in place). A pure
    /// specifier is stored in `d`.
    fn classify_member_init(
        &mut self,
        d: &mut Declarator,
        has_width: bool,
        is_fn: bool,
        data_member: bool,
    ) -> (bool, bool) {
        if !self.at(Punct::Equal) && !self.at(Punct::LBrace) {
            return (false, false);
        }
        if has_width && !d.has_name() {
            self.error_here(DiagId::parse_anon_bitfield_member_init);
            self.skip_until(&[Punct::Comma], true, false);
            (false, false)
        } else if is_fn {
            if let Some(z) = self.try_pure_specifier() {
                d.pure = Some(z);
                (false, false)
            } else {
                (false, true)
            }
        } else {
            d.init_style = Some(if self.at(Punct::Equal) { InitStyle::C } else { InitStyle::List });
            (data_member, !data_member)
        }
    }

    /// True at `= default`.
    pub(crate) fn at_eq_default(&self) -> bool {
        self.at(Punct::Equal) && self.kw_of(self.peek(1)) == Some(Kw::Default)
    }

    /// True at the start of a function definition after a declarator:
    /// `{`, `:`, `try`, `= default` or `= delete`.
    fn at_function_definition(&self) -> bool {
        self.at(Punct::LBrace)
            || self.at(Punct::Colon)
            || self.at_kw(Kw::Try)
            || (self.at(Punct::Equal)
                && matches!(self.kw_of(self.peek(1)), Some(Kw::Default | Kw::Delete)))
    }

    /// A member function definition in a class (clang's
    /// `ParseCXXInlineMethodDef`): declares it, then saves its body for
    /// the replay after the outermost class.
    #[allow(
        clippy::too_many_lines,
        reason = "declarator selection place and declaration locus bookkeeping around one declaration"
    )]
    fn parse_member_function_definition(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: &Declarator,
        parts: LateFnParts,
        (begin, specs_end, decl_locus): (Loc, Loc, Loc),
        ds_place: Option<kiln_sema::performer::Performer>,
    ) {
        // A friend definition: sema checks where it may be defined
        // ([class.friend]/6).
        let friend = ds.friend.is_some();
        if friend {
            self.s.act_function_def_next(true);
        }
        let decl_place = Some(
            d.id_ref
                .map(|id| kiln_sema::performer::Performer::written_type(id, d.id_ref_loc))
                .or(ds_place)
                .unwrap_or(kiln_sema::performer::Performer::unswept(
                    kiln_sema::performer::SiteKind::TypeHead,
                )),
        );
        let pushed = self.s.push_selection_place(decl_place);
        let (decl, target) = self.act_on_member(ds, base, d);
        self.s.pop_selection_place(pushed);
        if ds_place.is_some() {
            if let Some(fd) = target {
                self.s.note_decl_type_place(fd, ds_place);
            }
            if let Some(fd) = decl
                && decl != target
            {
                self.s.note_decl_type_place(fd, ds_place);
            }
        }
        self.ext_locus(decl, decl_locus);
        if target != decl {
            self.ext_locus(target, decl_locus);
        }
        if friend {
            self.s.act_function_def_next(false);
            self.check_friend_without_contracts(true, ds, &parts, target, d);
        }
        let mut parts = parts;
        // [dcl.contract.res]/2: a deduced return type is known after the
        // body.
        let late_contracts = match (target, parts.contracts.take()) {
            (Some(f), Some((t, ContractDeclKind::Definition)))
                if self.s.contract_return_undeduced(f) =>
            {
                Some(t)
            }
            (_, c) => {
                parts.contracts = c;
                None
            }
        };
        if !parts.is_empty()
            && let Some(f) = target
        {
            self.push_late(LateItem::Method { f, parts });
        }
        if self.at(Punct::Equal) {
            // clang `ParseCXXInlineMethodDef`: an in-class `= default` /
            // `= delete` definition ends at the last character of the
            // keyword (`setRangeEnd(KWEndLoc)`), where an implicit
            // assignment body is located.
            let kw = self.peek(1);
            let span = kw.span;
            let end = if span.lo.is_file() || self.kw_of(kw) == Some(Kw::Default) {
                self.s
                    .diags
                    .sm()
                    .same_entry_distance(span.lo, span.hi)
                    .and_then(|len| len.checked_sub(1))
                    .map_or(d.end, |last| span.lo.with_offset(last))
            } else {
                d.end
            };
            self.record_fn_end(target, end);
            self.parse_defaulted_or_deleted(target);
            self.ext_member_finish(decl, target, d, (begin, specs_end));
            return;
        }
        // Before the body's tokens are read: a pragma after the body
        // must not apply to it.
        if let Some(f) = target {
            self.s.act_on_function_definition_declarator(f);
        }
        let ctor = matches!(d.special, Some((SpecialName::Constructor(_), _)));
        let is_try = self.at_kw(Kw::Try);
        let (buf, ok) = self.capture_tokens(|p, out| {
            if !p.capture_function_prologue(out) {
                return false;
            }
            p.capture_until(&[Punct::RBrace], out, false, true);
            if is_try {
                while p.at_kw(Kw::Catch) {
                    p.capture_until(&[Punct::LBrace], out, false, true);
                    p.capture_until(&[Punct::RBrace], out, false, true);
                }
            }
            true
        });
        if !ok {
            self.skip_malformed_decl();
            return;
        }
        if let (Some(first), Some(last)) = (buf.toks.first(), buf.toks.last()) {
            self.ext_set_body(target, first.span, last.span);
        }
        self.ext_member_finish(decl, target, d, (begin, specs_end));
        if let Some(f) = target {
            let end = buf.toks.last().map_or(self.loc(), |t| t.span.hi);
            self.s.act_on_delayed_body(f);
            self.push_late(LateItem::Body { f, ctor, toks: buf.finish(end) });
            if let Some(toks) = late_contracts {
                self.push_late(LateItem::Contracts { f, toks });
            }
        }
        // One `;` may follow a member function definition; before C++11
        // clang's `ConsumeExtraSemi(AfterMemberFunctionDefinition)` reports
        // more on the same line, at the first.
        if let Some(at) = self.eat(Punct::Semi)
            && self.at(Punct::Semi)
            && !self.tok().flags.contains(TokFlags::START_OF_LINE)
            && self.cxx98_extra_semis()
        {
            self.s.error(DiagId::parse_ext_extra_semi_after_mem_fn_def, at);
        }
    }

    /// Declares a member declarator (or a friend function): returns the
    /// declaration and the function it declares or befriends.
    fn act_on_member(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: &Declarator,
    ) -> (Option<DeclId>, Option<DeclId>) {
        let decl = if let Some(fl) = ds.friend {
            self.trace(|_| "friend".to_owned());
            self.s.act_on_friend(ds, base, Some(d), fl)
        } else {
            self.trace(|p| format!("declarator({})", p.declarator_name(d)));
            self.s.act_on_declarator(ds, base, d)
        };
        let target = decl.and_then(|x| {
            let decls = &self.s.ast.decls;
            if decls.get(x).kind() == DeclKind::Friend {
                match decls.friend_target(x) {
                    // A friend function template's body is its pattern's.
                    FriendTarget::Decl(t) => {
                        let t = self.s.ast.template_info(t).and_then(|i| i.pattern).unwrap_or(t);
                        decls.function(t).map(|_| t)
                    }
                    FriendTarget::Type { .. } => None,
                }
            } else {
                decls.function(x).map(|_| x)
            }
        });
        if let Some(level) = self.member_depr.take() {
            // An invalid friend keeps its `Friend` node so its delayed
            // diagnostics are discarded (WP-4848).
            let owner = if decl.is_some_and(|x| self.s.is_invalid_friend_decl(x)) {
                decl
            } else {
                target.or(decl)
            };
            self.s.end_delayed_deprecation_to(level, owner);
        }
        let decl_ref = self.note_declarator_ref(decl, d);
        if ds.friend.is_some()
            && let Some(head) = decl_ref
        {
            let place = self.s.performer_from_type_head(Some(head));
            if let Some(fd) = decl {
                self.s.note_decl_type_place(fd, place);
            }
            if let Some(td) = target
                && target != decl
            {
                self.s.note_decl_type_place(td, place);
            }
        }
        self.s.claim_written_refs(self.member_ref_mark, decl);
        // Thread-safety attribute arguments saved for this declarator.
        if let Some(c) = self.late.last_mut()
            && !c.attrs.is_empty()
        {
            let d = target.or(decl);
            let attrs = mem::take(&mut c.attrs);
            c.items.extend(attrs.into_iter().map(|toks| LateItem::Attr { decl: d, toks }));
        }
        (decl, target)
    }

    /// The saved thread-safety attribute arguments of member `decl`, in
    /// the completed class (spec/ast.md §18.8): a member function's see
    /// its parameters and `this`. Their names are claimed by `decl`.
    fn replay_member_tsa_args(&mut self, decl: Option<DeclId>, toks: LateToks) {
        let mark = self.s.written_ref_mark();
        match decl.filter(|&f| self.s.ast.decls.function(f).is_some()) {
            Some(f) => {
                let n = self.s.act_on_reenter_template_scopes(f);
                self.s.act_on_start_delayed_method(f);
                let this = self.s.act_on_start_delayed_exception_spec(f);
                self.replay_tsa_args(toks);
                self.s.act_on_end_this_scope(this);
                self.s.act_on_finish_delayed_method(f);
                self.s.act_on_exit_reentered_template_scopes(n);
            }
            None => self.replay_tsa_args(toks),
        }
        self.s.claim_written_refs(mark, decl);
    }

    /// The declarator's name, for traces.
    fn declarator_name(&self, d: &Declarator) -> String {
        let sym = |s: Symbol| self.s.ast.symbols().as_str(s).to_owned();
        match (d.name, &d.special) {
            (Some((n, _)), _) => sym(n),
            (None, Some((SpecialName::Constructor(n), _))) => sym(*n),
            (None, Some((SpecialName::Destructor(n), _))) => format!("~{}", sym(*n)),
            (None, Some((SpecialName::Conversion(_), _))) => "operator <conv>".to_owned(),
            (None, Some((SpecialName::Operator(_), _))) => "operator".to_owned(),
            (None, Some((SpecialName::DeductionGuide(_), _))) => "<deduction guide>".to_owned(),
            (None, Some((SpecialName::LiteralOperator(n), _))) => {
                format!("operator\"\"{}", sym(*n))
            }
            (None, None) => "<anon>".to_owned(),
        }
    }

    /// Adds a saved complete-class context to the innermost class.
    fn push_late(&mut self, item: LateItem) {
        if let Some(c) = self.late.last_mut() {
            c.items.push(item);
        }
    }

    /// pure-specifier `= 0` before `;` or `,` ([class.mem.general];
    /// clang's `TryConsumePureSpecifier`): consumes it and returns the
    /// `0`'s location.
    fn try_pure_specifier(&mut self) -> Option<Loc> {
        if !self.at(Punct::Equal) {
            return None;
        }
        let zero = self.peek(1);
        if zero.kind != TokKind::PpNumber
            || self.spelling_of(&zero) != "0"
            || !matches!(Self::punct_of(self.peek(2)), Some(Punct::Semi | Punct::Comma))
        {
            return None;
        }
        self.bump();
        self.bump();
        Some(zero.span.lo)
    }

    /// virt-specifier-seq ([class.mem.general]; clang's
    /// `ParseOptionalCXX11VirtSpecifierSeq`).
    fn parse_virt_specifiers(&mut self, d: &mut Declarator, is_friend: bool) {
        loop {
            let t = self.tok();
            let (is_final, sp) = if self.is_final_tok(t) {
                (true, "final")
            } else if self.is_override_tok(t) {
                (false, "override")
            } else {
                return;
            };
            let loc = self.bump().span.lo;
            if is_friend {
                let diag = self.s.diag(DiagId::parse_friend_decl_spec, loc).arg(sp);
                self.emit(diag);
                continue;
            }
            let slot = if is_final { &mut d.virt_final } else { &mut d.virt_override };
            if slot.is_some() {
                let diag = self.s.diag(DiagId::parse_duplicate_virt_specifier, loc).arg(sp);
                self.emit(diag);
            } else {
                *slot = Some(loc);
            }
        }
    }

    /// True if a declarator naming a constructor, destructor, conversion
    /// function or operator starts here, so that a decl-specifier-seq may
    /// be empty ([class.ctor.general]/1, [class.dtor]/1, [class.conv.fct];
    /// clang's `isConstructorDeclarator` and friends). Unqualified
    /// constructors only in the class's own member-specification.
    ///
    /// `friend` is whether the decl-specifiers hold `friend`: an
    /// unqualified constructor name is then never followed by a type
    /// that is a dependent name without `typename` (clang's
    /// `isConstructorDeclarator`, `ImplicitTypenameContext::No`), so
    /// `friend C(T::fn)();` declares the friend function `T::fn`.
    ///
    /// CWG2237: in its own class the constructor name may be written as
    /// a simple-template-id (`X<T>(...)`); valid before C++20, a warning
    /// from C++20 ([`Parser::parse_cdtor_template_id`]).
    pub(crate) fn at_special_declarator(&mut self, ctx: DeclaratorContext, friend: bool) -> bool {
        if !matches!(ctx, DeclaratorContext::File | DeclaratorContext::Member) {
            return false;
        }
        let (i, last) = self.scan_qualifier();
        let t = self.tok_at(i);
        if Self::punct_of(t) == Some(Punct::Tilde) || self.kw_of(t) == Some(Kw::Operator) {
            return true;
        }
        let Some(n) = self.ident_of(t) else {
            return false;
        };
        let mut lp = i + 1;
        if Self::punct_of(self.tok_at(lp)) == Some(Punct::Less) {
            if last.is_some() || i != self.pos() || !self.names_own_class(n, ctx) {
                return false;
            }
            match self.skip_template_args(lp) {
                Some((close, false)) => lp = close + 1,
                _ => return false,
            }
        }
        if Self::punct_of(self.tok_at(lp)) != Some(Punct::LParen) {
            return false;
        }
        if lp != i + 1 {
            return self.ctor_params_follow_in(lp, true, None, friend);
        }
        if i == self.pos() && self.deduction_guide_at(i).is_some() {
            return true;
        }
        // The class the qualifier names, whose scope the parameter list
        // is in (`X::Y::Y(`: the context `Y` is named in).
        let qual = match last {
            Some(_) => self.scan_name_qual_at(self.pos()).and_then(|(_, _, _, _, q)| q),
            None => None,
        };
        if !self.qualified_ctor_name(n, last, qual, ctx) {
            return false;
        }
        self.ctor_params_follow_in(i + 1, last.is_none(), qual, friend && last.is_none())
    }

    /// Whether `n` names the class being defined in context `ctx`, as an
    /// unqualified constructor name ([class.ctor.general]/1).
    fn names_own_class(&self, n: Symbol, ctx: DeclaratorContext) -> bool {
        ctx == DeclaratorContext::Member && self.current_class_name() == Some(n)
    }

    /// [`Parser::ctor_params_follow`] with the scope of the declarator-id's
    /// qualifier `qual` entered, as clang's `isConstructorDeclarator`
    /// does: after a qualified declarator-id the parameter-declaration-
    /// clause is in the scope of the qualifier's class
    /// ([basic.scope.class]/1, [basic.lookup.unqual]/3), so in
    /// `O::I::R::R(I::R &&)` the name `I` is found through the enclosing
    /// classes of `R`. Without it the lookahead found no `I` at namespace
    /// scope and took the constructor for a type (WP-1455). A qualifier
    /// the lookahead cannot resolve to its class (`X<T>::I::R::R(`, past
    /// a dependent component: the walk stops at the class template) is a
    /// scope it cannot look into, so a name after `(` that it cannot
    /// classify there is taken for a type, as after a dependent
    /// qualifier.
    pub(crate) fn ctor_params_follow_in(
        &mut self,
        lp: usize,
        unqualified: bool,
        qual: Option<DeclId>,
        friend: bool,
    ) -> bool {
        let opaque = !unqualified
            && !qual.is_some_and(|q| {
                matches!(self.s.ast.decls.get(q).kind(), DeclKind::CXXRecord | DeclKind::Namespace)
            });
        let entered = qual.map_or(0, |q| self.s.act_on_enter_declarator_scope(q));
        let r = self.ctor_params_follow(lp, unqualified, opaque, friend);
        self.s.act_on_exit_declarator_scope(entered);
        r
    }

    /// clang's `isConstructorDeclarator` after the constructor name: the
    /// `(` at token `lp` opens a constructor's parameter-declaration-clause
    /// ([class.ctor.general]/1) rather than a parenthesized declarator
    /// whose declarator-id follows the class name used as a
    /// decl-specifier ([dcl.ambig.res]/1, [dcl.decl.general]/4). A
    /// constructor when what follows is `)`, `...)`, an attribute, a
    /// decl-specifier (a keyword or a type name; `this` before one), or a
    /// name that is not a type followed by anything but `(`, `[`, `::` or
    /// `)`; after `X)` only a `:` or `try` (or, `unqualified`, a `;` or
    /// `{`: a member of its own class type is ill-formed) says
    /// constructor. So `S (::g)(int)`, `S (N::g)(int)`,
    /// `S (::operator""_s)(...)`, `S (*p)(int)`, `S (&r)`,
    /// `S (S::*pm)(int)`, `S (f)(int)` and `S ((int))` are declarators,
    /// and `S (X);` with `X` not a type is a constructor whose parameter
    /// type is unknown (clang 19).
    pub(crate) fn ctor_params_follow(
        &self,
        lp: usize,
        unqualified: bool,
        opaque: bool,
        friend: bool,
    ) -> bool {
        let j = lp + 1;
        let t = self.tok_at(j);
        match Self::punct_of(t) {
            // `()`, or a splice-type-specifier: the
            // parameter-declaration-clause is a type-only context
            // ([dcl.type.splice], [temp.res.general]/4.3.2), and a splice
            // is never a declarator-id.
            Some(Punct::RParen | Punct::SpliceOpen) => return true,
            Some(Punct::Ellipsis) => {
                return Self::punct_of(self.tok_at(j + 1)) == Some(Punct::RParen);
            }
            Some(Punct::LSquare) if Self::punct_of(self.tok_at(j + 1)) == Some(Punct::LSquare) => {
                return true;
            }
            _ => {}
        }
        if self.kw_of(t) == Some(Kw::This) {
            return self.ctor_decl_specifier_at(j + 1);
        }
        if self.ctor_decl_specifier_at(j) {
            return true;
        }
        if self.ident_of(t).is_none() && Self::punct_of(t) != Some(Punct::ColonColon) {
            return false;
        }
        // `X` or `N::X`, not a type: a parenthesized declarator-id, or a
        // constructor parameter of an unknown type.
        let Some((end, class, _)) = self.scan_name(j) else { return opaque };
        // A name after a dependent qualifier is a type here (clang's
        // `ImplicitTypenameContext::Yes`, [temp.res.general]/4.3.2:
        // `C<T>::C(T::type) {}`); not after an unqualified friend's
        // name (`friend C(T::fn)();`).
        if matches!(class, NameClass::Dependent) && !friend {
            return true;
        }
        // A name the lookahead finds nowhere after a qualifier whose class
        // it could not enter (`X<C, T>::X(bar) {}`, `bar` a member typedef
        // of the class template's pattern; the qualifier is still the
        // template here) is a member type it cannot see.
        if opaque && matches!(class, NameClass::Undeclared) {
            return true;
        }
        if self.ident_of(self.tok_at(end - 1)).is_none() {
            return false;
        }
        match Self::punct_of(self.tok_at(end)) {
            Some(Punct::LParen | Punct::LSquare | Punct::ColonColon) => false,
            Some(Punct::RParen) => {
                let mut k = end + 1;
                while Self::punct_of(self.tok_at(k)) == Some(Punct::LSquare)
                    && Self::punct_of(self.tok_at(k + 1)) == Some(Punct::LSquare)
                {
                    let Some(next) = self.skip_balanced(k) else { break };
                    k = next;
                }
                let t = self.tok_at(k);
                match Self::punct_of(t) {
                    Some(Punct::Colon) => true,
                    Some(Punct::Semi | Punct::LBrace) => unqualified,
                    _ => self.kw_of(t) == Some(Kw::Try),
                }
            }
            _ => true,
        }
    }

    /// clang's `isDeclarationSpecifier` at token `i`, for
    /// [`Parser::ctor_params_follow`]: a decl-specifier keyword, a type
    /// trait transform, a (possibly qualified) type name or a
    /// type-constraint before `auto`.
    fn ctor_decl_specifier_at(&self, i: usize) -> bool {
        let t = self.tok_at(i);
        match self.kw_of(t) {
            Some(k) => crate::decl::is_decl_specifier_kw(k),
            None if self.transform_at(i).is_some() => true,
            None if self.ident_of(t).is_some() || Self::punct_of(t) == Some(Punct::ColonColon) => {
                // A type-constraint before `auto` or `decltype(auto)`
                // ([dcl.spec.auto.general]/1: `subrange(N::C<T> auto i)`).
                self.names_type_at(i)
                    || matches!(self.scan_name(i), Some((end, NameClass::Concept(_), _))
                        if matches!(self.kw_of(self.tok_at(end)), Some(Kw::Auto | Kw::Decltype)))
            }
            None => false,
        }
    }

    /// The class template whose deduction-guide ([temp.deduct.guide])
    /// starts at token `i`: an unqualified template-name of a class
    /// template, a parenthesized parameter list, then `->` (clang's
    /// `isDeductionGuideName` plus its declarator check). The
    /// injected-class-name in its own class is a constructor instead.
    pub(crate) fn deduction_guide_at(&self, i: usize) -> Option<DeclId> {
        let n = self.ident_of(self.tok_at(i))?;
        if Self::punct_of(self.tok_at(i + 1)) != Some(Punct::LParen) {
            return None;
        }
        let NameClass::TypeTemplate(t) = self.s.classify_name(n, None) else { return None };
        if self.s.ast.decls.get(t).kind() != DeclKind::ClassTemplate
            || self.s.names_injected_class(t)
        {
            return None;
        }
        let close = self.skip_balanced(i + 1)?;
        (Self::punct_of(self.tok_at(close)) == Some(Punct::Arrow)).then_some(t)
    }

    // -- special declarator-ids ----------------------------------------------------------

    /// Scans the nested-name-specifier starting here, of identifiers and
    /// simple template-ids (`::A::B<int>::`, including optional `template`
    /// after `::`): the index of the token after it and its last name (`B`),
    /// so that `C<T>::C(`, `C<T>::~C(`, and `A<T>::template B<U>::B(` are
    /// recognised as constructor, destructor, and conversion-function
    /// declarators ([class.qual]/2, [temp.names]/5).
    fn scan_qualifier(&self) -> (usize, Option<Symbol>) {
        let mut i = self.pos();
        let mut after_cc = false;
        if Self::punct_of(self.tok_at(i)) == Some(Punct::ColonColon) {
            i += 1;
            after_cc = true;
        }
        let mut last = None;
        loop {
            let j = if after_cc && self.kw_of(self.tok_at(i)) == Some(Kw::Template) {
                i + 1
            } else {
                i
            };
            let Some(n) = self.ident_of(self.tok_at(j)) else {
                break;
            };
            match Self::punct_of(self.tok_at(j + 1)) {
                Some(Punct::ColonColon) => i = j + 2,
                Some(Punct::Less) => match self.skip_template_args(j + 1) {
                    Some((close, false))
                        if Self::punct_of(self.tok_at(close + 1)) == Some(Punct::ColonColon) =>
                    {
                        i = close + 2;
                    }
                    _ => break,
                },
                _ => break,
            }
            last = Some(n);
            after_cc = true;
        }
        (i, last)
    }

    /// The last name in the nested-name-specifier starting here (`B` in
    /// `A::B::f`), for recognising `C::C` ([class.ctor.general]/1).
    pub(crate) fn last_qualifier_name(&self) -> Option<Symbol> {
        self.scan_qualifier().1
    }

    /// True if identifier `n`, which is at the current token, names a
    /// constructor: `C::C(` after a qualifier ending in `C`, or `C(` in
    /// the member-specification of class `C`, when a parameter list
    /// follows ([`Parser::ctor_params_follow`]).
    pub(crate) fn names_constructor(
        &mut self,
        n: Symbol,
        last_qual: Option<Symbol>,
        qual: Option<DeclId>,
        ctx: DeclaratorContext,
    ) -> bool {
        if Self::punct_of(self.peek(1)) != Some(Punct::LParen) {
            return false;
        }
        self.qualified_ctor_name(n, last_qual, qual, ctx)
            && self.ctor_params_follow_in(self.pos() + 1, last_qual.is_none(), qual, false)
    }

    /// Whether `n` after the qualifier whose last name is `last` and
    /// whose resolved scope is `qual` (none when unqualified) is a
    /// constructor name ([class.qual]/2, clang `isCurrentClassName`):
    /// after a qualifier naming class `C`, `C`'s own name, also when a
    /// typedef names the class (`T0::S0` for `typedef struct S0 T0`);
    /// after one naming a namespace or an enumeration never (`void
    /// N::N();` in namespace `N` declares a function `N`). A qualifier
    /// the lookahead does not resolve to its class (past a dependent
    /// component) is compared as written.
    fn qualified_ctor_name(
        &self,
        n: Symbol,
        last: Option<Symbol>,
        qual: Option<DeclId>,
        ctx: DeclaratorContext,
    ) -> bool {
        let Some(last) = last else {
            return self.names_own_class(n, ctx);
        };
        let Some(q) = qual else {
            return last == n;
        };
        let decl = self.s.ast.decls.get(q);
        let ast = &self.s.ast;
        match decl.kind() {
            DeclKind::Namespace
            | DeclKind::Enum
            | DeclKind::TranslationUnit
            | DeclKind::TemplateTypeParm => false,
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization => {
                last == n || decl.name().as_ident() == Some(n)
            }
            // A typedef names its class's constructor by the class's own
            // name; one naming no class here (a dependent type: `T::T`
            // through `using X = T`) has no constructor to name.
            DeclKind::Typedef | DeclKind::TypeAlias => decl
                .ty()
                .and_then(|t| ast.types.as_record(t))
                .is_some_and(|r| ast.decls.get(r).name().as_ident() == Some(n)),
            _ => last == n,
        }
    }

    /// CWG2237: the unqualified constructor name `n<args>` at `n` in its
    /// own class's member-specification, when a constructor's
    /// parameter-declaration-clause follows the template-id
    /// ([class.ctor.general]/1). A friend declaration never declares one
    /// unqualified.
    pub(crate) fn names_constructor_template_id(
        &mut self,
        n: Symbol,
        ctx: DeclaratorContext,
        friend: bool,
    ) -> bool {
        if friend || !self.peek_is(1, Punct::Less) || !self.names_own_class(n, ctx) {
            return false;
        }
        let lp = match self.skip_template_args(self.pos() + 1) {
            Some((close, false)) => close + 1,
            _ => return false,
        };
        Self::punct_of(self.tok_at(lp)) == Some(Punct::LParen)
            && self.ctor_params_follow_in(lp, true, None, false)
    }

    /// The template-arguments after a constructor or destructor name
    /// `n` written as a simple-template-id, at the `<` (`X<T>()`,
    /// `~X<T>()`, `X<T>::~X<T>()`; CWG2237, [class.ctor.general]/1,
    /// [class.dtor]/1): the template-id must name `class` (the class
    /// being declared, or the qualifier's class), else "expected the
    /// class name after '~' to name the enclosing class" and false. From
    /// C++20 the template-id is no longer allowed there: GCC's warning
    /// `-Wtemplate-id-cdtor` ([`DiagId::ext_template_id_cdtor`], an
    /// error under `-pedantic-errors`; clang 19 and 22 accept it
    /// silently, spec/diag.md D18).
    pub(crate) fn parse_cdtor_template_id(
        &mut self,
        n: Symbol,
        nl: Loc,
        class: Option<DeclId>,
        dtor: Option<Loc>,
    ) -> bool {
        let at = dtor.unwrap_or(nl);
        let named = self.s.classify_name(n, None);
        // `~X<T>()` in `Z`: the name itself is not the class's, which the
        // destructor's name check reports ([class.dtor]/1).
        let other_name = dtor.is_some()
            && match (&named, class) {
                (NameClass::TypeTemplate(t), Some(c)) => {
                    self.s.injected_template_of(c).map(|x| self.s.ast.first(x))
                        != Some(self.s.ast.first(*t))
                }
                _ => false,
            };
        let tid_cap = self.s.capture_template_id_from_class(named, None, None);
        let (res, _, angles) = self.parse_template_id_rest_with_angles(named, n, nl);
        if let Some(angles) = angles {
            let _ = self.record_template_id(
                tid_cap,
                Some(DeclName::ident(n)),
                self.token_span_at(nl),
                angles,
                kiln_ast::written_refs::TemplateIdContext::Declarator,
                false,
                false,
            );
        }
        let ty = match res {
            Ok(kiln_sema::templ::actions::TemplateIdRef::Type(t)) => Some(t),
            _ => None,
        };
        let Some(ty) = ty else { return false };
        if other_name {
            return true;
        }
        // The class itself, or a partial specialization's own
        // injected-class-name type (`P<T*>(int);` in `P<T*>`).
        let is_class = class.is_some_and(|c| {
            self.s.is_class_type_of(ty, c)
                || self.s.injected_tag_type(c).is_some_and(|it| {
                    let types = &self.s.ast.types;
                    types.canonical(it).ty() == types.canonical(ty).ty()
                })
        });
        if !is_class {
            // `~Y<int>()` / `X<int>()` in `X<T>`: not the class itself
            // (GCC rejects both; clang accepts the constructor form).
            let id = if dtor.is_some() {
                DiagId::sema_dtor_class_name
            } else {
                DiagId::parse_expected_unqualified_id
            };
            self.s.error(id, at);
            return false;
        }
        if self.std >= kiln_lex::Std::Cxx20 {
            let which = u8::from(dtor.is_some()).to_string();
            let d = self.s.diag(DiagId::ext_template_id_cdtor, at).arg(which);
            self.s.emit(d);
        }
        true
    }

    /// A destructor or operator-function-id / conversion-function-id
    /// declarator-id ([class.dtor]/1, [over.oper.general]/1,
    /// [class.conv.fct]/1), at `~` or `operator`. Sets `d.special`.
    /// CWG2521 ([over.literal]/1, [depr.lit]): the suffix identifier of
    /// `operator "" _x`, preceded by whitespace, is deprecated; clang 22
    /// warns by default (`-fclang-compat=22` only).
    fn warn_spaced_literal_suffix(&mut self) {
        let t = self.tok();
        if self.s.clang_compat >= 22
            && (t.has(TokFlags::LEADING_SPACE) || t.has(TokFlags::START_OF_LINE))
        {
            let name = self.spelling_of(&t);
            let m = self.s.diag(DiagId::sema_deprecated_literal_operator_id, t.span.lo).arg(name);
            self.s.emit(m);
        }
    }

    /// At `~` of a destructor declarator-id: `~X`, `~X<T>` (CWG2237).
    fn parse_destructor_declarator_id(&mut self, d: &mut Declarator, loc: Loc) {
        self.bump();
        let Some(n) = self.ident() else {
            self.error_here(DiagId::parse_destructor_tilde_identifier);
            d.invalid = true;
            return;
        };
        let nl = self.bump().span.lo;
        d.special = Some((SpecialName::Destructor(n), loc));
        d.dtor_name = nl;
        if self.at(Punct::Less) {
            // `~X<T>()`, `X<T>::~X<T>()` (CWG2237).
            let class = d.qualifier.or_else(|| {
                (d.ctx == DeclaratorContext::Member).then(|| self.current_class_record()).flatten()
            });
            if !self.parse_cdtor_template_id(n, nl, class, Some(loc)) {
                d.invalid = true;
            }
        }
    }

    /// Special declarator-id in a declaration ([class.dtor]/1,
    /// [over.oper.general]/1, [class.conv.fct]/1), plus any trailing
    /// `<template-argument-list>` of an operator or literal-operator
    /// template-id ([temp.expl.spec], [temp.explicit], [temp.friend]/1.3).
    pub(crate) fn parse_declarator_special_id(&mut self, d: &mut Declarator) {
        self.parse_special_declarator_id(d);
        match d.special {
            Some((SpecialName::Operator(op), loc)) => {
                self.parse_operator_spec_args(d, DeclName::operator(op), loc);
            }
            Some((SpecialName::LiteralOperator(n), loc)) => {
                self.parse_operator_spec_args(d, DeclName::literal_operator(n), loc);
            }
            _ => {}
        }
    }

    pub(crate) fn parse_special_declarator_id(&mut self, d: &mut Declarator) {
        let loc = self.loc();
        if self.at(Punct::Tilde) {
            self.parse_destructor_declarator_id(d, loc);
            return;
        }
        self.bump();
        if let Some(op) = self.parse_operator_symbol() {
            d.special = Some((SpecialName::Operator(op), loc));
            return;
        }
        if matches!(self.tok().kind, TokKind::StringLit(_) | TokKind::RawStringLit(_)) {
            self.parse_literal_operator_declarator_id(d, loc);
            return;
        }
        // conversion-type-id: type-specifier-seq conversion-declarator(opt).
        let conv_lo = self.s.written_ref_len();
        let ds = self.parse_decl_specifiers(DeclaratorContext::TypeName);
        if !ds.has_type_specifier() {
            self.error_here(DiagId::parse_expected_type);
            d.invalid = true;
            return;
        }
        let mut cd = Declarator::new(DeclaratorContext::TypeName, self.loc());
        cd.site = DeclSite::ConversionId;
        self.parse_conversion_declarator(&mut cd);
        if self.s.ast.written_refs.subst_keys_on() {
            d.conversion_type_refs = Some((conv_lo, self.s.written_ref_len()));
        }
        let base = self.s.type_from_declspec(&ds);
        let ty = self.s.type_for_declarator_at(base, ds.type_loc.unwrap_or(ds.loc), &cd);
        // A rejected placeholder (`operator auto()` before C++14) makes
        // the conversion function invalid, as clang's `setInvalidType`.
        if ds.invalid || cd.invalid || (ds.base.is_placeholder() && ty == QualType::ERROR) {
            d.invalid = true;
        }
        d.special = Some((SpecialName::Conversion(ty), loc));
        d.conv_type_loc = conv_type_loc(&ds);
    }

    /// Optional `<template-argument-list>` after an operator-function-id or
    /// literal-operator-id in a declarator ([temp.expl.spec], [temp.explicit],
    /// [temp.friend]/1.3, WP-4876).
    #[allow(
        clippy::too_many_lines,
        reason = "handles friend, explicit-specialization, and instantiation operator template-ids"
    )]
    fn parse_operator_spec_args(&mut self, d: &mut Declarator, name: DeclName, loc: Loc) {
        if !self.at(Punct::Less) {
            return;
        }
        // Measured before the template arguments, which may push the
        // name out of the parser's recent-token window (WP-4973).
        let op_at = self.measure_declarator_op_name(loc);
        if d.friend && !self.s.has_pending_head() {
            // `friend bool operator==<>(const X&, const X&);` ([temp.friend]/1.3).
            let t = self.s.friend_spec_template(name, d.qualifier);
            let tid_cap = match t {
                Some(tmpl) => self.s.capture_template_id_from_decl(tmpl, d.qualifier, None),
                None => self.s.capture_template_id_operator(name, d.qualifier, None),
            };
            let arg_lo = self.s.written_ref_len();
            let Some((args, l, r)) = self.parse_template_arg_list() else {
                d.invalid = true;
                return;
            };
            let tid = self.record_template_id(
                tid_cap,
                Some(name),
                op_at.map_or_else(|| Span::new(loc, loc), |m| m.written),
                (l, r),
                kiln_ast::written_refs::TemplateIdContext::Declarator,
                d.qualifier.is_some(),
                true,
            );
            d.direct_init = false;
            let arg_hi = self.s.written_ref_len();
            if let Some(t) = t {
                if let Some(op_at) = op_at {
                    d.id_ref = self.s.note_written_decl_name_at(
                        op_at,
                        Some(t),
                        RefRole::Elaborated,
                        d.id_link,
                        false,
                    );
                    // The head is the `operator` token, where the row starts.
                    d.id_ref_loc = op_at.written.lo;
                    d.id_recorded = true;
                    if let Some(id) = d.id_ref {
                        self.s.link_template_id_entry(tid, id);
                        self.s.ast.written_refs.set_args(id, l, r);
                    }
                }
                d.spec_langle = l;
                d.spec_id = self.s.act_on_specialization_declarator_id(t, &args, loc, r);
                if let Some(sid) = d.spec_id.as_mut() {
                    sid.arg_refs = (arg_lo, arg_hi);
                } else {
                    d.dropped = true;
                }
            } else {
                self.s.act_on_friend_spec_without_template(name, d.qualifier, loc);
                d.dropped = true;
            }
            return;
        }
        let has_explicit = self.s.has_explicit_spec_head() || self.s.has_explicit_inst_head();
        let has_head = self.s.has_pending_head() || has_explicit;
        if let Some(t) = self.s.decl_name_function_template(name, d.qualifier) {
            // `template<> R operator delete<Tag>(...)`,
            // `template R operator delete<Tag>(...);`, partial specialization
            // (`has_pending_head()`), or missing `template<>` header (`!has_head`,
            // diagnosed in sema as `template specialization requires 'template<>'`
            // for functions or `'operator ...' cannot be the name of a variable`
            // for non-functions).
            let tid_cap = self.s.capture_template_id_from_decl(t, d.qualifier, None);
            let arg_lo = self.s.written_ref_len();
            let Some((args, l, r)) = self.parse_template_arg_list() else {
                d.invalid = true;
                return;
            };
            let tid = self.record_template_id(
                tid_cap,
                Some(name),
                op_at.map_or_else(|| Span::new(loc, loc), |m| m.written),
                (l, r),
                kiln_ast::written_refs::TemplateIdContext::Declarator,
                d.qualifier.is_some(),
                true,
            );
            d.direct_init = false;
            let arg_hi = self.s.written_ref_len();
            if has_head && let Some(op_at) = op_at {
                d.id_ref = self.s.note_written_decl_name_at(
                    op_at,
                    Some(t),
                    RefRole::SpecTarget,
                    d.id_link,
                    false,
                );
                if let Some(id) = d.id_ref {
                    self.s.link_template_id_entry(tid, id);
                }
                // The head is the `operator` token, where the row starts.
                d.id_ref_loc = op_at.written.lo;
                d.id_recorded = true;
            }
            d.spec_langle = l;
            d.spec_id = self.s.act_on_specialization_declarator_id(t, &args, loc, r);
            if let Some(sid) = d.spec_id.as_mut() {
                sid.arg_refs = (arg_lo, arg_hi);
            } else {
                d.dropped = true;
            }
        } else if self.s.has_pending_head() && d.qualifier.is_none() {
            // `template<class T> [friend] R operator==<>(...)` with no prior
            // operator template in scope: an operator cannot be a variable
            // template, so a template head with template-args is a function
            // template partial specialization ([temp.spec.partial.general]/1).
            if self.parse_template_arg_list().is_none() {
                d.invalid = true;
                return;
            }
            d.direct_init = false;
            self.s.error(DiagId::sema_function_partial_spec, loc);
            d.dropped = true;
        } else if has_explicit {
            // `template<> R operator delete<Tag>(...)` / `template R operator
            // new<Tag>(...)` with no matching template in scope: consume the
            // template-argument-list so sema diagnoses the missing template
            // rather than treating the operator name as a variable.
            if self.parse_template_arg_list().is_none() {
                d.invalid = true;
                return;
            }
            d.direct_init = false;
        }
    }

    /// `literal-operator-id` ([over.literal]/1): `operator "" X` or
    /// `operator ""X` (clang `ParseUnqualifiedIdOperator`). Adjacent string
    /// literals concatenate ([lex.string]/7).
    fn parse_literal_operator_declarator_id(&mut self, d: &mut Declarator, loc: Loc) {
        let first = self.loc();
        let mut empty = true;
        let mut ud = None;
        while self.at_string() {
            let t = self.bump();
            let sp = self.spelling_of(&t);
            let lit = kiln_lex::literal::decode_string(&sp, self.lit_opts);
            empty &= lit.units.is_empty();
            if (lit.encoding != kiln_lex::Encoding::Ordinary || lit.raw) && !d.invalid {
                self.s.error(DiagId::parse_literal_operator_string_prefix, t.span.lo);
                d.invalid = true;
            }
            if let Some(u) = lit.ud_suffix {
                ud.get_or_insert_with(|| self.s.intern(&kiln_lex::literal::ud_suffix_name(u)));
            }
        }
        if !empty && !d.invalid {
            self.s.error(DiagId::parse_literal_operator_string_not_empty, first);
            d.invalid = true;
        }
        let suffix = if ud.is_some() {
            ud
        } else if let Some(n) = self.ident() {
            self.warn_spaced_literal_suffix();
            self.bump();
            Some(n)
        } else {
            let m = self.s.diag(DiagId::parse_expected, self.expected_loc()).arg("identifier");
            self.s.emit(m);
            None
        };
        match suffix {
            Some(n) if !d.invalid => {
                // [over.literal]/2: a literal operator is a namespace member,
                // so a class, enumeration, or dependent qualifier never names
                // one.
                if let (Some(q), Some(nns)) = (d.qualifier, d.qualifier_nns)
                    && self.s.diagnose_literal_operator_non_namespace_qualifier(q, nns, loc)
                {
                    if self.at(Punct::Less)
                        && d.ctx != DeclaratorContext::TypeName
                        && let Some((close, split)) = self.skip_template_args(self.pos())
                    {
                        while self.pos() < close {
                            self.bump();
                        }
                        if split {
                            let _ = self.split_greater();
                        } else {
                            self.bump();
                        }
                    }
                    d.invalid = true;
                    d.dropped = true;
                    d.qualifier = None;
                    d.qualifier_nns = None;
                    self.s.discard_spec_headers();
                    return;
                }
                d.special = Some((SpecialName::LiteralOperator(n), loc));
                if self.at(Punct::Less) && d.ctx != DeclaratorContext::TypeName {
                    self.parse_literal_operator_template_id(d, n, loc);
                }
            }
            _ => d.invalid = true,
        }
    }

    /// The operator-function-id or literal-operator-id from `operator` at
    /// `loc` to the last token consumed, measured for its
    /// written-reference entry while the parser's recent-token window
    /// holds all of it (spec/ast.md §18.2.1, WP-4973); `None` when not
    /// recording.
    fn measure_declarator_op_name(&self, loc: Loc) -> Option<MeasuredName> {
        let span = Span::new(loc, self.prev_end());
        self.s.records_written_refs().then(|| self.s.measure_written_name(span))
    }

    /// Template arguments following a `literal-operator-id` in a declarator
    /// (`operator""_x<'1'>()`, [temp.expl.spec], [temp.explicit],
    /// [temp.friend]/1.3, [over.literal]).
    #[allow(
        clippy::too_many_lines,
        reason = "handles friend, explicit-specialization, and instantiation literal-operator template-ids"
    )]
    fn parse_literal_operator_template_id(&mut self, d: &mut Declarator, suffix: Symbol, loc: Loc) {
        // Measured before the template arguments (WP-4973).
        let op_at = self.measure_declarator_op_name(loc);
        if d.friend && !self.s.has_pending_head() {
            let dn = DeclName::literal_operator(suffix);
            let tmpl = self.s.friend_spec_template(dn, d.qualifier);
            let tid_cap = match tmpl {
                Some(t) => self.s.capture_template_id_from_decl(t, d.qualifier, None),
                None => self.s.capture_template_id_operator(dn, d.qualifier, None),
            };
            let arg_lo = self.s.written_ref_len();
            let Some((args, langle, rangle)) = self.parse_template_arg_list() else {
                d.invalid = true;
                return;
            };
            let tid = self.record_template_id(
                tid_cap,
                Some(dn),
                op_at.map_or_else(|| Span::new(loc, loc), |m| m.written),
                (langle, rangle),
                kiln_ast::written_refs::TemplateIdContext::Declarator,
                d.qualifier.is_some(),
                true,
            );
            d.direct_init = false;
            let arg_hi = self.s.written_ref_len();
            if let Some(tmpl) = tmpl {
                if let Some(op_at) = op_at {
                    d.id_ref = self.s.note_written_decl_name_at(
                        op_at,
                        Some(tmpl),
                        RefRole::Elaborated,
                        d.id_link,
                        false,
                    );
                    // The head is the `operator` token, where the row starts.
                    d.id_ref_loc = op_at.written.lo;
                    d.id_recorded = true;
                    if let Some(id) = d.id_ref {
                        self.s.link_template_id_entry(tid, id);
                        self.s.ast.written_refs.set_args(id, langle, rangle);
                    }
                }
                d.spec_langle = langle;
                d.spec_id = self.s.act_on_specialization_declarator_id(tmpl, &args, loc, rangle);
                if let Some(sid) = d.spec_id.as_mut() {
                    sid.arg_refs = (arg_lo, arg_hi);
                } else {
                    d.dropped = true;
                }
            } else {
                self.s.discard_template_arg_list(&args);
                let dn = DeclName::literal_operator(suffix);
                self.s.act_on_friend_spec_without_template(dn, d.qualifier, loc);
                d.dropped = true;
            }
            return;
        }
        let has_pending = self.s.has_pending_head();
        let has_head =
            has_pending || self.s.has_explicit_spec_head() || self.s.has_explicit_inst_head();
        let dn = DeclName::literal_operator(suffix);
        let tid_cap = self.s.capture_template_id_operator(dn, d.qualifier, None);
        let arg_lo = self.s.written_ref_len();
        let Some((args, langle, rangle)) = self.parse_template_arg_list() else {
            d.invalid = true;
            return;
        };
        let tid = self.record_template_id(
            tid_cap,
            Some(dn),
            op_at.map_or_else(|| Span::new(loc, loc), |m| m.written),
            (langle, rangle),
            kiln_ast::written_refs::TemplateIdContext::Declarator,
            d.qualifier.is_some(),
            true,
        );
        d.direct_init = false;
        let arg_hi = self.s.written_ref_len();
        if has_pending {
            // Defer partial-specialization vs non-function diagnosis to sema
            // once the full declarator type is known (`[over.literal]`,
            // `[dcl.meaning]`).
            self.s.discard_template_arg_list(&args);
            d.spec_langle = langle;
            return;
        }
        if let Some(tmpl) = self.s.literal_operator_function_template(suffix, d.qualifier) {
            if !has_head {
                d.missing_spec_header = true;
            } else if let Some(op_at) = op_at {
                d.id_ref = self.s.note_written_decl_name_at(
                    op_at,
                    Some(tmpl),
                    RefRole::SpecTarget,
                    d.id_link,
                    false,
                );
                if let Some(id) = d.id_ref {
                    self.s.link_template_id_entry(tid, id);
                }
                // The head is the `operator` token, where the row starts.
                d.id_ref_loc = op_at.written.lo;
                d.id_recorded = true;
            }
            d.spec_langle = langle;
            d.spec_id = self.s.act_on_specialization_declarator_id(tmpl, &args, loc, rangle);
            if let Some(sid) = d.spec_id.as_mut() {
                sid.arg_refs = (arg_lo, arg_hi);
            } else {
                d.dropped = true;
            }
        } else {
            self.s.discard_template_arg_list(&args);
            if !has_head {
                d.missing_spec_header = true;
            }
        }
    }

    /// conversion-declarator ([class.conv.fct]/1): ptr-operators only,
    /// taken greedily.
    fn parse_conversion_declarator(&mut self, d: &mut Declarator) {
        let loc = self.loc();
        if let Some(star) = self.at_member_pointer() {
            self.parse_member_pointer(d, star, Self::parse_conversion_declarator);
            return;
        }
        match Self::punct_of(self.tok()) {
            Some(Punct::Star) => {
                self.bump();
                let (quals, nulls) = self.parse_ptr_quals();
                let space = self.take_chunk_space();
                self.parse_conversion_declarator(d);
                d.push_chunk(Chunk::Pointer { quals, loc, space }, nulls);
            }
            Some(Punct::Amp) => {
                self.bump();
                self.parse_conversion_declarator(d);
                d.chunks.push(Chunk::LRef { loc });
            }
            Some(Punct::AmpAmp) => {
                self.bump();
                self.parse_conversion_declarator(d);
                d.chunks.push(Chunk::RRef { loc });
            }
            _ => {}
        }
    }

    /// Single-token punctuators valid as an operator-function-id symbol
    /// ([over.oper.general]/1), excluding two-token `()` and `[]`.
    const fn single_token_operator(p: Punct) -> Option<OverloadedOperator> {
        use OverloadedOperator as O;
        Some(match p {
            Punct::Plus => O::Plus,
            Punct::Minus => O::Minus,
            Punct::Star => O::Star,
            Punct::Slash => O::Slash,
            Punct::Percent => O::Percent,
            Punct::Caret => O::Caret,
            Punct::Amp => O::Amp,
            Punct::Pipe => O::Pipe,
            Punct::Tilde => O::Tilde,
            Punct::Exclaim => O::Exclaim,
            Punct::Equal => O::Equal,
            Punct::Less => O::Less,
            Punct::Greater => O::Greater,
            Punct::PlusEqual => O::PlusEqual,
            Punct::MinusEqual => O::MinusEqual,
            Punct::StarEqual => O::StarEqual,
            Punct::SlashEqual => O::SlashEqual,
            Punct::PercentEqual => O::PercentEqual,
            Punct::CaretEqual => O::CaretEqual,
            Punct::AmpEqual => O::AmpEqual,
            Punct::PipeEqual => O::PipeEqual,
            Punct::LessLess => O::LessLess,
            Punct::GreaterGreater => O::GreaterGreater,
            Punct::LessLessEqual => O::LessLessEqual,
            Punct::GreaterGreaterEqual => O::GreaterGreaterEqual,
            Punct::EqualEqual => O::EqualEqual,
            Punct::ExclaimEqual => O::ExclaimEqual,
            Punct::LessEqual => O::LessEqual,
            Punct::GreaterEqual => O::GreaterEqual,
            Punct::Spaceship => O::Spaceship,
            Punct::AmpAmp => O::AmpAmp,
            Punct::PipePipe => O::PipePipe,
            Punct::PlusPlus => O::PlusPlus,
            Punct::MinusMinus => O::MinusMinus,
            Punct::Comma => O::Comma,
            Punct::ArrowStar => O::ArrowStar,
            Punct::Arrow => O::Arrow,
            _ => return None,
        })
    }

    /// Token index immediately after an operator-function-id or
    /// literal-operator-id starting at `operator` token `pos`; `None` for
    /// conversion-function-ids and other token sequences.
    fn operator_id_end(&self, pos: usize) -> Option<usize> {
        if self.kw_of(self.tok_at(pos)) != Some(Kw::Operator) {
            return None;
        }
        let mut i = pos + 1;
        if matches!(self.kw_of(self.tok_at(i)), Some(Kw::New | Kw::Delete)) {
            i += 1;
            if Self::punct_of(self.tok_at(i)) == Some(Punct::LSquare)
                && Self::punct_of(self.tok_at(i + 1)) == Some(Punct::RSquare)
            {
                i += 2;
            }
            return Some(i);
        }
        if self.kw_of(self.tok_at(i)) == Some(Kw::CoAwait) {
            return Some(i + 1);
        }
        if let Some(p) = Self::punct_of(self.tok_at(i)) {
            return match p {
                Punct::LParen if Self::punct_of(self.tok_at(i + 1)) == Some(Punct::RParen) => {
                    Some(i + 2)
                }
                Punct::LSquare if Self::punct_of(self.tok_at(i + 1)) == Some(Punct::RSquare) => {
                    Some(i + 2)
                }
                _ => Self::single_token_operator(p).map(|_| i + 1),
            };
        }
        if matches!(self.tok_at(i).kind, TokKind::StringLit(_) | TokKind::RawStringLit(_)) {
            let mut has_ud = false;
            while matches!(self.tok_at(i).kind, TokKind::StringLit(_) | TokKind::RawStringLit(_)) {
                let t = self.tok_at(i);
                let sp = self.spelling_of(&t);
                if kiln_lex::literal::decode_string(&sp, self.lit_opts).ud_suffix.is_some() {
                    has_ud = true;
                }
                i += 1;
            }
            if has_ud {
                return Some(i);
            }
            return self.ident_of(self.tok_at(i)).map(|_| i + 1);
        }
        None
    }

    /// True if `pos` begins an operator-function-id or literal-operator-id
    /// immediately followed by `<` (a template-id, [temp.names]/5).
    pub(crate) fn operator_template_id_at(&self, pos: usize) -> bool {
        self.operator_id_end(pos)
            .is_some_and(|end| Self::punct_of(self.tok_at(end)) == Some(Punct::Less))
    }

    /// The operator of an operator-function-id ([over.oper.general]/1),
    /// after `operator`; consumes it.
    fn parse_operator_symbol(&mut self) -> Option<OverloadedOperator> {
        use OverloadedOperator as O;
        if let Some(k @ (Kw::New | Kw::Delete)) = self.kw() {
            self.bump();
            let array = self.at(Punct::LSquare) && self.peek_is(1, Punct::RSquare);
            if array {
                self.bump();
                self.bump();
            }
            return Some(match (k, array) {
                (Kw::New, false) => O::New,
                (Kw::New, true) => O::ArrayNew,
                (_, false) => O::Delete,
                (_, true) => O::ArrayDelete,
            });
        }
        if self.at_kw(Kw::CoAwait) {
            self.bump();
            return Some(O::Coawait);
        }
        let p = Self::punct_of(self.tok())?;
        let op = match p {
            Punct::LParen if self.peek_is(1, Punct::RParen) => {
                self.bump();
                O::Call
            }
            Punct::LSquare if self.peek_is(1, Punct::RSquare) => {
                self.bump();
                O::Subscript
            }
            _ => Self::single_token_operator(p)?,
        };
        self.bump();
        Some(op)
    }

    // -- base clauses -------------------------------------------------------------------

    /// base-clause ([class.derived.general]), at `:`.
    fn parse_base_clause(
        &mut self,
        owner: DeclId,
        bases: &mut Vec<BaseSpecInfo>,
        mut clause_items: Option<&mut Vec<(kiln_ast::clause_extents::BaseItemExtent, u32, u32)>>,
    ) {
        self.bump();
        loop {
            let amark = self.s.ast.clause_extents.attr_mark();
            let mut pushed = false;
            match self.parse_base_specifier() {
                Some(mut b) => {
                    let bplace = self.s.performer_from_type_head(b.type_head);
                    self.s.note_base_place(owner, b.loc, bplace);
                    let last = self.prev_lo();
                    let amark_end = self.s.ast.clause_extents.attr_mark();
                    // The `...` of a pack expansion is the last token.
                    let ellipsis = b.pack_expansion.then_some(last);
                    if self.s.check_base_specifier_packs(&mut b, ellipsis) {
                        self.s.check_base_annotation_packs(&mut b.attrs, b.pack_expansion);
                        if let Some(items) = clause_items.as_deref_mut() {
                            items.push((
                                kiln_ast::clause_extents::BaseItemExtent {
                                    first: b.loc,
                                    last,
                                    comma: Loc::INVALID,
                                },
                                amark,
                                amark_end,
                            ));
                            pushed = true;
                        }
                        bases.push(b);
                    }
                }
                None => {
                    self.skip_until(&[Punct::Comma, Punct::LBrace], true, false);
                }
            }
            let Some(comma) = self.eat(Punct::Comma) else {
                break;
            };
            if pushed
                && let Some(items) = clause_items.as_deref_mut()
                && let Some((item, _, _)) = items.last_mut()
            {
                item.comma = comma;
            }
        }
    }

    /// The injected-class-name of an enclosing class template (or of a
    /// base class template specialization) without template arguments
    /// names the class itself ([temp.local]/1-2): the current
    /// instantiation for `template<class T> struct A<T>::C : A {}`.
    fn injected_class_base(
        &mut self,
        class: NameClass,
        name: Symbol,
        q: Option<DeclId>,
    ) -> Option<QualType> {
        let NameClass::TypeTemplate(t) = class else { return None };
        if self.at(Punct::Less) {
            return None;
        }
        if q.is_none() && self.s.names_injected_class(t) {
            return self.s.injected_class_type(t);
        }
        self.s.inherited_injected_class(name, q).map(|d| {
            self.s.mark_type_referenced(d);
            self.s.elaborated_tag_type(d, TagKeyword::None)
        })
    }

    /// base-specifier, with a trailing `...` (clang's `ParseBaseSpecifier`).
    #[allow(clippy::too_many_lines, reason = "one path per base-specifier form")]
    fn parse_base_specifier(&mut self) -> Option<BaseSpecInfo> {
        let loc = self.loc();
        let mut attrs = Vec::new();
        if self.at_cxx11_attr() {
            // An annotation operand may name the pack of a `B...`
            // (checked by the caller once the `...` is read; WP-867).
            let saved = self.s.set_base_annotation_packs(true);
            self.parse_attributes(&mut attrs);
            self.s.set_base_annotation_packs(saved);
        }
        let mut is_virtual = self.eat_kw(Kw::Virtual).is_some();
        let access = match self.kw() {
            Some(Kw::Public) => Access::Public,
            Some(Kw::Protected) => Access::Protected,
            Some(Kw::Private) => Access::Private,
            _ => Access::None,
        };
        if access != Access::None {
            self.bump();
        }
        if let Some(l) = self.eat_kw(Kw::Virtual) {
            if is_virtual {
                self.s.error(DiagId::parse_dup_virtual_base, l);
            }
            is_virtual = true;
        }
        // class-or-decltype ([class.derived.general]/1): a decltype-specifier
        // (WP-074). `decltype(auto)` is not a class-or-decltype. A
        // `decltype(e)::` qualifies a class-name (WP-119).
        if self.decltype_scope_end(self.pos()).is_some() && !self.annotate_decltype_scope() {
            return None;
        }
        if self.at_decltype_scope() && !self.decltype_scope_ok() {
            // clang goes on to the name after the failed qualifier.
            self.bump();
            self.error_here(DiagId::parse_expected_class_name);
            return None;
        }
        if self.at_kw(Kw::Decltype) {
            let at = self.loc();
            let (kind, ty) = self.parse_decltype_specifier();
            if matches!(kind, TypeSpecKind::DecltypeAuto) {
                self.s.error(DiagId::parse_decltype_auto_invalid, at);
                return None;
            }
            let ty = ty?;
            let pack_expansion = self.eat(Punct::Ellipsis).is_some();
            return Some(BaseSpecInfo {
                ty,
                loc,
                is_virtual,
                access,
                pack_expansion,
                attrs,
                type_head: None,
            });
        }
        // `[typename] [: r :]` / `[: r :] < args >`, a splice-type-specifier
        // naming the base class ([class.derived.general]/1, P2996); a
        // splice followed by `::` qualifies a class-name (below).
        if let Some(ty) = self.parse_splice_type_spec_here() {
            let pack_expansion = self.eat(Punct::Ellipsis).is_some();
            return Some(BaseSpecInfo {
                ty,
                loc,
                is_virtual,
                access,
                pack_expansion,
                attrs,
                type_head: None,
            });
        }
        // A simple-template-id or dependent class-name ([class.derived.general]/1,
        // [temp.res.general]/4: implicitly a type here).
        if self.at_template_type_name(DeclaratorContext::TypeName) {
            let scanned =
                self.scan_name_at(self.pos()).and_then(|(end, split, ..)| (!split).then_some(end));
            let wmark = self.s.written_ref_mark();
            let (ty, type_head) = self.parse_base_type_name(true);
            // The class name is the base's (spec/ast.md §18.4).
            self.rerole_type_name(wmark, RefRole::Base);
            let Some(ty) = ty else {
                // A qualifier that fails (`X<A>::B` where `X<A>` fails
                // to instantiate here): clang goes on to the name after
                // it, "expected class name".
                if let Some(end) = scanned
                    && self.pos() < end
                    && self.ident_of(self.tok_at(end - 1)).is_some()
                    && Self::punct_of(self.tok_at(end - 2)) == Some(Punct::ColonColon)
                {
                    while self.pos() < end - 1 {
                        self.bump();
                    }
                    self.error_here(DiagId::parse_expected_class_name);
                }
                return None;
            };
            let pack_expansion = self.eat(Punct::Ellipsis).is_some();
            return Some(BaseSpecInfo {
                ty,
                loc,
                is_virtual,
                access,
                pack_expansion,
                attrs,
                type_head,
            });
        }
        let Ok(qual) = self.parse_nested_name_nns() else {
            return None;
        };
        let q = qual.map(|q| q.ctx);
        let link = if qual.is_some() { self.nns_link } else { RefQualifier::NONE };
        let Some(name) = self.ident() else {
            self.error_here(DiagId::parse_expected_class_name);
            return None;
        };
        let id_span = self.bump().span;
        let id_loc = id_span.lo;
        let note = |p: &mut Self, ty: Option<QualType>| {
            if p.s.records_written_refs()
                && let Some(id) = p.s.note_written_type_found(
                    id_span,
                    ty,
                    None,
                    RefRole::Base,
                    link,
                    Some((name, q)),
                )
            {
                p.last_tname = Some(id);
                return Some(kiln_sema::performer::TypeHead::written(id, id_span.lo));
            }
            None
        };
        // The class-name of a base-specifier is a type-only lookup
        // ([class.derived.general]/2): a function of the same scope does
        // not hide the class (clang's `getTypeName` with `isClassName`
        // looks it up as a nested-name-specifier name).
        let class = self.s.classify_base_class_name(name, q);
        if let Some(ty) = self.injected_class_base(class, name, q) {
            let type_head = note(self, Some(ty));
            let pack_expansion = self.eat(Punct::Ellipsis).is_some();
            return Some(BaseSpecInfo {
                ty,
                loc,
                is_virtual,
                access,
                pack_expansion,
                attrs,
                type_head,
            });
        }
        let NameClass::Type(ty, d) = class else {
            // `N::B` with `N` a member class of the current instantiation
            // that has a dependent base: a member of an unknown
            // specialization ([temp.dep.type]/6), looked up at
            // instantiation (oneTBB's `const_accessor : node::scoped_type`;
            // WP-803).
            if let Some(ty) = qual.and_then(|qual| {
                self.s.act_unknown_specialization_type(qual, name, TagKeyword::None, id_loc)
            }) {
                let type_head = note(self, Some(ty));
                let pack_expansion = self.eat(Punct::Ellipsis).is_some();
                return Some(BaseSpecInfo {
                    ty,
                    loc,
                    is_virtual,
                    access,
                    pack_expansion,
                    attrs,
                    type_head,
                });
            }
            note(self, None);
            self.s.error(DiagId::parse_expected_class_name, id_loc);
            return None;
        };
        self.s.diagnose_base_class_ambiguity(name, q, id_loc);
        self.s.check_type_name_access(name, q, d, id_loc);
        let ty = self.named_type(ty, d);
        // `Ts...[i]` (C++26 [dcl.type.pack.index]: a computed-type-specifier
        // is a class-or-decltype).
        let ty = match self.parse_pack_index(id_loc) {
            Ok(Some((ellipsis, index, _))) => {
                self.s.act_pack_indexing_type_named(ty, name, id_loc, ellipsis, index)
            }
            Ok(None) => ty,
            Err(()) => {
                note(self, None);
                return None;
            }
        };
        let type_head = note(self, Some(ty));
        if self.s.is_error_type(ty) {
            return None;
        }
        let pack_expansion = self.eat(Punct::Ellipsis).is_some();
        Some(BaseSpecInfo { ty, loc, is_virtual, access, pack_expansion, attrs, type_head })
    }

    // -- after a class or enum definition ---------------------------------------------

    /// After a class or enum definition used as a type-specifier: if the
    /// next token cannot follow one, reports the missing `;` and inserts
    /// it (clang's `isValidAfterTypeSpecifier` recovery). `spelling` is
    /// the class-key or `enum`.
    pub(crate) fn check_after_tag_definition(&mut self, spelling: &str, could_be_bitfield: bool) {
        if self.is_valid_after_tag(could_be_bitfield) {
            return;
        }
        self.expected_semi_after_tag(spelling);
    }

    /// Reports the `;` missing after a class or enum definition and
    /// inserts it.
    pub(crate) fn expected_semi_after_tag(&mut self, spelling: &str) {
        if self.at(Punct::Colon) {
            let d = self.s.diag(DiagId::parse_expected_after, self.loc()).arg(spelling).arg("';'");
            self.emit(d);
            self.bump();
        } else {
            let d =
                self.s.diag(DiagId::parse_expected_after, self.prev_end()).arg(spelling).arg("';'");
            self.emit(d);
        }
        self.inject_semi();
    }

    fn is_valid_after_tag(&self, could_be_bitfield: bool) -> bool {
        let t = self.tok();
        if let Some(p) = Self::punct_of(t) {
            return match p {
                Punct::Semi
                | Punct::Star
                | Punct::Amp
                | Punct::AmpAmp
                | Punct::RParen
                | Punct::ColonColon
                | Punct::LParen
                | Punct::Comma
                | Punct::LSquare
                | Punct::Ellipsis
                | Punct::Greater => true,
                Punct::Colon => could_be_bitfield,
                _ => false,
            };
        }
        match self.kw_of(t) {
            None => self.ident_of(t).is_some(),
            Some(Kw::Decltype | Kw::Operator | Kw::Declspec | Kw::Attribute) => true,
            Some(
                Kw::Const
                | Kw::Volatile
                | Kw::Restrict
                | Kw::Nonnull
                | Kw::Nullable
                | Kw::NullUnspecified
                | Kw::NullableResult
                | Kw::Inline
                | Kw::Virtual
                | Kw::Friend
                | Kw::Noreturn
                | Kw::Static
                | Kw::Extern
                | Kw::Typedef
                | Kw::Register
                | Kw::Auto
                | Kw::Mutable
                | Kw::ThreadLocal
                | Kw::Constexpr
                | Kw::Consteval
                | Kw::Constinit,
            ) => !self.kw_of(self.peek(1)).is_some_and(|k| {
                matches!(
                    k,
                    Kw::Short
                        | Kw::Long
                        | Kw::Signed
                        | Kw::Unsigned
                        | Kw::Void
                        | Kw::Char
                        | Kw::WChar
                        | Kw::Char8
                        | Kw::Char16
                        | Kw::Char32
                        | Kw::Int
                        | Kw::Int128
                        | Kw::Float
                        | Kw::Double
                        | Kw::Float128
                        | Kw::Float16
                        | Kw::Float32
                        | Kw::Float64
                        | Kw::StdFloat128
                        | Kw::Float32x
                        | Kw::Float64x
                        | Kw::Bf16
                        | Kw::Fp16
                        | Kw::Bool
                        | Kw::Class
                        | Kw::Struct
                        | Kw::Union
                        | Kw::Enum
                        | Kw::Decltype
                        | Kw::Typename
                )
            }),
            Some(_) => false,
        }
    }
}

/// [`Declarator::conv_type_loc`]: where a conversion-type-id's
/// placeholder is reported (CWG1878), the type-constraint of a `C auto`,
/// else the type specifier.
fn conv_type_loc(ds: &DeclSpec) -> Loc {
    if ds.auto_constraint.is_some() && ds.constraint_loc.is_valid() {
        ds.constraint_loc
    } else {
        ds.type_loc.unwrap_or(ds.loc)
    }
}

#[cfg(test)]
mod tests {
    //! `act_on_*` sequence tests (spec/parse.md §9) and the token capture
    //! and replay machinery (§2.4), driven through a real [`Parser`].

    use std::sync::Arc;

    use kiln_ast::Ast;
    use kiln_ast::types::TypeContext;
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_lex::literal::LiteralOptions;
    use kiln_lex::{Punct, Std};
    use kiln_pp::{PpOptions, Preprocessor};
    use kiln_sema::Sema;
    use kiln_sema::target::{Arch, Target};
    use kiln_source::SourceManager;
    use kiln_source::symbol::Interner;

    use crate::parser::Parser;
    use crate::tokens::TokenSource;

    /// Runs `f` on a parser positioned at the first token of `src`, and
    /// returns its result and the diagnostics' messages.
    fn with_parser<R>(src: &str, f: impl FnOnce(&mut Parser<'_, '_>) -> R) -> (R, Vec<String>) {
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = Target::for_arch(Arch::X86_64);
        let mut pp = Preprocessor::new(&sm, &diags, &interner, PpOptions::new(Std::Cxx26));
        pp.enter_main_file(file);
        let lit = LiteralOptions::new(Std::Cxx26, crate::encoding_params(&target));
        let ast = Ast::new(Arc::clone(&interner), TypeContext::new(target.types.clone()));
        let s = Sema::for_target(ast, &diags, target);
        let mut p = Parser::new(s, TokenSource::new(pp, &diags), lit);
        let r = f(&mut p);
        drop(p);
        (r, sink.take().into_iter().map(|d| d.message).collect())
    }

    /// The trace of parsing `src` as a translation unit.
    fn trace(src: &str) -> Vec<String> {
        with_parser(src, |p| {
            p.parse_translation_unit();
            std::mem::take(&mut p.trace)
        })
        .0
    }

    fn trace_is(src: &str, want: &[&str]) {
        assert_eq!(trace(src), want, "trace of {src:?}");
    }

    /// [class.pre]: the sequence for a plain class definition.
    #[test]
    fn seq_simple_class() {
        trace_is(
            "struct S { int a; };",
            &[
                "start_record_definition(S)",
                "base_specifiers(0)",
                "declarator(a)",
                "finish_record_definition(S, semi)",
                "finish_class_contexts(S)",
            ],
        );
    }

    /// [class.pre]/3: `final` is reported before the base clause, and a
    /// declarator after `}` means no `;` directly follows it.
    #[test]
    fn seq_final_and_declarator() {
        trace_is(
            "struct S final { int a; } s;",
            &[
                "start_record_definition(S)",
                "class_final",
                "base_specifiers(0)",
                "declarator(a)",
                "finish_record_definition(S, nosemi)",
                "finish_class_contexts(S)",
            ],
        );
    }

    /// [class.derived], [class.access.spec]: bases and access labels.
    #[test]
    fn seq_bases_and_access() {
        let t =
            trace("struct B {}; struct C {}; struct S : B, virtual public C { public: int a; };");
        let s = t.iter().position(|x| x == "start_record_definition(S)").expect("S");
        assert_eq!(
            t[s..],
            [
                "start_record_definition(S)",
                "base_specifiers(2)",
                "access_spec",
                "declarator(a)",
                "finish_record_definition(S, semi)",
                "finish_class_contexts(S)",
            ]
        );
    }

    /// [class.friend]: friend type and friend function declarations.
    #[test]
    fn seq_friends() {
        trace_is(
            "struct S { friend class F; friend int g(); };",
            &[
                "start_record_definition(S)",
                "base_specifiers(0)",
                "friend",
                "friend",
                "finish_record_definition(S, semi)",
                "finish_class_contexts(S)",
            ],
        );
    }

    /// [class.mem.general]/7: default member initializers are parsed after
    /// the outermost class is complete, nested classes first, each class's
    /// in a `start/finish_delayed_class` pair; only the outermost class
    /// finishes its complete-class contexts.
    #[test]
    fn seq_nested_nsdmi_phase() {
        trace_is(
            "struct O { struct I { int x = 1; }; int y = 2; };",
            &[
                "start_record_definition(O)",
                "base_specifiers(0)",
                "start_record_definition(I)",
                "base_specifiers(0)",
                "declarator(x)",
                "finish_record_definition(I, semi)",
                "decl_spec_only",
                "declarator(y)",
                "finish_record_definition(O, semi)",
                "start_delayed_class(O)",
                "start_delayed_class(I)",
                "start_field_init(x)",
                "field_init(x)",
                "finish_delayed_class(I)",
                "start_field_init(y)",
                "field_init(y)",
                "finish_delayed_class(O)",
                "finish_class_contexts(O)",
            ],
        );
    }

    /// [class.mem.general]/7: a default member initializer sees members
    /// declared after it (it is replayed once the class is complete).
    #[test]
    fn nsdmi_sees_later_members() {
        let ((), diags) = with_parser("struct S { int x = y; static const int y = 1; };", |p| {
            p.parse_translation_unit();
        });
        assert!(!diags.iter().any(|d| d.contains("undeclared")), "{diags:?}");
    }

    /// [dcl.fct.def.general]: a namespace-scope definition is bracketed by
    /// `start/finish_function_def`; `= delete` is reported as such.
    #[test]
    fn seq_function_definitions() {
        trace_is("void f() {}", &["start_function_def(f)", "finish_function_def(f)"]);
        trace_is("void f() = delete;", &["deleted"]);
    }

    /// [class.pre]: a missing `;` after `}` finishes the class with
    /// `nosemi` and parsing continues with the next declaration.
    #[test]
    fn seq_missing_semi_recovers() {
        let t = trace("struct S { int a; } struct T {};");
        assert!(t.contains(&"finish_record_definition(S, nosemi)".to_owned()), "{t:?}");
        assert!(t.contains(&"finish_class_contexts(T)".to_owned()), "{t:?}");
    }

    /// [class.mem.general]: an unterminated class still finishes its
    /// definition and contexts (no panic, no unbalanced replay).
    #[test]
    fn seq_unterminated_class() {
        let t = trace("struct S { int a = 1; int f(int = 2) {}");
        assert_eq!(t.first().map(String::as_str), Some("start_record_definition(S)"));
        assert_eq!(t.last().map(String::as_str), Some("finish_class_contexts(S)"));
    }

    /// spec/parse.md §2.4: a saved default argument stops at the `,` that
    /// ends it (balancing brackets), and replay restores the stream.
    #[test]
    fn capture_and_replay_default_arg() {
        let ((n, after, all, back), _) = with_parser("= g(1, 2) + a[3] , next", |p| {
            let late = p.capture_default_arg();
            let after = p.at(Punct::Comma);
            let n = late.toks.len();
            p.begin_replay_late(late);
            while !p.at_eof() {
                p.bump();
            }
            let all = p.end_replay();
            (n, after, all, p.at(Punct::Comma))
        });
        // `= g ( 1 , 2 ) + a [ 3 ]`
        assert_eq!(n, 12);
        assert!(after && all && back);
    }

    /// spec/parse.md §2.4: a default argument ends at the `)` of its
    /// parameter list, and a `?:` keeps its `:` inside.
    #[test]
    fn capture_default_arg_conditional() {
        let ((n, closed), _) = with_parser("= b ? 1 : 2 )", |p| {
            let late = p.capture_default_arg();
            (late.toks.len(), p.at(Punct::RParen))
        });
        assert_eq!(n, 6);
        assert!(closed);
    }

    /// spec/parse.md §2.4: replay that does not consume every saved token
    /// reports it, and still restores the interrupted stream.
    #[test]
    fn replay_partial_consumption() {
        let ((all, back), _) = with_parser("= 1 2 ) tail", |p| {
            let late = p.capture_default_arg();
            p.begin_replay_late(late);
            p.bump();
            let all = p.end_replay();
            (all, p.at(Punct::RParen))
        });
        assert!(!all);
        assert!(back);
    }

    /// WP-4062: deferred pragma events inside a captured token range are saved
    /// in `LateToks.events` and replayed when the tokens are parsed, while
    /// pragmas after the captured range take effect immediately and eager
    /// pragmas (`#pragma clang section`) apply when captured.
    #[test]
    fn capture_defers_pragmas_and_replays_in_order() {
        let src = "\
struct O {
  void f() {
#pragma pack(2)
  }
  struct I { char c; int i; };
};
struct Q { char c; int i; };
static_assert(sizeof(O::I) == 8);
static_assert(sizeof(Q) == 6);
";
        let (_, diags) = with_parser(src, |p| {
            p.parse_translation_unit();
            p.at_eof()
        });
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:#?}");
    }

    /// WP-4062: nested capture inside a replay (local class inside a member
    /// function body) preserves deferred pragmas across both levels.
    #[test]
    fn capture_nested_replay_defers_pragmas() {
        let src = "\
struct O {
  void f() {
    struct Local {
      void g() {
#pragma pack(push, 2)
      }
      struct Inner { char c; int i; };
    };
    static_assert(sizeof(Local::Inner) == 8);
    struct AfterLocal { char c; int i; };
    static_assert(sizeof(AfterLocal) == 6);
  }
  struct I { char c; int i; };
};
struct Q { char c; int i; };
#pragma pack(pop)
static_assert(sizeof(O::I) == 8);
static_assert(sizeof(Q) == 6);
";
        let (_, diags) = with_parser(src, |p| {
            p.parse_translation_unit();
            p.at_eof()
        });
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:#?}");
    }
}
