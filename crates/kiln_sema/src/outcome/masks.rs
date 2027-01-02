//! Masks: the values at sites that a record of the compiler identifies as
//! made from a source position, from a name or from written tokens go to a
//! component of their own, and `core` holds a marker of the site. Also the
//! strings that name a symbol, resolved to its entity when present.

use kiln_abi::mangle::Structor;
use kiln_abi::unit_symbols::{Compiler, Role, Subject, unit_symbols};
use kiln_ast::attr::AttrKind;
use kiln_ast::builtin_literals::{PlaceMacro, Shape, TokenClass};
use kiln_ast::consts::{PtrBase, Scalar};
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{
    CastKind, ExprKind, ExprNode, PredefinedKind, SourceLocValues, SrcLocRole, StringMaker, UnaryOp,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// A token whose bytes are a function of one place macro's value, and
    /// which function.
    Place(PlaceMacro, Shape),
    /// Another literal the preprocessor made.
    Spelled,
    /// The file and line that code generation writes beside an `annotate`
    /// attribute.
    Annotation,
    /// The line and column of a contract assertion.
    ContractPlace,
    /// The `!srcloc` of a call of a function with `error` or `warning`.
    Call,
}

/// The code units that a place's piece of a string literal gives the string,
/// or that adjacent pieces of spelled text do, or adjacent ones that are in
/// the core (`site` is `None`).
#[derive(Debug)]
struct Run {
    site: Option<Site>,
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
            Self::Place(k, shape) => (6, (k as u8) << 2 | shape as u8),
            Self::Spelled => (7, 0),
            Self::Annotation => (8, 0),
            // 9 was the `!srcloc` of an `asm` statement, which the digest no
            // longer writes. The number is retired: no site takes it again.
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
            | Self::Place(_, _)
            | Self::Annotation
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
#[derive(Debug)]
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
    pub(super) const fn digest(&self, core: &Stream) -> Digest {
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
    /// for an ambiguous symbol or a spelling reserved by a declaration.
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
        let literal_table = cfg.literal_table;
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

    /// The site of the token at `loc` of a literal node of kind `node`;
    /// `None` when it is in the core. With the table that is every token
    /// but the recorded ones that are a place or spelled text: one that the
    /// preprocessor made and did not record is in the core.
    fn token(&self, loc: Loc, node: ExprKind) -> Option<Site> {
        if !self.literal_table {
            return self.in_scratch(loc).then_some(Site::Spelled);
        }
        match self.ast.builtin_literals.token(loc)?.class() {
            TokenClass::Place(k, shape) => fits(node, k, shape).then_some(Site::Place(k, shape)),
            TokenClass::Text => (node == ExprKind::StringLiteral
                || node == ExprKind::CharacterLiteral)
                .then_some(Site::Spelled),
            TokenClass::Core => None,
        }
    }

    /// The string `lit` that literal `e` made, as runs; `None` when all of
    /// it is in the core.
    fn string(&self, e: ExprId, lit: StringLitId) -> Result<Option<Vec<Run>>, UnknownReason> {
        match self.ast.exprs.string_maker(e) {
            Some(StringMaker::Reflection) => Err(UnknownReason::Reflection),
            // The declaration is where the string was made: its name is in
            // the string.
            Some(StringMaker::SourceLoc { role, decl: _ }) => {
                Ok(Some(self.whole(Site::SourceLoc(role), lit)))
            }
            Some(StringMaker::ContractSite) => Ok(Some(self.whole(Site::Contract, lit))),
            None => Ok(self.runs(e, lit)),
        }
    }

    /// The string `lit`, all of it from `site`.
    fn whole(&self, site: Site, lit: StringLitId) -> Vec<Run> {
        vec![Run { site: Some(site), bytes: self.ast.strings.bytes(lit).to_vec() }]
    }

    /// The runs of string literal `e`, whose string is `lit`: each piece is
    /// read again where it is spelled. `None` when no piece is a site, or
    /// when the pieces do not give the string that is stored, as one with a
    /// trigraph does: then no piece is known to be the made one.
    fn runs(&self, e: ExprId, lit: StringLitId) -> Option<Vec<Run>> {
        let token = |l| self.token(l, ExprKind::StringLiteral);
        if !self.ast.string_token_locs(e).any(|l| token(l).is_some()) {
            return None;
        }
        let (encoding, stored) = self.ast.strings.get(lit);
        let mut runs: Vec<Run> = Vec::new();
        for loc in self.ast.string_token_locs(e) {
            let bytes = self.piece(loc, encoding)?;
            let site = token(loc);
            // How text is split is spelling. How many places there are is
            // not.
            let joins = site.is_none_or(|s| s == Site::Spelled);
            match runs.last_mut() {
                Some(last) if joins && last.site == site => last.bytes.extend(bytes),
                Some(_) | None => runs.push(Run { site, bytes }),
            }
        }
        runs.iter().flat_map(|r| &r.bytes).eq(stored).then_some(runs)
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

    /// Only a missing key can be the spelling of an external weak target.
    fn symbols(&mut self) -> &FxHashMap<Box<[u8]>, Option<Symbol>> {
        let ast = self.ast;
        self.symbols.get_or_insert_with(|| symbols(ast))
    }
}

/// Whether a token of this shape of place `k` can be one of a literal node of
/// kind `node`: a number is only a place's own value, every other shape is a
/// string.
fn fits(node: ExprKind, k: PlaceMacro, shape: Shape) -> bool {
    let number = match k {
        PlaceMacro::Line | PlaceMacro::IncludeLevel => true,
        PlaceMacro::File | PlaceMacro::FileName | PlaceMacro::BaseFile => false,
    };
    match shape {
        Shape::Raw if number => node == ExprKind::IntegerLiteral,
        Shape::PrefixRaw if number => false,
        Shape::Raw | Shape::Str | Shape::PrefixRaw | Shape::PrefixStr => {
            node == ExprKind::StringLiteral
        }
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
    // The listing can omit even a definition (for example, an alias).
    // Reserve potential plain names without disturbing a resolved symbol.
    // This costs one walk per unit with weak references, not one per use.
    if ast.attrs.has_kind(AttrKind::WEAKREF) {
        for d in ast.decls.ids() {
            let node = ast.decls.get(d);
            if !node.kind().is_function()
                && !matches!(node.kind(), DeclKind::Var | DeclKind::VarTemplateSpecialization)
            {
                continue;
            }
            // A C++ function p() has symbol _Z1pv and leaves p available.
            if let Some(id) = node.name().as_ident()
                && kiln_abi::mangle::is_unmangled(ast, d)
            {
                out.entry(ast.symbols().as_str(id).as_bytes().into()).or_insert(None);
            }
            if let Some(label) = kiln_abi::mangle::asm_label(ast, d) {
                // LLVM strips the no-prefix marker at emission.
                let name = label.strip_prefix('\x01').unwrap_or(&label);
                out.entry(name.as_bytes().into()).or_insert(None);
            }
        }
    }
    out
}

/// A mangled name can denote a static local or another unlisted entity.
/// A regcall alias can acquire a prefix even with C linkage. Exclude
/// that prefix as well as mangled names and compiler-generated suffixes.
fn plain_target(bytes: &[u8]) -> bool {
    bytes.is_ascii()
        && !bytes.starts_with(b"_Z")
        && !bytes.starts_with(b"__regcall")
        && std::str::from_utf8(bytes).is_ok_and(kiln_lex::is_identifier)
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
        self.call_node(e, n)
    }

    /// The digest of what is written so far.
    pub(super) const fn digest(&self) -> Digest {
        self.masks.digest(&self.out)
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
        match self.names.sites.token(n.loc(), n.kind()) {
            Some(site) => {
                self.header(e, n)?;
                self.masked(site, |w| w.node_words(n))
            }
            None => self.node(e, n),
        }
    }

    pub(super) fn string_literal(&mut self, e: ExprId, n: &ExprNode) -> Written {
        match self.names.sites.string(e, self.ast.exprs.string_lit(e))? {
            Some(runs) => self.masked_string(e, n, e, &runs),
            None => self.node(e, n),
        }
    }

    /// `__func__` and the like: the kind, and the string.
    pub(super) fn predefined(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let x = &self.ast.exprs;
        let Some(name) = x.predefined_name(e) else {
            return Err(UnknownReason::ErrorNode);
        };
        let site = Site::Predefined(x.predefined_kind(e));
        let runs = self.names.sites.whole(site, x.string_lit(name));
        self.masked_string(e, n, name, &runs)
    }

    /// `__extension__` or a cast, whose operand is evaluated. Where it only
    /// passes a masked string on, its type is the string's and holds the
    /// length: the marker stands for it, and the component has it with the
    /// string.
    pub(super) fn wrapper(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let x = &self.ast.exprs;
        if n.kind().is_cast() && x.cast_kind(e) == CastKind::ArrayToPointerDecay {
            self.decayed = self.string_under(x.operand(e));
        }
        let Some(site) = self.passed_on(e, n)? else { return self.node(e, n) };
        if self.names.written_facts(n.ty())?.is_some() {
            // The type says more than the length.
            return self.node(e, n);
        }
        self.out.bytes(&[tag::EXPR, n.kind() as u8, self.meaning_flags(e, n)]);
        self.out.bytes(&site.marker());
        self.node_words(n)
    }

    /// The first site of the string that `e` passes on with its array type.
    fn passed_on(&self, e: ExprId, n: &ExprNode) -> Result<Option<Site>, UnknownReason> {
        let x = &self.ast.exprs;
        if self.ast.types.canonical_kind(n.ty()) != TypeKind::ConstantArray {
            return Ok(None);
        }
        let Some(string) = self.string_under(e) else { return Ok(None) };
        if x.get(string).kind() == ExprKind::PredefinedExpr {
            return Ok(Some(Site::Predefined(x.predefined_kind(string))));
        }
        let runs = self.names.sites.string(string, x.string_lit(string))?;
        Ok(runs.and_then(|runs| runs.iter().find_map(|r| r.site)))
    }

    /// The string literal or `PredefinedExpr` that `e` is, itself or through
    /// parentheses, `__extension__` and casts that all have its type.
    fn string_under(&self, e: ExprId) -> Option<ExprId> {
        let x = &self.ast.exprs;
        let types = &self.ast.types;
        let ty = types.canonical(x.get(e).ty());
        let mut e = e;
        loop {
            let n = x.get(e);
            let kind = n.kind();
            if types.canonical(n.ty()) != ty {
                return None;
            }
            if kind == ExprKind::StringLiteral || kind == ExprKind::PredefinedExpr {
                return Some(e);
            }
            let through = kind == ExprKind::ParenExpr
                || kind.is_cast()
                || (kind == ExprKind::UnaryOperator && x.unary_op(e) == UnaryOp::Extension);
            if !through {
                return None;
            }
            e = x.operand(e);
        }
    }

    /// The expression `e` whose value is the string of literal `lit`: the
    /// header without the array type, whose bound follows. It is left out
    /// only where the string becomes a pointer: nothing there takes the
    /// array's size, and the parts give the string's length. Everywhere else
    /// the bound can be that of an array which the string initializes.
    fn masked_string(&mut self, e: ExprId, n: &ExprNode, lit: ExprId, runs: &[Run]) -> Written {
        self.out.bytes(&[tag::EXPR, n.kind() as u8, self.meaning_flags(e, n), n.aux()]);
        let ty = self.ast.exprs.get(lit).ty();
        let bound = if self.decayed == Some(e) { None } else { self.ast.types.array_size(ty) };
        self.runs(self.ast.exprs.string_lit(lit), lit, bound, runs)
    }

    /// The object of string `lit` that literal `origin` made, for a pointer
    /// into it. The parts give the length of the string, so a bound that is
    /// just that is not written.
    pub(super) fn pointee_string(&mut self, lit: StringLitId, origin: ExprId) -> Written {
        if let Some(runs) = self.names.sites.string(origin, lit)? {
            let ast = self.ast;
            let (encoding, stored) = ast.strings.get(lit);
            let own = (stored.len() / encoding.unit_bytes() as usize) as u64 + 1;
            // A stored pointer cannot reach a longer array today. Keep its
            // bound if that ever changes, so distinct arrays stay distinct.
            let bound = ast.types.array_size(ast.exprs.get(origin).ty()).filter(|&n| n != own);
            self.runs(lit, origin, bound, &runs)
        } else {
            self.string(lit);
            self.ty(self.ast.exprs.get(origin).ty())
        }
    }

    /// String `lit` that literal `origin` made. The core has its encoding,
    /// the type of its elements, the array's `bound` if it says more than the
    /// parts, what is written of the string and a marker where a made part
    /// is, whose component has the text.
    fn runs(
        &mut self,
        lit: StringLitId,
        origin: ExprId,
        bound: Option<u64>,
        runs: &[Run],
    ) -> Written {
        let ast = self.ast;
        let (encoding, _) = ast.strings.get(lit);
        self.out.byte(encoding as u8);
        let ty = ast.exprs.get(origin).ty();
        let Some(element) = ast.types.element(ty) else { return Err(UnknownReason::ErrorNode) };
        self.ty(element)?;
        match bound {
            Some(bound) => {
                self.out.byte(1);
                self.out.u64(bound);
            }
            None => self.none(),
        }
        self.count(runs.len());
        for Run { site, bytes } in runs {
            match *site {
                None => self.out.text(bytes),
                Some(site) => self.masked(site, |w| {
                    w.out.text(bytes);
                    Ok(())
                })?,
            }
        }
        Ok(())
    }

    /// Write the entity when the unit names one: its symbol can change
    /// under the edit. Only a weak reference can stand for an absent target.
    pub(super) fn symbol_name(&mut self, name: StringLitId, weakref: bool) -> Written {
        let (_, bytes) = self.ast.strings.get(name);
        let Symbol { decl, variant } = match self.names.sites.symbols().get(bytes) {
            Some(Some(symbol)) => *symbol,
            None if weakref && plain_target(bytes) => {
                self.names.check_asm_text(bytes)?;
                self.out.byte(4);
                self.out.text(bytes);
                return Ok(());
            }
            Some(None) | None => return Err(UnknownReason::SymbolNameString),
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
