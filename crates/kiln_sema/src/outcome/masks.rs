//! Masks: the values at sites that a record of the compiler identifies as
//! made from a source position, from a name or from written tokens go to a
//! component of their own, and `core` holds a marker of the site. Also the
//! strings that name a symbol, which are resolved to its entity.

use kiln_abi::mangle::Structor;
use kiln_abi::unit_symbols::{Compiler, Role, Subject, unit_symbols};
use kiln_ast::attr::AttrKind;
use kiln_ast::builtin_literals::BuiltinMacro;
use kiln_ast::consts::{PtrBase, Scalar};
use kiln_ast::expr::{
    ExprKind, ExprNode, PredefinedKind, SourceLocValues, SrcLocRole, StringMaker, UnaryOp,
};
use kiln_ast::ids::StringLitId;
use kiln_ast::side_effects::callee_decl;
use kiln_ast::strings::StringEncoding;
use kiln_ast::types::TypeKind;
use kiln_ast::{Ast, ConstValueId, DeclId, ExprId};
use kiln_lex::literal::{EncodingParams, LiteralOptions, decode_string};
use kiln_lex::{Encoding, LexOptions, Lexer, Std};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use super::stream::{Stream, Walker, Written, tag};
use super::{Digest, OutcomeConfig, UnknownReason};

/// What made the value at a masked site.
#[derive(Clone, Copy, Debug)]
pub(super) enum Site {
    /// `__builtin_LINE()`.
    Line,
    /// `__builtin_COLUMN()`.
    Column,
    /// The line and column of the object `__builtin_source_location()`
    /// points to.
    Location,
    /// A string made for a source-location builtin.
    SourceLoc(SrcLocRole),
    /// A string made for a contract site.
    Contract,
    /// `__func__` and the like.
    Predefined(PredefinedKind),
    /// A literal from a builtin macro whose value is a place.
    Macro(BuiltinMacro),
    /// Another literal the preprocessor made.
    Spelled,
    /// The file and line that code generation writes beside an `annotate`
    /// attribute.
    Annotation,
    /// The `!srcloc` of an `asm` statement.
    Asm,
    /// The line and column of a contract assertion.
    ContractPlace,
    /// The `!srcloc` of a call of a function with `error` or `warning`.
    Call,
}

/// Adjacent pieces of a string literal that the preprocessor made, or that
/// are written, as one: the code units they give the string.
#[derive(Debug)]
struct Run {
    made: bool,
    bytes: Vec<u8>,
}

/// The components beside the core.
#[derive(Clone, Copy, Debug)]
enum Component {
    Position,
    NameText,
    SpelledText,
}

impl Site {
    /// The marker in `core`: the kind of the site, then its detail.
    const fn marker(self) -> [u8; 3] {
        let (kind, detail) = match self {
            Self::Line => (0, 0),
            Self::Column => (1, 0),
            Self::Location => (2, 0),
            Self::SourceLoc(r) => (3, r as u8),
            Self::Contract => (4, 0),
            Self::Predefined(k) => (5, k as u8),
            Self::Macro(b) => (6, b as u8),
            Self::Spelled => (7, 0),
            Self::Annotation => (8, 0),
            Self::Asm => (9, 0),
            Self::ContractPlace => (10, 0),
            Self::Call => (11, 0),
        };
        [tag::MASK, kind, detail]
    }

    const fn component(self) -> Component {
        match self {
            Self::Line
            | Self::Column
            | Self::Location
            | Self::SourceLoc(SrcLocRole::File | SrcLocRole::FileName)
            | Self::Macro(_)
            | Self::Annotation
            | Self::Asm
            | Self::ContractPlace
            | Self::Call => Component::Position,
            Self::SourceLoc(SrcLocRole::Function | SrcLocRole::PrettyFunction)
            | Self::Contract
            | Self::Predefined(_) => Component::NameText,
            Self::Spelled => Component::SpelledText,
        }
    }
}

/// The streams of the components beside the core.
#[derive(Clone, Copy, Debug)]
pub(super) struct Masks {
    position: Stream,
    name_text: Stream,
    spelled_text: Stream,
}

impl Default for Masks {
    fn default() -> Self {
        Self { position: Stream::new(), name_text: Stream::new(), spelled_text: Stream::new() }
    }
}

impl Masks {
    fn stream(&mut self, c: Component) -> &mut Stream {
        match c {
            Component::Position => &mut self.position,
            Component::NameText => &mut self.name_text,
            Component::SpelledText => &mut self.spelled_text,
        }
    }

    /// The digest of a row, with the stream of its core.
    pub(super) const fn digest(self, core: Stream) -> Digest {
        Digest {
            core: core.finish(),
            position: self.position.finish(),
            name_text: self.name_text.finish(),
            spelled_text: self.spelled_text.finish(),
        }
    }
}

/// What the unit records about masked sites, and its symbols.
#[derive(Debug)]
pub(super) struct Sites<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    literal_table: bool,
    /// The objects the recorded source-location values point to.
    locations: FxHashSet<ConstValueId>,
    /// The entities by symbol, from the first string that names one; `None`
    /// for a symbol of more than one.
    symbols: Option<FxHashMap<Box<[u8]>, Option<Symbol>>>,
}

/// The entity a symbol names, and which of its symbols it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Symbol {
    decl: DeclId,
    variant: Option<Structor>,
}

impl<'a> Sites<'a> {
    pub(super) fn new(ast: &'a Ast, sm: &'a SourceManager, cfg: OutcomeConfig) -> Self {
        let OutcomeConfig { literal_table, node_places: _ } = cfg;
        let object = |v: &SourceLocValues| {
            let Scalar::Pointer {
                ty: _,
                base: PtrBase::Const(o),
                offset: _,
                designated: _,
                past: _,
                unions: _,
            } = ast.consts.scalar(v.location?)?
            else {
                return None;
            };
            Some(o)
        };
        let locations = ast.exprs.cold.source_loc.iter().filter_map(|(_, v)| object(v)).collect();
        Self { ast, sm, literal_table, locations, symbols: None }
    }

    /// Whether `o` is the object of a recorded `__builtin_source_location()`.
    pub(super) fn is_location(&self, o: ConstValueId) -> bool {
        self.locations.contains(&o)
    }

    /// Whether the token at `loc` was made by a builtin macro, `#` or `##`.
    fn in_scratch(&self, loc: Loc) -> bool {
        loc.is_macro() && self.sm.is_written_in_scratch_space(self.sm.spelling_loc(loc))
    }

    /// The site of literal `e`, if the preprocessor made it or a piece of
    /// it. The table lists the first builtin of a string literal, so all its
    /// made pieces are of that site.
    fn literal(&self, e: ExprId, n: &ExprNode) -> Option<Site> {
        if self.literal_table
            && let Some(b) = self.ast.literal_builtin(e)
        {
            return match b {
                BuiltinMacro::Line
                | BuiltinMacro::File
                | BuiltinMacro::FileName
                | BuiltinMacro::BaseFile
                | BuiltinMacro::IncludeLevel => Some(Site::Macro(b)),
                // State, the clock and the target: no place.
                BuiltinMacro::Counter
                | BuiltinMacro::Date
                | BuiltinMacro::Time
                | BuiltinMacro::Timestamp
                | BuiltinMacro::FltEvalMethod => None,
            };
        }
        let made = if n.kind() == ExprKind::StringLiteral {
            self.ast.string_token_locs(e).any(|l| self.in_scratch(l))
        } else {
            self.in_scratch(n.loc())
        };
        made.then_some(Site::Spelled)
    }

    /// The site of the string that literal `e` made.
    fn string(&self, e: ExprId) -> Result<Option<Site>, UnknownReason> {
        match self.ast.exprs.string_maker(e) {
            Some(StringMaker::Reflection) => Err(UnknownReason::Reflection),
            // The declaration is where the string was made: its name is in
            // the string.
            Some(StringMaker::SourceLoc { role, decl: _ }) => Ok(Some(Site::SourceLoc(role))),
            Some(StringMaker::ContractSite) => Ok(Some(Site::Contract)),
            None => Ok(self.literal(e, self.ast.exprs.get(e))),
        }
    }

    /// The runs of string literal `e`, whose string is `lit`: each piece is
    /// read again where it is spelled. `None` when the preprocessor made no
    /// piece, or when the pieces do not give the string that is stored, as
    /// one with a trigraph does: then no piece is known to be the made one.
    fn runs(&self, e: ExprId, lit: StringLitId) -> Option<Vec<Run>> {
        let (encoding, stored) = self.ast.strings.get(lit);
        let mut runs: Vec<Run> = Vec::new();
        for loc in self.ast.string_token_locs(e) {
            let bytes = self.piece(loc, encoding)?;
            let made = self.in_scratch(loc);
            match runs.last_mut() {
                Some(last) if last.made == made => last.bytes.extend(bytes),
                Some(_) | None => runs.push(Run { made, bytes }),
            }
        }
        let same = runs.iter().flat_map(|r| &r.bytes).eq(stored);
        (same && runs.iter().any(|r| r.made)).then_some(runs)
    }

    /// The code units that the string literal token at `loc` gives a string
    /// of encoding `to` ([lex.string]/7).
    fn piece(&self, loc: Loc, to: StringEncoding) -> Option<Vec<u8>> {
        let sm = self.sm;
        let (file, at) = sm.offset_of(sm.spelling_loc(loc))?;
        let text = sm.text(file);
        // A lexer takes no other range.
        if !text.is_char_boundary(at as usize) {
            return None;
        }
        let end = u32::try_from(text.len()).ok()?;
        // The unit does not record its language year. It decides nothing
        // about a string literal but trigraphs.
        let opts = LexOptions::new(Std::Cxx26);
        let mut lexer =
            Lexer::new_in_range(sm, self.ast.symbols(), file, at..end, sm.loc(file, 0), opts);
        let token = lexer.next();
        let spelling = kiln_lex::spelling(sm, &token, &opts);
        let width = to.unit_bytes() as usize;
        let params = EncodingParams {
            wchar_bits: if to == StringEncoding::Wide16 { 16 } else { 32 },
            ..EncodingParams::default()
        };
        let piece = decode_string(&spelling, LiteralOptions::new(opts.std, params));
        let mut out = Vec::new();
        let mut unit = |u: u32| out.extend(u.to_le_bytes().into_iter().take(width));
        if piece.encoding == Encoding::Ordinary && width > 1 {
            let utf8: Vec<u8> = piece.units.iter().filter_map(|u| u8::try_from(u).ok()).collect();
            for c in String::from_utf8(utf8).ok()?.chars() {
                if width == 2 {
                    c.encode_utf16(&mut [0; 2]).iter().for_each(|&u| unit(u32::from(u)));
                } else {
                    unit(u32::from(c));
                }
            }
        } else {
            piece.units.iter().for_each(unit);
        }
        Some(out)
    }

    /// The offset in its file that code generation writes for a call that is
    /// reported at `loc`.
    fn offset(&self, loc: Loc) -> Option<u32> {
        self.sm.offset_of(self.sm.expansion_loc(loc)).map(|(_, at)| at)
    }

    /// The entity of the unit whose symbol is `name`.
    fn symbol(&mut self, name: &[u8]) -> Option<Symbol> {
        let ast = self.ast;
        *self.symbols.get_or_insert_with(|| symbols(ast)).get(name)?
    }
}

/// The functions and variables of the unit by symbol.
fn symbols(ast: &Ast) -> FxHashMap<Box<[u8]>, Option<Symbol>> {
    let mut out: FxHashMap<Box<[u8]>, Option<Symbol>> = FxHashMap::default();
    for (subject, role, name) in unit_symbols(ast, Compiler::clang(22)) {
        let (Subject::Decl(decl), Ok(name)) = (subject, name) else { continue };
        let variant = match role {
            Role::Declaration => None,
            Role::StructorVariant(v) => Some(v),
            // Symbols that are not the function or variable itself.
            Role::StructorComdat
            | Role::StaticLocal
            | Role::Guard
            | Role::TlsWrapper
            | Role::TlsInit
            | Role::Vtable
            | Role::Vtt
            | Role::ConstructionVtable { base_path: _ }
            | Role::Typeinfo
            | Role::TypeinfoName
            | Role::Thunk { slot: _ }
            | Role::ReferenceTemporary { index: _ }
            | Role::TemplateParameterObject => continue,
        };
        let s = Symbol { decl, variant };
        out.entry(name.as_bytes().into())
            .and_modify(|old| *old = old.filter(|&o| o == s))
            .or_insert(Some(s));
    }
    out
}

impl Walker<'_, '_> {
    /// Writes the marker of `site` to the core, and what `write` writes to
    /// the component of the site. `write` defers nothing.
    pub(super) fn masked(
        &mut self,
        site: Site,
        write: impl FnOnce(&mut Self) -> Written,
    ) -> Written {
        self.out.bytes(&site.marker());
        let c = site.component();
        std::mem::swap(&mut self.out, self.masks.stream(c));
        let written = write(self);
        std::mem::swap(&mut self.out, self.masks.stream(c));
        written
    }

    /// The place of declaration `d`, which has an `annotate` attribute.
    #[expect(clippy::disallowed_methods, reason = "position: outcome digest")]
    pub(super) fn annotated(&mut self, d: DeclId) -> Written {
        let place = self.names.sites.sm.presumed_line_col(self.ast.decls.get(d).loc());
        self.masked(Site::Annotation, |w| {
            if let Some(p) = place {
                w.out.text(p.file_name.as_bytes());
                w.out.u32(p.line);
            } else {
                w.none();
            }
            Ok(())
        })
    }

    /// A call, with its place where the back end can report it: when it
    /// calls a function with `error` or `warning`, or one that is not known.
    pub(super) fn call(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let ast = self.ast;
        // Code generation finds the function behind a constant pointer.
        let known = |d: &DeclId| ast.decls.get(*d).kind().is_function();
        if ast.attrs.has_kind(AttrKind::ERROR)
            && callee_decl(ast, e)
                .filter(known)
                .is_none_or(|d| ast.inherited_attr(d, AttrKind::ERROR).is_some())
        {
            // Where `call_report_loc` of code generation has it.
            let loc = if n.kind() == ExprKind::CXXMemberCallExpr {
                ast.exprs.get(ast.exprs.member_call_callee(e)).loc()
            } else if n.kind() == ExprKind::CXXOperatorCallExpr {
                n.loc()
            } else {
                ast.begin_loc(e)
            };
            let at = self.names.sites.offset(loc);
            self.masked(Site::Call, |w| {
                w.out.u32(at.map_or(0, |at| at + 1));
                Ok(())
            })?;
        }
        self.node(e, n)
    }

    /// The digest of what is written so far.
    pub(super) const fn digest(&self) -> Digest {
        self.masks.digest(self.out)
    }

    /// The digest of a stream of its own, where it is used: each component
    /// in its stream.
    pub(super) fn embed(&mut self, d: Digest) {
        let Digest { core, position, name_text, spelled_text } = d;
        self.out.byte(tag::SHARED);
        self.out.u128(core);
        self.masks.position.u128(position);
        self.masks.name_text.u128(name_text);
        self.masks.spelled_text.u128(spelled_text);
    }

    /// A literal token. Its type stays in the core, except a string's: the
    /// array type holds the length.
    pub(super) fn literal(&mut self, e: ExprId, n: &ExprNode) -> Written {
        match self.names.sites.literal(e, n) {
            Some(site) => {
                self.header(e, n)?;
                self.masked(site, |w| w.node_words(n))
            }
            None => self.node(e, n),
        }
    }

    pub(super) fn string_literal(&mut self, e: ExprId, n: &ExprNode) -> Written {
        match self.string_site(e, self.ast.exprs.string_lit(e))? {
            Some((site, runs)) => self.masked_string(e, n, site, e, &runs),
            None => self.node(e, n),
        }
    }

    /// The site of the string `lit` that literal `e` made, and what of it is
    /// made.
    fn string_site(
        &self,
        e: ExprId,
        lit: StringLitId,
    ) -> Result<Option<(Site, Vec<Run>)>, UnknownReason> {
        let sites = &self.names.sites;
        Ok(match sites.string(e)? {
            Some(site @ (Site::Macro(_) | Site::Spelled)) => {
                sites.runs(e, lit).map(|runs| (site, runs))
            }
            // The compiler made the string.
            Some(
                site @ (Site::Line
                | Site::Column
                | Site::Location
                | Site::SourceLoc(_)
                | Site::Contract
                | Site::Predefined(_)
                | Site::Annotation
                | Site::Asm
                | Site::ContractPlace
                | Site::Call),
            ) => Some((site, self.whole(lit))),
            None => None,
        })
    }

    /// The string `lit` as one run that is made.
    fn whole(&self, lit: StringLitId) -> Vec<Run> {
        vec![Run { made: true, bytes: self.ast.strings.bytes(lit).to_vec() }]
    }

    /// `__func__` and the like: the kind, and the string.
    pub(super) fn predefined(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let x = &self.ast.exprs;
        let Some(name) = x.predefined_name(e) else {
            return Err(UnknownReason::ErrorNode);
        };
        let runs = self.whole(x.string_lit(name));
        self.masked_string(e, n, Site::Predefined(x.predefined_kind(e)), name, &runs)
    }

    /// `__extension__` or a cast, whose operand is evaluated. Where it only
    /// passes a masked string on, its type is the string's and holds the
    /// length: the marker stands for it, and the component has it with the
    /// string.
    pub(super) fn wrapper(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let Some(site) = self.passed_on(e, n)? else { return self.node(e, n) };
        if self.names.written_facts(n.ty())?.is_some() {
            // The type says more than the length.
            return self.node(e, n);
        }
        self.out.bytes(&[tag::EXPR, n.kind() as u8, self.meaning_flags(e, n)]);
        self.out.bytes(&site.marker());
        self.node_words(n)
    }

    /// The site of the string that `e` passes on with its array type.
    fn passed_on(&self, e: ExprId, n: &ExprNode) -> Result<Option<Site>, UnknownReason> {
        let x = &self.ast.exprs;
        let types = &self.ast.types;
        if types.canonical_kind(n.ty()) != TypeKind::ConstantArray {
            return Ok(None);
        }
        let ty = types.canonical(n.ty());
        let mut e = e;
        loop {
            let n = x.get(e);
            let kind = n.kind();
            if types.canonical(n.ty()) != ty {
                return Ok(None);
            }
            if kind == ExprKind::StringLiteral {
                return Ok(self.string_site(e, x.string_lit(e))?.map(|(site, _)| site));
            }
            if kind == ExprKind::PredefinedExpr {
                return Ok(Some(Site::Predefined(x.predefined_kind(e))));
            }
            let through = kind == ExprKind::ParenExpr
                || kind.is_cast()
                || (kind == ExprKind::UnaryOperator && x.unary_op(e) == UnaryOp::Extension);
            if !through {
                return Ok(None);
            }
            e = x.operand(e);
        }
    }

    /// The expression `e` whose value is the string of literal `lit`: the
    /// header without the array type in the core.
    fn masked_string(
        &mut self,
        e: ExprId,
        n: &ExprNode,
        site: Site,
        lit: ExprId,
        runs: &[Run],
    ) -> Written {
        self.out.bytes(&[tag::EXPR, n.kind() as u8, self.meaning_flags(e, n), n.aux()]);
        self.runs(self.ast.exprs.string_lit(lit), lit, site, runs)
    }

    /// The object of string `lit` that literal `origin` made, for a pointer
    /// into it.
    pub(super) fn pointee_string(&mut self, lit: StringLitId, origin: ExprId) -> Written {
        if let Some((site, runs)) = self.string_site(origin, lit)? {
            self.runs(lit, origin, site, &runs)
        } else {
            self.string(lit);
            self.ty(self.ast.exprs.get(origin).ty())
        }
    }

    /// String `lit` that literal `origin` made. The core has its encoding,
    /// what is written of it and where the made parts are; the component has
    /// those and the array type, which holds the length of the whole.
    fn runs(&mut self, lit: StringLitId, origin: ExprId, site: Site, runs: &[Run]) -> Written {
        let (encoding, _) = self.ast.strings.get(lit);
        self.out.byte(encoding as u8);
        self.count(runs.len());
        for Run { made, bytes } in runs {
            self.out.byte(u8::from(*made));
            if !made {
                self.out.text(bytes);
            }
        }
        self.masked(site, |w| {
            for Run { made, bytes } in runs {
                if *made {
                    w.out.text(bytes);
                }
            }
            w.ty(w.ast.exprs.get(origin).ty())
        })
    }

    /// The entity whose symbol an attribute names. The string is not
    /// written: under the edit's map the same entity has another symbol.
    pub(super) fn symbol_name(&mut self, name: StringLitId) -> Written {
        let (_, bytes) = self.ast.strings.get(name);
        let Some(Symbol { decl, variant }) = self.names.sites.symbol(bytes) else {
            return Err(UnknownReason::SymbolNameString);
        };
        self.out.byte(match variant {
            None => 0,
            Some(Structor::Complete) => 1,
            Some(Structor::Base) => 2,
            Some(Structor::Deleting) => 3,
        });
        self.decl_ref(decl)
    }
}
