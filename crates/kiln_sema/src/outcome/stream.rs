//! The tagged, self-delimiting byte stream of a row and the walk that
//! writes it: an explicit work stack, header words by their role in
//! `kiln_ast::roles`.

use kiln_ast::decl::BaseSpec;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{ListId, RawId, StringLitId};
use kiln_ast::roles::{PARSE_INDEX_VALUES, Role, Words};
use kiln_ast::stmt::StmtKind;
use kiln_ast::{Ast, DeclId, ExprId, QualType, StmtId};
use kiln_source::fx::FxHashSet;
use kiln_source::symbol::Symbol;

use super::expr::Uses;
use super::local::{Locals, holder};
use super::masks::Masks;
use super::names::Names;
use super::queries::Queries;
use super::trace::StreamNode;
use super::{Uncovered, UnknownReason};

/// Item tags: the first byte of every item (spec/sema.md "Outcome digest",
/// the tag table).
pub(super) mod tag {
    pub(in crate::outcome) const NONE: u8 = 0;
    pub(in crate::outcome) const EXPR: u8 = 1;
    pub(in crate::outcome) const STMT: u8 = 2;
    pub(in crate::outcome) const TYPE: u8 = 3;
    pub(in crate::outcome) const ENTITY: u8 = 4;
    pub(in crate::outcome) const LOCAL: u8 = 5;
    pub(in crate::outcome) const LABEL: u8 = 6;
    pub(in crate::outcome) const FIELD: u8 = 7;
    pub(in crate::outcome) const ENUMERATOR: u8 = 8;
    pub(in crate::outcome) const LIST: u8 = 9;
    pub(in crate::outcome) const TEXT: u8 = 10;
    pub(in crate::outcome) const INT: u8 = 11;
    pub(in crate::outcome) const BOOL: u8 = 12;
    pub(in crate::outcome) const ATTR: u8 = 13;
    pub(in crate::outcome) const VARIABLE: u8 = 14;
    pub(in crate::outcome) const PARAMETER: u8 = 15;
    pub(in crate::outcome) const FUNCTION: u8 = 16;
    pub(in crate::outcome) const CTOR_INIT: u8 = 17;
    pub(in crate::outcome) const RESULT: u8 = 18;
    pub(in crate::outcome) const OPAQUE: u8 = 19;
    pub(in crate::outcome) const OPAQUE_AGAIN: u8 = 20;
    pub(in crate::outcome) const WORD: u8 = 21;
    pub(in crate::outcome) const EVALUATION: u8 = 22;
    // Stored values.
    pub(in crate::outcome) const FLOAT: u8 = 32;
    pub(in crate::outcome) const NULL: u8 = 33;
    pub(in crate::outcome) const POINTER: u8 = 34;
    pub(in crate::outcome) const MEMBER_POINTER: u8 = 35;
    pub(in crate::outcome) const AGGREGATE: u8 = 36;
    pub(in crate::outcome) const OBJECT: u8 = 37;
    pub(in crate::outcome) const OBJECT_AGAIN: u8 = 38;
    pub(in crate::outcome) const ARRAY_VALUE_TYPE: u8 = 42;
    // Default arguments and default member initializers.
    pub(in crate::outcome) const SHARED: u8 = 39;
    pub(in crate::outcome) const AT_USE: u8 = 40;
    /// In place of a value that is in a component beside the core.
    pub(in crate::outcome) const MASK: u8 = 41;
    // Items of the unit, never in a row's stream.
    pub(in crate::outcome) const UNIT_ASM: u8 = 128;
    pub(in crate::outcome) const UNIT_ALIAS: u8 = 129;
    pub(in crate::outcome) const UNIT_LIBRARY: u8 = 130;
    pub(in crate::outcome) const CLASS: u8 = 64;
    pub(in crate::outcome) const MEMBER_FIELD: u8 = 65;
    pub(in crate::outcome) const MEMBER_FUNCTION: u8 = 66;
    pub(in crate::outcome) const ANONYMOUS: u8 = 67;
    pub(in crate::outcome) const PATH: u8 = 68;
    pub(in crate::outcome) const ENUMERATION: u8 = 69;
    pub(in crate::outcome) const VARIABLE_ROW: u8 = 70;
    pub(in crate::outcome) const MEMBER_INIT: u8 = 71;
    pub(in crate::outcome) const DECLARED: u8 = 72;
    pub(in crate::outcome) const ALLOCATION: u8 = 73;
    pub(in crate::outcome) const UNIT_PRAGMA: u8 = 131;
}

/// Either the item was written whole, or the row is unknown.
pub(super) type Written = Result<(), UnknownReason>;

/// The reason for a construct the walker does not cover.
pub(super) const fn not_covered(what: Uncovered) -> UnknownReason {
    UnknownReason::NotCovered(what)
}

/// The reason for a named fact the walker does not cover.
pub(super) const fn fact(what: &'static str) -> UnknownReason {
    UnknownReason::NotCovered(Uncovered::Fact(what))
}

/// The id a word that must hold one names. An id is never 0, and making
/// one of 0 would panic.
pub(super) fn id<T: RawId>(word: u32) -> Result<T, UnknownReason> {
    T::from_raw(word).ok_or(UnknownReason::ErrorNode)
}

/// 128-bit FNV-1a over the stream's bytes.
#[derive(Clone, Debug)]
pub(super) struct Stream {
    hash: u128,
    /// The bytes themselves and the nodes that wrote them, for the first
    /// difference of two rows. Off for a digest; no byte depends on it.
    side: Option<Box<SideIndex>>,
}

/// What an indexed [`Stream`] keeps.
#[derive(Clone, Debug, Default)]
pub(super) struct SideIndex {
    pub(super) bytes: Vec<u8>,
    /// The nodes in the order of their first byte.
    pub(super) nodes: Vec<IndexedNode>,
}

/// A node whose first byte is at `offset`, or an end of the nodes before it.
#[derive(Clone, Copy, Debug)]
pub(super) struct IndexedNode {
    pub(super) offset: usize,
    /// The items deferred when the node was taken up, itself included; 0
    /// for the row's own entity. Every item written for the node sees at
    /// least as many, the next one after it fewer.
    pub(super) depth: usize,
    /// `None`: what follows is not of the node written last, but of the
    /// one around it: a child that is absent, or what the row's entity
    /// writes after its children.
    pub(super) node: Option<StreamNode>,
}

impl Stream {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

    pub(super) const fn new() -> Self {
        Self { hash: Self::OFFSET, side: None }
    }

    /// A stream that keeps its bytes and its nodes.
    pub(super) fn indexed() -> Self {
        Self { hash: Self::OFFSET, side: Some(Box::default()) }
    }

    /// `node` writes the next byte ([`IndexedNode::node`]).
    fn at(&mut self, node: Option<StreamNode>, depth: usize) {
        if let Some(side) = &mut self.side {
            side.nodes.push(IndexedNode { offset: side.bytes.len(), depth, node });
        }
    }

    /// The side index of an [`Stream::indexed`] stream.
    pub(super) fn into_side(self) -> SideIndex {
        self.side.map_or_else(SideIndex::default, |s| *s)
    }

    pub(super) fn bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.hash = (self.hash ^ u128::from(b)).wrapping_mul(Self::PRIME);
        }
        if let Some(side) = &mut self.side {
            side.bytes.extend_from_slice(bytes);
        }
    }

    pub(super) fn byte(&mut self, b: u8) {
        self.bytes(&[b]);
    }

    pub(super) fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }

    pub(super) fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }

    pub(super) fn u128(&mut self, v: u128) {
        self.bytes(&v.to_le_bytes());
    }

    /// A length, then as many bytes.
    pub(super) fn text(&mut self, bytes: &[u8]) {
        self.byte(tag::TEXT);
        self.u64(bytes.len() as u64);
        self.bytes(bytes);
    }

    pub(super) const fn finish(&self) -> u128 {
        self.hash
    }
}

/// The digest of one byte string.
pub(super) fn digest(bytes: &[u8]) -> u128 {
    let mut s = Stream::new();
    s.bytes(bytes);
    s.finish()
}

/// One deferred item of the walk.
#[derive(Clone, Copy, Debug)]
pub(super) enum Work {
    Expr(ExprId),
    OptExpr(Option<ExprId>),
    Stmt(StmtId),
    OptStmt(Option<StmtId>),
    /// A declaration met in a statement.
    Local(DeclId),
    OptLocal(Option<DeclId>),
    /// A reference to a declaration.
    Ref(DeclId),
    /// The end of a default argument or default member initializer written
    /// at its use, and the use with source-location values around it.
    EndUse(Option<ExprId>),
    /// The end of one that is a stream of its own.
    EndShared,
    /// What follows up to [`Work::Emitted`] is never emitted: it is
    /// written, and what it names is not live by it.
    Discarded,
    Emitted,
}

impl Work {
    /// The node the item writes: none for an absent child.
    fn node(self) -> Option<StreamNode> {
        match self {
            Self::Expr(e) => Some(StreamNode::Expr(e)),
            Self::OptExpr(e) => e.map(StreamNode::Expr),
            Self::Stmt(s) => Some(StreamNode::Stmt(s)),
            Self::OptStmt(s) => s.map(StreamNode::Stmt),
            Self::Local(d) | Self::Ref(d) => Some(StreamNode::Decl(d)),
            Self::OptLocal(d) => d.map(StreamNode::Decl),
            // The end of a tree writes for the use around it; the others
            // write nothing.
            Self::EndUse(_) | Self::EndShared | Self::Discarded | Self::Emitted => None,
        }
    }
}

/// The walk over one row's definition.
#[derive(Debug)]
pub(super) struct Walker<'a, 'n> {
    pub(super) ast: &'a Ast,
    pub(super) queries: &'n Queries<'a>,
    pub(super) names: &'n mut Names<'a>,
    /// The stream written now: the core's, or inside `Walker::masked` a
    /// component's.
    pub(super) out: Stream,
    pub(super) masks: Masks,
    pub(super) locals: Locals,
    /// The row's own entity.
    pub(super) owner: DeclId,
    /// The entities the row makes live, by first declaration.
    pub(super) refs: Vec<DeclId>,
    /// The definitions inside functions and initializers that the row's
    /// stream holds, also through the digest of a shared default argument or
    /// default member initializer.
    pub(super) defined: Vec<DeclId>,
    pub(super) uses: Uses,
    /// How many discarded statements are open.
    pub(super) discarded: u32,
    /// The types whose classes are in `refs`, and whether a discarded
    /// statement named them.
    pub(super) reached_types: FxHashSet<(QualType, bool)>,
    /// The string that the last array-to-pointer conversion written applies
    /// to (`Walker::string_under`).
    pub(super) decayed: Option<ExprId>,
    stack: Vec<Work>,
}

impl<'a, 'n> Walker<'a, 'n> {
    pub(super) fn new(queries: &'n Queries<'a>, names: &'n mut Names<'a>, owner: DeclId) -> Self {
        let ast = queries.ast();
        Self {
            ast,
            queries,
            names,
            out: Stream::new(),
            masks: Masks::default(),
            locals: Locals::for_row(ast, owner),
            owner,
            refs: Vec::new(),
            defined: Vec::new(),
            uses: Uses::default(),
            discarded: 0,
            reached_types: FxHashSet::default(),
            decayed: None,
            stack: Vec::new(),
        }
    }

    /// The walker over the same row that keeps the side index.
    pub(super) fn indexed(mut self) -> Self {
        self.out = Stream::indexed();
        self.out.at(Some(StreamNode::Decl(self.owner)), 0);
        self
    }

    /// Defers `items`, the first to be written first, before everything
    /// deferred earlier.
    pub(super) fn defer(&mut self, items: &[Work]) {
        self.stack.extend(items.iter().rev());
    }

    /// Defers the statements of `list`, after its length.
    pub(super) fn stmts(&mut self, list: ListId) {
        self.count(self.ast.lists.len(list));
        self.stack
            .extend(self.ast.lists.get(list).iter().rev().map(|&w| Work::Stmt(StmtId::new(w))));
    }

    /// Writes everything deferred.
    pub(super) fn run(&mut self) -> Written {
        while let Some(w) = self.stack.pop() {
            self.out.at(w.node(), self.stack.len() + 1);
            match w {
                Work::Expr(e) | Work::OptExpr(Some(e)) => self.expr(e)?,
                Work::Stmt(s) | Work::OptStmt(Some(s)) => self.stmt(s)?,
                Work::Local(d) | Work::OptLocal(Some(d)) => self.local_decl(d)?,
                Work::Ref(d) => self.decl_ref(d)?,
                Work::EndUse(located) => self.end_use(located),
                Work::EndShared => self.end_shared()?,
                Work::Discarded => self.discarded += 1,
                Work::Emitted => self.discarded -= 1,
                Work::OptExpr(None) | Work::OptStmt(None) | Work::OptLocal(None) => self.none(),
            }
        }
        self.out.at(None, 0);
        Ok(())
    }

    pub(super) fn none(&mut self) {
        self.out.byte(tag::NONE);
    }

    /// The length of a list whose items follow.
    pub(super) fn count(&mut self, n: usize) {
        self.out.byte(tag::LIST);
        self.out.u64(n as u64);
    }

    /// The header of an expression: kind, the flags that mean something,
    /// type.
    pub(super) fn expr_header(&mut self, kind: ExprKind, flags: u8, ty: QualType) -> Written {
        self.out.bytes(&[tag::EXPR, kind as u8, flags]);
        self.ty(ty)
    }

    /// The header of a statement.
    pub(super) fn stmt_header(&mut self, kind: StmtKind) {
        self.out.bytes(&[tag::STMT, kind as u8]);
    }

    pub(super) const fn is_discarded(&self) -> bool {
        self.discarded != 0
    }

    /// The row makes `d`'s entity live.
    pub(super) fn reach(&mut self, d: DeclId) {
        if self.is_discarded() {
            return;
        }
        // What is written in a function has no row. A row that names it
        // from outside depends on the one it is written in.
        if let Some(d) = holder(self.queries.emit, d) {
            self.refs.push(d);
        }
    }

    /// A type, by its key. The classes and enumerations in it are live.
    pub(super) fn ty(&mut self, q: QualType) -> Written {
        self.reach_type(q);
        self.name_type(q)
    }

    /// A type, by the key of its canonical type and what only the type as
    /// written holds. An anonymous class has no key, and is written by where
    /// it is.
    pub(super) fn name_type(&mut self, q: QualType) -> Written {
        if let Some(inner) = self.anonymous_class(q) {
            let (class, path) = self.anonymous_path(inner)?;
            self.out.bytes(&[tag::ANONYMOUS, self.ast.types.canonical(q).quals_bits()]);
            return self.path(class, &path);
        }
        match self.names.type_key(q) {
            Ok(k) => {
                let facts = self.names.written_facts(q)?;
                self.out.byte(tag::TYPE);
                self.out.u128(k);
                self.out.byte(u8::from(facts.is_some()));
                if let Some(f) = facts {
                    self.out.u128(f);
                }
                Ok(())
            }
            Err(r) => {
                let d = self.names.named_tag(q).unwrap_or(self.owner);
                Err(UnknownReason::RefersToUnkeyable(d, r))
            }
        }
    }

    pub(super) fn opt_ty(&mut self, q: Option<QualType>) -> Written {
        if let Some(q) = q {
            self.ty(q)
        } else {
            self.none();
            Ok(())
        }
    }

    pub(super) fn asm_string(&mut self, s: StringLitId) -> Written {
        self.names.check_asm_text(self.ast.strings.bytes(s))?;
        self.string(s);
        Ok(())
    }

    pub(super) fn string(&mut self, s: StringLitId) {
        let (encoding, bytes) = self.ast.strings.get(s);
        self.out.byte(encoding as u8);
        self.out.text(bytes);
    }

    pub(super) fn symbol(&mut self, s: Symbol) {
        self.out.text(self.ast.symbols().as_str(s).as_bytes());
    }

    /// The header words `items` of one node, each by its role. Expressions
    /// and statements in them are deferred, in the order of the words.
    pub(super) fn words(&mut self, n: Words, items: &[(&'static Role, u32)]) -> Written {
        let mut kids = Vec::new();
        for &(role, w) in items {
            self.word(role, n, w, &mut kids)?;
        }
        self.stack.extend(kids.into_iter().rev());
        Ok(())
    }

    fn raw(&mut self, w: u32) {
        self.out.byte(tag::WORD);
        self.out.u32(w);
    }

    fn word(&mut self, role: &Role, n: Words, w: u32, kids: &mut Vec<Work>) -> Written {
        match *role.resolve(n) {
            // Nothing is stored, or a location.
            Role::Zero | Role::Loc => {}
            Role::Expr => kids.push(Work::Expr(id(w)?)),
            Role::Stmt => kids.push(Work::Stmt(id(w)?)),
            Role::Decl => self.decl_ref(id(w)?)?,
            Role::Attr => self.attr(id(w)?)?,
            Role::Type => match QualType::from_raw(w) {
                Some(q) => self.ty(q)?,
                None => return Err(UnknownReason::ErrorNode),
            },
            Role::TypeId => return Err(fact("TypeId word")),
            Role::Profile => return Err(UnknownReason::ErrorNode),
            Role::Nns => return Err(fact("Nns word")),
            Role::ArgList => return Err(fact("ArgList word")),
            Role::TemplateName => return Err(fact("TemplateName word")),
            Role::Symbol => self.symbol(Symbol::from_index(w)),
            Role::DeclName => return Err(fact("DeclName word")),
            Role::StringLit => self.string(id(w)?),
            Role::ConstValue => self.value(id(w)?)?,
            Role::BaseSpec => self.base_step(w)?,
            Role::Reflection => return Err(UnknownReason::Reflection),
            Role::Lambda => return Err(fact("Lambda word")),
            Role::Annotation => return Err(fact("Annotation word")),
            Role::Value(name) if PARSE_INDEX_VALUES.contains(&name) => return Err(fact(name)),
            Role::Builtin | Role::Enum { ty: _, max: _ } | Role::Bool | Role::Value(_) => {
                self.raw(w);
            }
            // The fields are flags, small codes and counts.
            Role::Bits(_) => self.raw(w),
            Role::Opt(inner) => {
                if w == 0 {
                    self.none();
                } else {
                    self.word(inner, n, w, kids)?;
                }
            }
            Role::List(inner) => {
                let ast = self.ast;
                let list = ast.lists.get(id(w)?);
                self.count(list.len());
                for &x in list {
                    self.word(inner, n, x, kids)?;
                }
            }
            Role::Side(name) | Role::Record(name) => return Err(fact(name)),
            Role::Cond { when: _, then: _, otherwise: _ } => {
                return Err(fact("unresolved role"));
            }
        }
        Ok(())
    }

    /// One step of a cast's path: the base and whether it is virtual, which
    /// is what code generation reads of it. The number `w` counts the bases
    /// of the unit and is not written.
    fn base_step(&mut self, w: u32) -> Written {
        // Location: the specifier's. The access was checked where the cast
        // was made, and no code depends on it. An expansion is a pattern's:
        // the bases of an instantiated class have none left.
        let BaseSpec { ty, loc: _, is_virtual, access: _, pack_expansion } =
            *self.ast.decls.base_spec(w);
        if pack_expansion {
            return Err(UnknownReason::ErrorNode);
        }
        self.ty(ty)?;
        self.out.byte(u8::from(is_virtual));
        Ok(())
    }
}
