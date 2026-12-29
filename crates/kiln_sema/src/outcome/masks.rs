//! Masks: the values at sites that a record of the compiler identifies as
//! made from a source position, from a name or from written tokens go to a
//! component of their own, and `core` holds a marker of the site. Also the
//! strings that name a symbol, which are resolved to its entity.

use kiln_abi::mangle::Structor;
use kiln_abi::unit_symbols::{Compiler, Role, Subject, unit_symbols};
use kiln_ast::builtin_literals::BuiltinMacro;
use kiln_ast::consts::{PtrBase, Scalar};
use kiln_ast::expr::{
    ExprKind, ExprNode, PredefinedKind, SourceLocValues, SrcLocRole, StringMaker,
};
use kiln_ast::ids::StringLitId;
use kiln_ast::{Ast, ConstValueId, DeclId, ExprId};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager};

use super::expr::meaning_flags;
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
        };
        [tag::MASK, kind, detail]
    }

    const fn component(self) -> Component {
        match self {
            Self::Line
            | Self::Column
            | Self::Location
            | Self::SourceLoc(SrcLocRole::File | SrcLocRole::FileName)
            | Self::Macro(_) => Component::Position,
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
        let OutcomeConfig { literal_table } = cfg;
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
    /// it. A literal of several pieces is one value: it is masked whole.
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
                self.header(n)?;
                self.masked(site, |w| w.node_words(n))
            }
            None => self.node(n),
        }
    }

    pub(super) fn string_literal(&mut self, e: ExprId, n: &ExprNode) -> Written {
        match self.names.sites.string(e)? {
            Some(site) => self.masked_string(n, site, e),
            None => self.node(n),
        }
    }

    /// `__func__` and the like: the kind, and the string.
    pub(super) fn predefined(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let x = &self.ast.exprs;
        let Some(name) = x.predefined_name(e) else {
            return Err(UnknownReason::ErrorNode);
        };
        self.masked_string(n, Site::Predefined(x.predefined_kind(e)), name)
    }

    /// The expression `n` whose value is the string of literal `lit`: the
    /// header without the array type in the core.
    fn masked_string(&mut self, n: &ExprNode, site: Site, lit: ExprId) -> Written {
        self.out.bytes(&[tag::EXPR, n.kind() as u8, meaning_flags(n), n.aux()]);
        let s = self.ast.exprs.string_lit(lit);
        self.masked(site, |w| w.string_object(s, lit))
    }

    /// The object of string `lit` that literal `origin` made, for a pointer
    /// into it.
    pub(super) fn pointee_string(&mut self, lit: StringLitId, origin: ExprId) -> Written {
        match self.names.sites.string(origin)? {
            Some(site) => self.masked(site, |w| w.string_object(lit, origin)),
            None => self.string_object(lit, origin),
        }
    }

    fn string_object(&mut self, lit: StringLitId, origin: ExprId) -> Written {
        self.string(lit);
        self.ty(self.ast.exprs.get(origin).ty())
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
