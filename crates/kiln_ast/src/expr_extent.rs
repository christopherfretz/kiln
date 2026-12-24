//! Written extents of expressions (spec/ast.md §21, WP-2327): the first
//! and the last token of an expression as written, exactly, or nothing.
//!
//! [`Ast::begin_loc`] and [`Ast::end_loc`] follow clang's `getBeginLoc` /
//! `getEndLoc`, which fall back to the node's own location when the tree
//! records no better one; a tooling client that moves an expression as
//! text cannot use a range one token short. [`WrittenExtents::get`] is
//! the same walk with every fallback that is not known to be exact
//! replaced by `None`, per kind (the table of §21.3).
//!
//! The extent is a pair of token locations, as the tree has them: either
//! may lie in a macro expansion. `kiln_lex::token_range` turns it into
//! bytes of one file, and a client that needs that guarantee reads
//! extents through `kiln_parse::ExprExtents`, which returns `None` for a
//! pair it does not map (§21.1).

use std::cell::RefCell;

use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Ast;
use crate::decl::DeclKind;
use crate::expr::{ExprFlags, ExprKind, UnaryOp};
use crate::ids::{DeclId, ExprId, LambdaId, StmtId};
use crate::lambda::CaptureKind;
use crate::names::{DeclNameKind, OverloadedOperator};
use crate::stmt::{ExpansionForm, StmtKind};

/// Bound on the operand walks (each step moves to a child; a tree is
/// finite, the bound only guards a malformed one).
const MAX_STEPS: u32 = 1 << 20;

/// Spine steps taken before lazily allocating a direction's memo table.
/// Single shallow queries (and trees with no deep chains) allocate no memo
/// memory at all.
const MEMO_SHALLOW: usize = 8;

const FIRST_KNOWN: u8 = 1 << 0;
const LAST_KNOWN: u8 = 1 << 1;
const WRITTEN_KNOWN: u8 = 1 << 2;

/// Lookup result in [`ExtentMemo`]: either not yet computed or a cached
/// `(Option<T>, dist)` where `dist` is the exact step distance to the leaf
/// (`u32::MAX` when the walk hit the step cutoff).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cached<T> {
    Miss,
    Hit(Option<T>, u32),
}

/// Sentinel distance stored for a node that hit the step cutoff (`None`).
const CUTOFF_DIST: u32 = u32::MAX;

/// Lazily allocated per-`ExprId` memo tables owned by [`WrittenExtents`]
/// (spec/ast.md §21.1, WP-3770).
///
/// Each direction (`first`, `last`, `written`) allocates its dense value and
/// distance tables (`len = ast.exprs.len()`) only when a walk in that
/// direction exceeds [`MEMO_SHALLOW`] steps:
/// - `state`: 1 byte/`ExprId` (`FIRST_KNOWN`, `LAST_KNOWN`, `WRITTEN_KNOWN`),
///   allocated when any direction spills;
/// - `first` + `first_dist`: 8 bytes/`ExprId` (`Loc::INVALID` encodes `None`);
/// - `last` + `last_dist`: 8 bytes/`ExprId` (`Loc::INVALID` encodes `None`);
/// - `written` + `written_dist`: 8 bytes/`ExprId` (`Option<ExprId>`).
///
/// Storing the step distance alongside each cached value keeps cutoff
/// behaviour identical between pre-order, reverse-order, and unmemoised walks.
#[derive(Default)]
struct ExtentMemo {
    state: Vec<u8>,
    first: Vec<Loc>,
    first_dist: Vec<u32>,
    last: Vec<Loc>,
    last_dist: Vec<u32>,
    written: Vec<Option<ExprId>>,
    written_dist: Vec<u32>,
}

impl ExtentMemo {
    #[inline]
    fn idx(e: ExprId) -> usize {
        (e.index() - 1) as usize
    }

    #[inline]
    fn has_first(&self) -> bool {
        !self.first.is_empty()
    }

    #[inline]
    fn has_last(&self) -> bool {
        !self.last.is_empty()
    }

    #[inline]
    fn has_written(&self) -> bool {
        !self.written.is_empty()
    }

    #[inline]
    fn get_first(&self, e: ExprId) -> Cached<Loc> {
        let i = Self::idx(e);
        if self.state.get(i).is_some_and(|&s| (s & FIRST_KNOWN) != 0)
            && let (Some(&l), Some(&d)) = (self.first.get(i), self.first_dist.get(i))
        {
            Cached::Hit(l.is_valid().then_some(l), d)
        } else {
            Cached::Miss
        }
    }

    #[inline]
    fn get_last(&self, e: ExprId) -> Cached<Loc> {
        let i = Self::idx(e);
        if self.state.get(i).is_some_and(|&s| (s & LAST_KNOWN) != 0)
            && let (Some(&l), Some(&d)) = (self.last.get(i), self.last_dist.get(i))
        {
            Cached::Hit(l.is_valid().then_some(l), d)
        } else {
            Cached::Miss
        }
    }

    #[inline]
    fn get_written(&self, e: ExprId) -> Cached<ExprId> {
        let i = Self::idx(e);
        if self.state.get(i).is_some_and(|&s| (s & WRITTEN_KNOWN) != 0)
            && let (Some(&w), Some(&d)) = (self.written.get(i), self.written_dist.get(i))
        {
            Cached::Hit(w, d)
        } else {
            Cached::Miss
        }
    }

    fn record_first(
        &mut self,
        path: &[ExprId],
        loc: Option<Loc>,
        tail_dist: u32,
        max_steps: u32,
        n: usize,
    ) -> Option<Loc> {
        if self.state.is_empty() {
            self.state.resize(n, 0);
        }
        if self.first.is_empty() {
            self.first.resize(n, Loc::INVALID);
            self.first_dist.resize(n, 0);
        }
        let valid_loc = loc.filter(|l| l.is_valid());
        let len = path.len();
        let mut root_ans = None;
        for (k, &e) in path.iter().enumerate() {
            let extra = u32::try_from(len - 1 - k).unwrap_or(CUTOFF_DIST);
            let d = if tail_dist == CUTOFF_DIST {
                CUTOFF_DIST
            } else {
                tail_dist.saturating_add(extra)
            };
            let (stored, stored_d) = if d < max_steps {
                (valid_loc.unwrap_or(Loc::INVALID), d)
            } else {
                (Loc::INVALID, CUTOFF_DIST)
            };
            if k == 0 {
                root_ans = stored.is_valid().then_some(stored);
            }
            let i = Self::idx(e);
            if let (Some(st), Some(slot), Some(ds)) =
                (self.state.get_mut(i), self.first.get_mut(i), self.first_dist.get_mut(i))
            {
                *st |= FIRST_KNOWN;
                *slot = stored;
                *ds = stored_d;
            }
        }
        root_ans
    }

    fn record_last(
        &mut self,
        path: &[ExprId],
        loc: Option<Loc>,
        tail_dist: u32,
        max_steps: u32,
        n: usize,
    ) -> Option<Loc> {
        if self.state.is_empty() {
            self.state.resize(n, 0);
        }
        if self.last.is_empty() {
            self.last.resize(n, Loc::INVALID);
            self.last_dist.resize(n, 0);
        }
        let valid_loc = loc.filter(|l| l.is_valid());
        let len = path.len();
        let mut root_ans = None;
        for (k, &e) in path.iter().enumerate() {
            let extra = u32::try_from(len - 1 - k).unwrap_or(CUTOFF_DIST);
            let d = if tail_dist == CUTOFF_DIST {
                CUTOFF_DIST
            } else {
                tail_dist.saturating_add(extra)
            };
            let (stored, stored_d) = if d < max_steps {
                (valid_loc.unwrap_or(Loc::INVALID), d)
            } else {
                (Loc::INVALID, CUTOFF_DIST)
            };
            if k == 0 {
                root_ans = stored.is_valid().then_some(stored);
            }
            let i = Self::idx(e);
            if let (Some(st), Some(slot), Some(ds)) =
                (self.state.get_mut(i), self.last.get_mut(i), self.last_dist.get_mut(i))
            {
                *st |= LAST_KNOWN;
                *slot = stored;
                *ds = stored_d;
            }
        }
        root_ans
    }

    fn record_written(
        &mut self,
        path: &[ExprId],
        node: Option<ExprId>,
        tail_dist: u32,
        max_steps: u32,
        n: usize,
    ) -> Option<ExprId> {
        if self.state.is_empty() {
            self.state.resize(n, 0);
        }
        if self.written.is_empty() {
            self.written.resize(n, None);
            self.written_dist.resize(n, 0);
        }
        let len = path.len();
        let mut root_ans = None;
        for (k, &e) in path.iter().enumerate() {
            let extra = u32::try_from(len - 1 - k).unwrap_or(CUTOFF_DIST);
            let d = if tail_dist == CUTOFF_DIST {
                CUTOFF_DIST
            } else {
                tail_dist.saturating_add(extra)
            };
            let (stored, stored_d) = if d < max_steps { (node, d) } else { (None, CUTOFF_DIST) };
            if k == 0 {
                root_ans = stored;
            }
            let i = Self::idx(e);
            if let (Some(st), Some(slot), Some(ds)) =
                (self.state.get_mut(i), self.written.get_mut(i), self.written_dist.get_mut(i))
            {
                *st |= WRITTEN_KNOWN;
                *slot = stored;
                *ds = stored_d;
            }
        }
        root_ans
    }

    #[cfg(test)]
    fn allocated_bytes(&self) -> usize {
        self.state.capacity() * size_of::<u8>()
            + self.first.capacity() * size_of::<Loc>()
            + self.first_dist.capacity() * size_of::<u32>()
            + self.last.capacity() * size_of::<Loc>()
            + self.last_dist.capacity() * size_of::<u32>()
            + self.written.capacity() * size_of::<Option<ExprId>>()
            + self.written_dist.capacity() * size_of::<u32>()
    }
}

/// The written extents of a finished tree's expressions (spec/ast.md
/// §21): the tree, the nodes it holds that stand for nothing written
/// although their kind is written elsewhere (the initializers of implicit
/// lambda captures, synthesized rewritten-comparison `0` operands,
/// expansion-statement synthesized expressions), and the semantic-form
/// operators of `CXXRewrittenBinaryOperator`s mapped to their enclosing
/// rewritten expression, found once when the view is made, and a lazily
/// allocated spine-walk memo keeping all-nodes extent passes O(n).
///
/// The memo uses interior mutability (`RefCell`) inside the view rather
/// than on [`Ast`], so [`Ast`] stays `Send + Sync` with zero cost when
/// extents are not queried, while `WrittenExtents` is `Send` and `!Sync`
/// (each thread constructs its own view over `&Ast`).
pub struct WrittenExtents<'a> {
    ast: &'a Ast,
    unwritten: FxHashSet<ExprId>,
    rewritten_owner: FxHashMap<ExprId, ExprId>,
    memo: RefCell<ExtentMemo>,
    max_steps: u32,
}

impl std::fmt::Debug for WrittenExtents<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WrittenExtents")
            .field("unwritten", &self.unwritten.len())
            .field("rewritten_owner", &self.rewritten_owner.len())
            .finish_non_exhaustive()
    }
}

impl std::ops::Deref for WrittenExtents<'_> {
    type Target = Ast;
    fn deref(&self) -> &Ast {
        self.ast
    }
}

impl<'a> WrittenExtents<'a> {
    /// The view of `ast`: one pass over its lambdas, expressions, and statements.
    pub fn new(ast: &'a Ast) -> Self {
        let mut unwritten = FxHashSet::default();
        let mut rewritten_owner = FxHashMap::default();
        let mut stack = Vec::new();
        for i in 1..=ast.exprs.lambdas.len() {
            let l = ast.exprs.lambdas.get(LambdaId::new(u32::try_from(i).unwrap_or(u32::MAX)));
            let Some(inits) = l.inits else { continue };
            let inits = ast.lists.get(inits);
            if inits.len() != l.captures.len() {
                continue;
            }
            for (c, &i) in l.captures.iter().zip(inits) {
                // An implicit capture's member is initialized from the
                // entity, at the capture default, and a variable length
                // array bound's from the bound of the array's declaration:
                // nothing is written there.
                if c.implicit || c.kind == CaptureKind::VlaBound {
                    stack.push(ExprId::new(i));
                }
            }
        }
        // The bound of `new T` with `T` an array typedef, or of
        // `new int[]{...}` completed from the initializer: a literal the
        // compiler made at the type-id (a written bound follows `[`).
        for i in 1..=ast.exprs.len() {
            let e = ExprId::new(u32::try_from(i).unwrap_or(u32::MAX));
            let n = ast.exprs.get(e);
            // The function an unwritten call (a coroutine's handle, a
            // range-for's `begin`) calls by name: no name is written.
            if n.kind() == ExprKind::CallExpr && ast.exprs.end_loc(e) == Some(n.loc()) {
                let mut f = ast.exprs.callee(e);
                while ast.exprs.get(f).kind() == ExprKind::ImplicitCastExpr {
                    match ast.exprs.first_child(f, &ast.lists) {
                        Some(x) => f = x,
                        None => break,
                    }
                }
                if ast.exprs.get(f).kind() == ExprKind::DeclRefExpr
                    && ast.decls.get(ast.exprs.decl(f)).name().kind()
                        != DeclNameKind::LiteralOperator
                {
                    stack.push(ast.exprs.callee(e));
                }
                continue;
            }
            if n.kind() == ExprKind::CXXRewrittenBinaryOperator {
                collect_rewritten_comparison(ast, e, &mut rewritten_owner, &mut stack);
                continue;
            }
            if n.kind() != ExprKind::CXXNewExpr {
                continue;
            }
            let x = ast.exprs.new_extra(e);
            if let Some(s) = x.array_size
                && ast.exprs.get(s).kind() == ExprKind::IntegerLiteral
                && ast.exprs.get(s).loc() == x.type_loc
            {
                stack.push(s);
            }
        }
        collect_expansion_unwritten(ast, &mut stack);
        // The whole initializer: a copy's construction and the reference
        // to the entity in it.
        let mut kids = Vec::new();
        while let Some(e) = stack.pop() {
            if unwritten.insert(e) {
                kids.clear();
                ast.exprs.children_into(e, &ast.lists, &mut kids);
                stack.extend_from_slice(&kids);
            }
        }
        WrittenExtents {
            ast,
            unwritten,
            rewritten_owner,
            memo: RefCell::new(ExtentMemo::default()),
            max_steps: MAX_STEPS,
        }
    }

    /// Overrides the per-walk step budget (default [`MAX_STEPS`]) for tests
    /// verifying cutoff consistency between pre-order and reverse-order walks.
    #[doc(hidden)]
    #[must_use]
    pub fn with_max_steps(mut self, max_steps: u32) -> Self {
        self.max_steps = max_steps;
        self
    }

    /// The locations of the first and the last token of `e` as written
    /// (spec/ast.md §21), or `None` when the tree does not record them
    /// exactly. A `Some` is exact for every kind.
    ///
    /// - An implicit node around a written one (an implicit conversion,
    ///   a materialized or bound temporary, cleanups, a constant-expression
    ///   wrapper) has the extent of the written node inside it; a node with
    ///   nothing written (a default argument or default member initializer
    ///   at its use, a value-initialization the compiler supplied, the
    ///   initializer of an implicit capture) is `None`.
    /// - A rewritten comparison (`a != b` calling `operator==`, a
    ///   synthesized three-way comparison) has the written extent on the
    ///   `CXXRewrittenBinaryOperator` and on its semantic-form outer and
    ///   inner comparison operators; the synthesized `0` operand (and any
    ///   conversion around it) and the operator callees are `None`.
    /// - A member access through an implicit `this` (`f(x)` in a member
    ///   function) begins at the member's name; the implicit `this` is
    ///   `None`.
    ///
    /// Both locations are token starts in kiln's location space; they may
    /// be macro locations, and the pair is then a file range only by the
    /// rule of `kiln_lex::token_range`.
    pub fn get(&self, e: ExprId) -> Option<(Loc, Loc)> {
        let first = self.written_first(e)?;
        let last = self.written_last(e)?;
        (first.is_valid() && last.is_valid()).then_some((first, last))
    }

    /// One unwrap step for [`Self::written_node`]: `Ok(inner)` when `e` is an
    /// implicit wrapper around `inner`, `Err(Some(e))` when `e` is a written
    /// node itself, and `Err(None)` when nothing is written.
    fn written_node_step(&self, e: ExprId) -> Result<ExprId, Option<ExprId>> {
        crate::expr::note_walk_step();
        if !self.unwritten.is_empty() && self.unwritten.contains(&e) {
            return Err(None);
        }
        if let Some(&owner) = self.rewritten_owner.get(&e) {
            return Ok(owner);
        }
        let n = self.exprs.get(e);
        match n.kind() {
            ExprKind::ImplicitCastExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::ConstantExpr
            | ExprKind::CXXStdInitializerListExpr => {
                self.exprs.first_child(e, &self.lists).ok_or(None)
            }
            // An initial or final suspend point, the `co_await` of a
            // `co_yield`.
            ExprKind::CoawaitExpr if self.exprs.coawait_is_implicit(e) => Err(None),
            ExprKind::CXXDefaultArgExpr
            | ExprKind::CXXDefaultInitExpr
            | ExprKind::ImplicitValueInitExpr
            | ExprKind::NoInitExpr
            | ExprKind::ArrayInitIndexExpr
            | ExprKind::ArrayInitLoopExpr
            | ExprKind::OpaqueValueExpr
            | ExprKind::CXXExpansionSelectExpr => Err(None),
            ExprKind::CXXThisExpr if self.exprs.this_is_implicit(e) => Err(None),
            // The fold a constrained pack's type-constraint makes
            // (`C... Ts`, [temp.param]/4): no parentheses written.
            ExprKind::CXXFoldExpr if self.exprs.end_loc(e) == Some(n.loc()) => Err(None),
            // A variable the compiler declared (a coroutine's promise,
            // a range-`for`'s range): no name of it is written.
            ExprKind::DeclRefExpr if self.names_implicit_var(e) => Err(None),
            // A list a designator opens (`.a.y = 3`'s list of `a`)
            // begins inside the designator, whose parts the tree does
            // not keep.
            ExprKind::InitListExpr if n.has(ExprFlags::DESIGNATED) => Err(None),
            // A construction with no written initializer of its own: a
            // copy, move or converting construction from its one
            // operand is that operand; a default construction (`S s;`)
            // has nothing written.
            ExprKind::CXXConstructExpr if self.exprs.end_loc(e).is_none() => {
                let mut it = self.lists.iter::<ExprId>(self.exprs.construct_args(e));
                match (it.next(), it.next()) {
                    (Some(a), None) => Ok(a),
                    _ => Err(None),
                }
            }
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr if self.call_is_unwritten(e) => {
                match self.unwritten_call_object(e) {
                    // An implicit conversion function call: the object.
                    Some(obj) => Ok(obj),
                    // A literal with a ud-suffix is written.
                    None if self.is_udl_call(e) => Err(Some(e)),
                    None => Err(None),
                }
            }
            _ => Err(Some(e)),
        }
    }

    /// The written node `e` stands for: `e` itself, or for an implicit
    /// wrapper the written node inside it; `None` when nothing is written.
    fn written_node(&self, start: ExprId) -> Option<ExprId> {
        if self.max_steps == 0 {
            return None;
        }
        let allocated = {
            let m = self.memo.borrow();
            if let Cached::Hit(hit, _) = m.get_written(start) {
                return hit;
            }
            m.has_written()
        };

        if !allocated {
            let mut cur = start;
            let shallow_cap = MEMO_SHALLOW.min(self.max_steps as usize);
            let mut shallow = [start; MEMO_SHALLOW + 1];
            for step in 0..shallow_cap {
                match self.written_node_step(cur) {
                    Ok(next) => {
                        cur = next;
                        shallow[step + 1] = cur;
                    }
                    Err(ans) => return ans,
                }
            }
            if shallow_cap as u32 >= self.max_steps {
                return None;
            }
            let mut path = Vec::from(&shallow[..=shallow_cap]);
            return self.written_node_memo(cur, &mut path);
        }

        match self.written_node_step(start) {
            Err(ans) => self.memo.borrow_mut().record_written(
                &[start],
                ans,
                0,
                self.max_steps,
                self.ast.exprs.len(),
            ),
            Ok(next) => {
                let cached = self.memo.borrow().get_written(next);
                if let Cached::Hit(hit, tail_dist) = cached {
                    let d = tail_dist.saturating_add(1);
                    return self.memo.borrow_mut().record_written(
                        &[start],
                        hit,
                        d,
                        self.max_steps,
                        self.ast.exprs.len(),
                    );
                }
                let mut path = vec![start, next];
                self.written_node_memo(next, &mut path)
            }
        }
    }

    fn written_node_memo(&self, mut cur: ExprId, path: &mut Vec<ExprId>) -> Option<ExprId> {
        let mut steps = u32::try_from(path.len().saturating_sub(1)).unwrap_or(self.max_steps);
        let (ans, tail_dist) = loop {
            if steps >= self.max_steps {
                // Only `path[0]` is proven to exceed `max_steps`; nodes closer
                // to the leaf may still resolve within budget on their own.
                self.memo.borrow_mut().record_written(
                    &path[..1],
                    None,
                    CUTOFF_DIST,
                    self.max_steps,
                    self.ast.exprs.len(),
                );
                return None;
            }
            if let Cached::Hit(hit, d) = self.memo.borrow().get_written(cur) {
                break (hit, d);
            }
            match self.written_node_step(cur) {
                Ok(next) => {
                    cur = next;
                    path.push(cur);
                    steps += 1;
                }
                Err(ans) => break (ans, 0),
            }
        };
        self.memo.borrow_mut().record_written(
            path,
            ans,
            tail_dist,
            self.max_steps,
            self.ast.exprs.len(),
        )
    }

    /// One operand step of [`Self::written_first`] from an already-unwrapped
    /// written node `e`: `Ok(next)` moves to the child operand, `Err(loc)`
    /// finishes at `loc`.
    fn first_step(&self, e: ExprId) -> Result<ExprId, Option<Loc>> {
        crate::expr::note_walk_step();
        if let Some(o) = self.pack_index_origin(e) {
            return Ok(o);
        }
        let n = self.exprs.get(e);
        if n.kind() == ExprKind::CallExpr && self.call_is_unwritten(e) {
            // A user-defined literal (`written_node` keeps no other
            // unwritten call): the literal's first token.
            return Err(Some(n.loc()));
        }
        if self.init_list_is_elided(e) {
            // The braces of a sub-aggregate were elided: the list
            // begins where its first written initializer does.
            return self.elided_list_first(e).ok_or(None);
        }
        match n.kind() {
            // A call of an explicit-object member function written with
            // member syntax (`s.f(2)`, `p->f(2)`, `(*p).f(2)`, clang's
            // `CallExpr::usesMemberSyntax()`, WP-3691): argument 0 is the
            // object and comes before the callee.
            ExprKind::CallExpr if n.has(ExprFlags::MEMBER_SYNTAX) => {
                match self.lists.at::<ExprId>(self.exprs.call_args(e), 0) {
                    Some(obj) if self.written_node(obj).is_some() => Ok(obj),
                    _ => self.exprs.first_child(e, &self.lists).ok_or(None),
                }
            }
            // The first operand is written first.
            ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::ConditionalOperator
            | ExprKind::BinaryConditionalOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::CXXPseudoDestructorExpr
            | ExprKind::ExtVectorElementExpr
            | ExprKind::PackExpansionExpr => self.exprs.first_child(e, &self.lists).ok_or(None),
            // `pack...[index]`: the pack (not among the children the
            // tree walks list). A pack an outer substitution kept (a
            // partially substituted pack index) is its own location, the
            // pattern pack's name.
            ExprKind::PackIndexingExpr => match ExprId::try_new(n.a()) {
                Some(p)
                    if matches!(
                        self.exprs.get(p).kind(),
                        ExprKind::FunctionParmPackExpr | ExprKind::SubstNonTypeTemplateParmPackExpr
                    ) =>
                {
                    Err(Some(n.loc()))
                }
                Some(p) => Ok(p),
                None => Err(None),
            },
            ExprKind::UnaryOperator if self.exprs.unary_op(e).is_postfix() => {
                self.exprs.first_child(e, &self.lists).ok_or(None)
            }
            ExprKind::MemberExpr | ExprKind::CXXDependentScopeMemberExpr => {
                // A dependent member access with no object is an
                // implicit `this->name`: a dependent
                // conversion-function-id (`operator T*()`) or a member
                // named by a dependent using-declarator (`using
                // T::f;` then `f()`), as clang's implicit `this`.
                let base = self.exprs.first_child(e, &self.lists);
                let written = base.filter(|&b| self.written_node(b).is_some());
                if let Some(base) = written {
                    Ok(base)
                } else if base.map_or(n.kind() != ExprKind::CXXDependentScopeMemberExpr, |b| {
                    !self.is_implicit_this(b)
                }) {
                    // A base the compiler made (an awaiter, a
                    // structured binding's object): nothing written.
                    Err(None)
                } else {
                    // An implicit `this`: the qualifier's recorded
                    // begin (`B::f`), else the member's name, unless a
                    // qualifier whose begin is not recorded comes first.
                    if let Some(&b) = self.templates.expr_begin.get(e) {
                        return Err(Some(b));
                    }
                    let qualified =
                        self.member_access_name(e).is_some_and(|m| m.qualifier.is_some());
                    Err((!qualified).then(|| n.loc()))
                }
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let (_, ops) = self.exprs.rewritten_written(e);
                self.lists.at::<ExprId>(ops, 0).ok_or(None)
            }
            ExprKind::CXXOperatorCallExpr => {
                use crate::names::OverloadedOperator as O;
                let op = self.exprs.operator_call_op(e);
                let args = self.exprs.call_args(e);
                let first = self.lists.at::<ExprId>(args, 0);
                let prefix = self.lists.get(args).len() == 1
                    && !matches!(op, O::Call | O::Subscript | O::Arrow);
                match first {
                    Some(a) if !prefix => Ok(a),
                    _ => Err(Some(n.loc())),
                }
            }
            ExprKind::DeclRefExpr
            | ExprKind::UnresolvedLookupExpr
            | ExprKind::DependentScopeDeclRefExpr
            | ExprKind::ConceptSpecializationExpr => {
                if let Some(&b) = self.templates.expr_begin.get(e) {
                    return Err(Some(b));
                }
                // A qualifier whose begin the tree does not keep.
                let qualified = if n.kind() == ExprKind::DeclRefExpr {
                    self.exprs.decl_ref_extra(e).is_some_and(|x| x.qualifier.is_some())
                } else {
                    self.templates.expr_nns.get(e).is_some()
                };
                Err((!qualified).then(|| n.loc()))
            }
            // The `.` or `[` of the first designator, or a GNU
            // `name:`'s name; the `(` of a parenthesized aggregate
            // initialization, or the cast that makes one: recorded by
            // sema, as clang's `getBeginLoc`.
            ExprKind::DesignatedInitExpr | ExprKind::CXXParenListInitExpr => {
                Err(self.templates.expr_begin.get(e).copied())
            }
            k if leaf_begins_at_loc(k) => Err(Some(n.loc())),
            _ => Err(None),
        }
    }

    /// The first token of `e`, exactly, or `None`.
    fn written_first(&self, e: ExprId) -> Option<Loc> {
        if self.max_steps == 0 {
            return None;
        }
        let start = self.written_node(e)?;
        let allocated = {
            let m = self.memo.borrow();
            if let Cached::Hit(hit, _) = m.get_first(start) {
                return hit;
            }
            m.has_first()
        };

        if !allocated {
            let mut cur = start;
            let shallow_cap = MEMO_SHALLOW.min(self.max_steps as usize);
            let mut shallow = [start; MEMO_SHALLOW + 1];
            for step in 0..shallow_cap {
                match self.first_step(cur) {
                    Ok(next) => {
                        let next = self.written_node(next)?;
                        cur = next;
                        shallow[step + 1] = cur;
                    }
                    Err(loc) => return loc.filter(|l| l.is_valid()),
                }
            }
            if shallow_cap as u32 >= self.max_steps {
                return None;
            }
            let mut path = Vec::from(&shallow[..=shallow_cap]);
            return self.written_first_memo(cur, &mut path);
        }

        match self.first_step(start) {
            Err(loc) => self.memo.borrow_mut().record_first(
                &[start],
                loc,
                0,
                self.max_steps,
                self.ast.exprs.len(),
            ),
            Ok(next) => {
                let Some(next) = self.written_node(next) else {
                    return self.memo.borrow_mut().record_first(
                        &[start],
                        None,
                        0,
                        self.max_steps,
                        self.ast.exprs.len(),
                    );
                };
                let cached = self.memo.borrow().get_first(next);
                if let Cached::Hit(hit, tail_dist) = cached {
                    let d = tail_dist.saturating_add(1);
                    return self.memo.borrow_mut().record_first(
                        &[start],
                        hit,
                        d,
                        self.max_steps,
                        self.ast.exprs.len(),
                    );
                }
                let mut path = vec![start, next];
                self.written_first_memo(next, &mut path)
            }
        }
    }

    fn written_first_memo(&self, mut cur: ExprId, path: &mut Vec<ExprId>) -> Option<Loc> {
        let mut steps = u32::try_from(path.len().saturating_sub(1)).unwrap_or(self.max_steps);
        let (ans, tail_dist) = loop {
            if steps >= self.max_steps {
                self.memo.borrow_mut().record_first(
                    &path[..1],
                    None,
                    CUTOFF_DIST,
                    self.max_steps,
                    self.ast.exprs.len(),
                );
                return None;
            }
            if let Cached::Hit(hit, d) = self.memo.borrow().get_first(cur) {
                break (hit, d);
            }
            match self.first_step(cur) {
                Ok(next) => {
                    let Some(next) = self.written_node(next) else { break (None, 0) };
                    cur = next;
                    path.push(cur);
                    steps += 1;
                }
                Err(loc) => break (loc.filter(|l| l.is_valid()), 0),
            }
        };
        self.memo.borrow_mut().record_first(
            path,
            ans,
            tail_dist,
            self.max_steps,
            self.ast.exprs.len(),
        )
    }

    /// One operand step of [`Self::written_last`] from an already-unwrapped
    /// written node `e`: `Ok(next)` moves to the child operand, `Err(loc)`
    /// finishes at `loc`.
    fn last_step(&self, e: ExprId) -> Result<ExprId, Option<Loc>> {
        crate::expr::note_walk_step();
        if let Some(o) = self.pack_index_origin(e) {
            return Ok(o);
        }
        let n = self.exprs.get(e);
        if n.kind() == ExprKind::CallExpr && self.call_is_unwritten(e) {
            // A user-defined literal: its last token, the last piece
            // of a concatenated string.
            let arg = self.lists.at::<ExprId>(self.exprs.call_args(e), 0);
            return Err(Some(
                arg.and_then(|a| self.written_node(a))
                    .filter(|&a| self.exprs.get(a).kind() == ExprKind::StringLiteral)
                    .and_then(|a| self.exprs.end_loc(a))
                    .unwrap_or(n.loc()),
            ));
        }
        if self.init_list_is_elided(e) {
            return self.elided_list_last(e).ok_or(None);
        }
        match n.kind() {
            // A stored closing token.
            ExprKind::ParenExpr | ExprKind::InitListExpr => Err(self.exprs.end_loc(e)),
            k if keeps_closing_token(k) && self.exprs.end_loc(e).is_some() => {
                Err(self.exprs.end_loc(e))
            }
            // The last operand is written last.
            ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::ConditionalOperator
            | ExprKind::BinaryConditionalOperator
            | ExprKind::CStyleCastExpr
            | ExprKind::CXXDeleteExpr => self.exprs.last_child(e, &self.lists).ok_or(None),
            ExprKind::UnaryOperator => {
                if self.exprs.unary_op(e).is_postfix() {
                    return Err(Some(n.loc()));
                }
                self.exprs.first_child(e, &self.lists).ok_or(None)
            }
            // `sizeof e` / `sizeof(e)`: the operand (its parentheses
            // are a `ParenExpr`).
            ExprKind::UnaryExprOrTypeTraitExpr => {
                self.exprs.first_child(e, &self.lists).ok_or(None)
            }
            // The pattern's `...`; an ext-vector accessor.
            ExprKind::PackExpansionExpr | ExprKind::ExtVectorElementExpr => Err(Some(n.loc())),
            // `(T){...}`: its list.
            ExprKind::CompoundLiteralExpr => Ok(self.exprs.compound_literal_init(e)),
            // `.a = x`: its initializer.
            ExprKind::DesignatedInitExpr => Ok(self.exprs.designated_init(e)),
            ExprKind::CoawaitExpr | ExprKind::CoyieldExpr | ExprKind::DependentCoawaitExpr => {
                Ok(self.exprs.coawait_operand(e, &self.lists))
            }
            ExprKind::CXXThrowExpr => match self.exprs.throw_operand(e) {
                Some(o) => Ok(o),
                None => Err(Some(n.loc())),
            },
            ExprKind::CXXRewrittenBinaryOperator => {
                let (_, ops) = self.exprs.rewritten_written(e);
                self.lists.at::<ExprId>(ops, 1).ok_or(None)
            }
            ExprKind::CXXOperatorCallExpr => {
                use crate::names::OverloadedOperator as O;
                if let Some(l) = self.exprs.end_loc(e) {
                    return Err(Some(l));
                }
                let op = self.exprs.operator_call_op(e);
                let args = self.lists.get(self.exprs.call_args(e));
                let postfix = matches!(op, O::PlusPlus | O::MinusMinus) && args.len() == 2;
                if matches!(op, O::Arrow) || postfix {
                    return Err(Some(n.loc()));
                }
                if matches!(op, O::Call | O::Subscript) {
                    return Err(None);
                }
                args.last().copied().and_then(ExprId::try_new).ok_or(None)
            }
            ExprKind::DeclRefExpr
            | ExprKind::MemberExpr
            | ExprKind::UnresolvedLookupExpr
            | ExprKind::DependentScopeDeclRefExpr
            | ExprKind::CXXDependentScopeMemberExpr => Err(self.name_last(e)),
            // A concatenation stores its last piece.
            ExprKind::StringLiteral => Err(Some(self.exprs.end_loc(e).unwrap_or(n.loc()))),
            // The literal standing for a substituted `sizeof...(P)`: the
            // pattern's `)`, which substitution stores.
            ExprKind::IntegerLiteral if self.templates.size_of_pack_origin.contains(e) => {
                Err(self.exprs.end_loc(e))
            }
            k if leaf_is_one_token(k) => Err(Some(n.loc())),
            _ => Err(None),
        }
    }

    /// The last token of `e`, exactly, or `None`.
    fn written_last(&self, e: ExprId) -> Option<Loc> {
        if self.max_steps == 0 {
            return None;
        }
        let start = self.written_node(e)?;
        let allocated = {
            let m = self.memo.borrow();
            if let Cached::Hit(hit, _) = m.get_last(start) {
                return hit;
            }
            m.has_last()
        };

        if !allocated {
            let mut cur = start;
            let shallow_cap = MEMO_SHALLOW.min(self.max_steps as usize);
            let mut shallow = [start; MEMO_SHALLOW + 1];
            for step in 0..shallow_cap {
                match self.last_step(cur) {
                    Ok(next) => {
                        let next = self.written_node(next)?;
                        cur = next;
                        shallow[step + 1] = cur;
                    }
                    Err(loc) => return loc.filter(|l| l.is_valid()),
                }
            }
            if shallow_cap as u32 >= self.max_steps {
                return None;
            }
            let mut path = Vec::from(&shallow[..=shallow_cap]);
            return self.written_last_memo(cur, &mut path);
        }

        match self.last_step(start) {
            Err(loc) => self.memo.borrow_mut().record_last(
                &[start],
                loc,
                0,
                self.max_steps,
                self.ast.exprs.len(),
            ),
            Ok(next) => {
                let Some(next) = self.written_node(next) else {
                    return self.memo.borrow_mut().record_last(
                        &[start],
                        None,
                        0,
                        self.max_steps,
                        self.ast.exprs.len(),
                    );
                };
                let cached = self.memo.borrow().get_last(next);
                if let Cached::Hit(hit, tail_dist) = cached {
                    let d = tail_dist.saturating_add(1);
                    return self.memo.borrow_mut().record_last(
                        &[start],
                        hit,
                        d,
                        self.max_steps,
                        self.ast.exprs.len(),
                    );
                }
                let mut path = vec![start, next];
                self.written_last_memo(next, &mut path)
            }
        }
    }

    fn written_last_memo(&self, mut cur: ExprId, path: &mut Vec<ExprId>) -> Option<Loc> {
        let mut steps = u32::try_from(path.len().saturating_sub(1)).unwrap_or(self.max_steps);
        let (ans, tail_dist) = loop {
            if steps >= self.max_steps {
                self.memo.borrow_mut().record_last(
                    &path[..1],
                    None,
                    CUTOFF_DIST,
                    self.max_steps,
                    self.ast.exprs.len(),
                );
                return None;
            }
            if let Cached::Hit(hit, d) = self.memo.borrow().get_last(cur) {
                break (hit, d);
            }
            match self.last_step(cur) {
                Ok(next) => {
                    let Some(next) = self.written_node(next) else { break (None, 0) };
                    cur = next;
                    path.push(cur);
                    steps += 1;
                }
                Err(loc) => break (loc.filter(|l| l.is_valid()), 0),
            }
        };
        self.memo.borrow_mut().record_last(
            path,
            ans,
            tail_dist,
            self.max_steps,
            self.ast.exprs.len(),
        )
    }
}

impl WrittenExtents<'_> {
    /// For the element a substituted `pack...[index]` selected
    /// (`TemplateTables::pack_index_origin`), the pack index it was
    /// substituted from: the element has its written extent (spec/ast.md
    /// §21.2). The element was built for that pack index alone, at its
    /// pack's name; a node at another location, or the pack index's own
    /// pack, is never one.
    fn pack_index_origin(&self, e: ExprId) -> Option<ExprId> {
        let &o = self.templates.pack_index_origin.get(e)?;
        let on = self.exprs.get(o);
        (on.kind() == ExprKind::PackIndexingExpr
            && on.loc() == self.exprs.get(e).loc()
            && ExprId::try_new(on.a()) != Some(e))
        .then_some(o)
    }

    /// The last token of a name (a reference or a member access): its
    /// stored `>`, or the name itself when it is a plain identifier.
    fn name_last(&self, e: ExprId) -> Option<Loc> {
        let n = self.exprs.get(e);
        match n.kind() {
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                if self.exprs.end_loc(e).is_some() {
                    return self.exprs.end_loc(e);
                }
                let d = self.exprs.decl(e);
                // A variable template specialization is named with
                // its template arguments, whose `>` is not kept.
                let plain = self.decls.get(d).name().kind() == DeclNameKind::Identifier
                    && self.decls.get(d).kind() != DeclKind::VarTemplateSpecialization;
                let targs = self.member_access_name(e).is_some_and(|m| m.template_args.is_some())
                    || self.exprs.decl_ref_extra(e).is_some_and(|x| x.template_args.is_some());
                (plain && !targs).then(|| n.loc())
            }
            // A dependent or unresolved name: a plain identifier is
            // its own token; template arguments end at a stored `>`.
            ExprKind::UnresolvedLookupExpr
            | ExprKind::DependentScopeDeclRefExpr
            | ExprKind::CXXDependentScopeMemberExpr => {
                if self.exprs.end_loc(e).is_some() {
                    return self.exprs.end_loc(e);
                }
                let name = match n.kind() {
                    ExprKind::UnresolvedLookupExpr => self.unresolved_name(e),
                    ExprKind::DependentScopeDeclRefExpr => self.dependent_scope_ref_name(e),
                    _ => self.dependent_member_name(e),
                };
                let plain = name.kind() == DeclNameKind::Identifier
                    && self.templates.expr_targs.get(e).is_none();
                plain.then(|| n.loc())
            }
            _ => None,
        }
    }

    /// A call with no written parentheses: its stored closing token is
    /// its own location (sema builds such calls for a user-defined
    /// literal, an implicit conversion function, a structured binding's
    /// `get`, a coroutine's promise and awaiter calls). A written call's
    /// `)` always follows its first token.
    fn call_is_unwritten(&self, e: ExprId) -> bool {
        self.exprs.end_loc(e) == Some(self.exprs.get(e).loc())
    }

    /// For an unwritten call of a conversion function (`e.operator T()`
    /// built by an implicit conversion), the object expression.
    fn unwritten_call_object(&self, e: ExprId) -> Option<ExprId> {
        let n = self.exprs.get(e);
        if n.kind() != ExprKind::CXXMemberCallExpr
            || !self.lists.get(self.exprs.call_args(e)).is_empty()
        {
            return None;
        }
        let callee = self.exprs.callee(e);
        let m = self.exprs.get(callee);
        if m.kind() != ExprKind::MemberExpr || m.loc() != n.loc() {
            return None;
        }
        let d = self.exprs.decl(callee);
        (self.decls.get(d).name().kind() == DeclNameKind::Conversion)
            .then(|| self.exprs.first_child(callee, &self.lists))
            .flatten()
    }

    /// An initializer list whose braces were elided ([dcl.init.aggr]/16):
    /// sema gives it one location for both braces, where its first
    /// initializer is written. Written braces are two tokens.
    fn init_list_is_elided(&self, e: ExprId) -> bool {
        let n = self.exprs.get(e);
        n.kind() == ExprKind::InitListExpr && self.exprs.end_loc(e) == Some(n.loc())
    }

    /// Whether the `DeclRefExpr` `e` names an implicitly declared
    /// variable (a coroutine promise, a range-`for` variable).
    fn names_implicit_var(&self, e: ExprId) -> bool {
        let d = self.decls.get(self.exprs.decl(e));
        d.kind() == DeclKind::Var && d.has(crate::decl::DeclFlags::IMPLICIT)
    }

    /// The first written initializer of an elided list (`None` when nothing in
    /// it is written).
    fn elided_list_first(&self, e: ExprId) -> Option<ExprId> {
        let inits = self.lists.get(self.exprs.init_list_inits(e));
        inits.iter().map(|&i| ExprId::new(i)).find(|&i| self.written_node(i).is_some())
    }

    /// The last written initializer of an elided list (`None` when nothing in
    /// it is written).
    fn elided_list_last(&self, e: ExprId) -> Option<ExprId> {
        let inits = self.lists.get(self.exprs.init_list_inits(e));
        inits.iter().rev().map(|&i| ExprId::new(i)).find(|&i| self.written_node(i).is_some())
    }
}

/// Kinds that end at a closing token sema or the parser stores (`)`,
/// `]`, `}`, `>`), when it is stored.
fn keeps_closing_token(k: ExprKind) -> bool {
    use ExprKind as K;
    matches!(
        k,
        K::CallExpr
            | K::CXXMemberCallExpr
            | K::ArraySubscriptExpr
            | K::CXXTemporaryObjectExpr
            | K::CXXConstructExpr
            | K::CXXFunctionalCastExpr
            | K::CXXStaticCastExpr
            | K::CXXConstCastExpr
            | K::CXXReinterpretCastExpr
            | K::CXXDynamicCastExpr
            | K::BuiltinBitCastExpr
            | K::CXXScalarValueInitExpr
            | K::CXXUnresolvedConstructExpr
            | K::UnaryExprOrTypeTraitExpr
            | K::CXXNoexceptExpr
            | K::CXXTypeidExpr
            | K::TypeTraitExpr
            | K::VAArgExpr
            | K::LambdaExpr
            | K::CXXFoldExpr
            | K::StmtExpr
            | K::OffsetOfExpr
            | K::ShuffleVectorExpr
            | K::ConvertVectorExpr
            | K::AtomicExpr
            | K::ChooseExpr
            | K::CXXNewExpr
            | K::SizeOfPackExpr
            | K::RequiresExpr
            | K::CXXParenListInitExpr
            | K::AddrLabelExpr
            | K::SourceLocExpr
            | K::GenericSelectionExpr
            | K::ArrayTypeTraitExpr
            | K::ExpressionTraitExpr
            | K::ParenListExpr
            | K::PackIndexingExpr
            | K::ConceptSpecializationExpr
            | K::CompoundLiteralExpr
            | K::CXXPseudoDestructorExpr
    )
}

/// Kinds whose own location is their first token and that begin with no
/// operand.
fn leaf_begins_at_loc(k: ExprKind) -> bool {
    use ExprKind as K;
    leaf_is_one_token(k)
        || matches!(
            k,
            K::StringLiteral
                | K::UnaryOperator
                | K::ParenExpr
                | K::CStyleCastExpr
                | K::CXXFunctionalCastExpr
                | K::CXXStaticCastExpr
                | K::CXXConstCastExpr
                | K::CXXReinterpretCastExpr
                | K::CXXDynamicCastExpr
                | K::BuiltinBitCastExpr
                | K::CXXTemporaryObjectExpr
                | K::CXXConstructExpr
                | K::CXXScalarValueInitExpr
                | K::CXXUnresolvedConstructExpr
                | K::InitListExpr
                | K::UnaryExprOrTypeTraitExpr
                | K::CXXNoexceptExpr
                | K::CXXTypeidExpr
                | K::TypeTraitExpr
                | K::VAArgExpr
                | K::LambdaExpr
                | K::CXXFoldExpr
                | K::StmtExpr
                | K::OffsetOfExpr
                | K::ShuffleVectorExpr
                | K::ConvertVectorExpr
                | K::AtomicExpr
                | K::ChooseExpr
                | K::CXXNewExpr
                | K::CXXDeleteExpr
                | K::CXXThrowExpr
                | K::SizeOfPackExpr
                | K::RequiresExpr
                | K::AddrLabelExpr
                | K::SourceLocExpr
                | K::GenericSelectionExpr
                | K::ArrayTypeTraitExpr
                | K::ExpressionTraitExpr
                | K::ParenListExpr
                | K::CompoundLiteralExpr
                | K::CoawaitExpr
                | K::CoyieldExpr
                | K::DependentCoawaitExpr
        )
}

/// Kinds that are one token, at their own location.
fn leaf_is_one_token(k: ExprKind) -> bool {
    use ExprKind as K;
    matches!(
        k,
        K::IntegerLiteral
            | K::FloatingLiteral
            | K::CharacterLiteral
            | K::CXXBoolLiteralExpr
            | K::CXXNullPtrLiteralExpr
            | K::GNUNullExpr
            | K::CXXThisExpr
            | K::ImaginaryLiteral
            | K::PredefinedExpr
            // The value of a non-type template argument, at the name of
            // the parameter it replaces (always one identifier).
            | K::SubstNonTypeTemplateParmExpr
    )
}

/// Peels single-child implicit wrapper expressions around `e`.
fn peel_implicit_wrappers(ast: &Ast, mut e: ExprId) -> Option<ExprId> {
    for _ in 0..MAX_STEPS {
        match ast.exprs.get(e).kind() {
            ExprKind::ImplicitCastExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::ConstantExpr => {
                e = ast.exprs.first_child(e, &ast.lists)?;
            }
            _ => return Some(e),
        }
    }
    None
}

/// Unwraps implicit wrappers and implicit conversions around `e` to find the
/// inner `operator<=>` `CXXOperatorCallExpr` at `op_loc` inside a rewritten
/// comparison's semantic form, if `e` is that side (rather than the
/// synthesized `0`).
fn find_rewritten_spaceship(ast: &Ast, mut e: ExprId, op_loc: Loc) -> Option<ExprId> {
    for _ in 0..MAX_STEPS {
        let n = ast.exprs.get(e);
        match n.kind() {
            ExprKind::CXXOperatorCallExpr
                if n.loc() == op_loc
                    && ast.exprs.operator_call_op(e) == OverloadedOperator::Spaceship =>
            {
                return Some(e);
            }
            ExprKind::ImplicitCastExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::ConstantExpr => {
                e = ast.exprs.first_child(e, &ast.lists)?;
            }
            ExprKind::CXXConstructExpr if ast.exprs.end_loc(e).is_none() => {
                let args = ast.exprs.children(e, &ast.lists);
                let mut non_default = args
                    .iter()
                    .copied()
                    .filter(|&a| ast.exprs.get(a).kind() != ExprKind::CXXDefaultArgExpr);
                let first = non_default.next()?;
                if non_default.next().is_some() {
                    return None;
                }
                e = first;
            }
            ExprKind::CXXMemberCallExpr
                if ast.exprs.end_loc(e) == Some(n.loc())
                    && ast.lists.get(ast.exprs.call_args(e)).is_empty() =>
            {
                let callee = ast.exprs.callee(e);
                let m = ast.exprs.get(callee);
                if m.kind() != ExprKind::MemberExpr || m.loc() != n.loc() {
                    return None;
                }
                let d = ast.exprs.decl(callee);
                if ast.decls.get(d).name().kind() != DeclNameKind::Conversion {
                    return None;
                }
                e = ast.exprs.first_child(callee, &ast.lists)?;
            }
            _ => return None,
        }
    }
    None
}

/// Identifies which of `(lhs, rhs)` in a `<=>`-rewritten outer comparison
/// holds the inner `operator<=>` call (mapping it to `owner`) and which is
/// the compiler-synthesized `0` operand (pushing its subtree onto
/// `unwritten_stack`).
fn mark_rewritten_spaceship_pair(
    ast: &Ast,
    owner: ExprId,
    op_loc: Loc,
    lhs: ExprId,
    rhs: ExprId,
    rewritten_owner: &mut FxHashMap<ExprId, ExprId>,
    unwritten_stack: &mut Vec<ExprId>,
) {
    if let Some(call) = find_rewritten_spaceship(ast, lhs, op_loc) {
        rewritten_owner.insert(call, owner);
        unwritten_stack.push(rhs);
    } else if let Some(call) = find_rewritten_spaceship(ast, rhs, op_loc) {
        rewritten_owner.insert(call, owner);
        unwritten_stack.push(lhs);
    }
}

/// Records the semantic-form operators of `CXXRewrittenBinaryOperator` `e` in
/// `rewritten_owner` (so they cover both written operands even when reversed
/// or comparing against synthesized `0`) and pushes any synthesized `0`
/// operand subtree onto `unwritten_stack`.
fn collect_rewritten_comparison(
    ast: &Ast,
    e: ExprId,
    rewritten_owner: &mut FxHashMap<ExprId, ExprId>,
    unwritten_stack: &mut Vec<ExprId>,
) {
    let op_loc = ast.exprs.get(e).loc();
    let Some(r) = peel_implicit_wrappers(ast, ast.exprs.rewritten_semantic(e)) else {
        return;
    };
    let rn = ast.exprs.get(r);
    match rn.kind() {
        ExprKind::UnaryOperator if ast.exprs.unary_op(r) == UnaryOp::LNot && rn.loc() == op_loc => {
            rewritten_owner.insert(r, e);
            if let Some(arg) = ast.exprs.first_child(r, &ast.lists)
                && let Some(inner) = peel_implicit_wrappers(ast, arg)
                && ast.exprs.get(inner).kind() == ExprKind::CXXOperatorCallExpr
            {
                rewritten_owner.insert(inner, e);
            }
        }
        ExprKind::CXXOperatorCallExpr
            if ast.exprs.operator_call_op(r) == OverloadedOperator::EqualEqual =>
        {
            rewritten_owner.insert(r, e);
        }
        ExprKind::CXXOperatorCallExpr => {
            rewritten_owner.insert(r, e);
            let args = ast.lists.get(ast.exprs.call_args(r));
            if args.len() == 2 {
                mark_rewritten_spaceship_pair(
                    ast,
                    e,
                    op_loc,
                    ExprId::new(args[0]),
                    ExprId::new(args[1]),
                    rewritten_owner,
                    unwritten_stack,
                );
            }
        }
        ExprKind::BinaryOperator => {
            rewritten_owner.insert(r, e);
            if let [lhs, rhs] = ast.exprs.children(r, &ast.lists)[..] {
                mark_rewritten_spaceship_pair(
                    ast,
                    e,
                    op_loc,
                    lhs,
                    rhs,
                    rewritten_owner,
                    unwritten_stack,
                );
            }
        }
        ExprKind::CXXRewrittenBinaryOperator => {
            rewritten_owner.insert(r, e);
            let (_, ops) = ast.exprs.rewritten_written(r);
            let ops = ast.lists.get(ops);
            if ops.len() == 2 {
                mark_rewritten_spaceship_pair(
                    ast,
                    e,
                    op_loc,
                    ExprId::new(ops[0]),
                    ExprId::new(ops[1]),
                    rewritten_owner,
                    unwritten_stack,
                );
            }
        }
        _ => {}
    }
}

/// Pushes synthesized expressions owned by `d` (optionally its own
/// initializer, plus any structured-binding `binding_expr`s and tuple-like
/// holding-variable initializers) onto `stack`.
fn push_decl_exprs(ast: &Ast, d: DeclId, stack: &mut Vec<ExprId>, include_init: bool) {
    if include_init && let Some(init) = ast.decls.var(d).and_then(|v| v.init) {
        stack.push(init);
    }
    if let Some(bindings) = ast.decls.decomp_bindings(d) {
        for b in ast.lists.iter::<DeclId>(bindings) {
            if let Some(e) = ast.decls.binding_expr(b) {
                stack.push(e);
            }
            if let Some(h) = ast.decls.binding_var(b)
                && let Some(init) = ast.decls.var(h).and_then(|v| v.init)
            {
                stack.push(init);
            }
        }
    }
}

/// Pushes synthesized expressions from every expanded `CXXExpansionStmt`'s
/// `prelude` and `expansions` onto `stack` while preserving written range and
/// enumerating element initializers.
fn collect_expansion_unwritten(ast: &Ast, stack: &mut Vec<ExprId>) {
    for i in 1..=ast.stmts.len() {
        let s = StmtId::new(u32::try_from(i).unwrap_or(u32::MAX));
        if ast.stmts.get(s).kind() != StmtKind::CXXExpansionStmt || !ast.stmts.expansion_expanded(s)
        {
            continue;
        }
        let form = ast.stmts.expansion_form(s);
        let x = ast.stmts.expansion_data(s);
        // The counting probes are sema's.
        stack.extend(ast.lists.iter::<ExprId>(x.count));
        match form {
            ExpansionForm::Iterating => {
                // `prelude[0]` is `__range = written_range`; later prelude
                // declarations (`__begin`) are wholly synthesized.
                for ds in ast.lists.iter::<StmtId>(x.prelude).skip(1) {
                    if ast.stmts.get(ds).kind() == StmtKind::DeclStmt {
                        for d in ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(ds)) {
                            push_decl_exprs(ast, d, stack, true);
                        }
                    }
                }
                // Each expansion compound's leading 2 statements
                // (`__iter = __begin + i` and `decl = *__iter`) have wholly
                // synthesized initializers; any later statement is the
                // instantiated body (which may itself be a `DeclStmt`).
                for comp in ast.lists.iter::<StmtId>(x.expansions) {
                    if ast.stmts.get(comp).kind() != StmtKind::CompoundStmt {
                        continue;
                    }
                    for st in ast.lists.iter::<StmtId>(ast.stmts.compound_body(comp)).take(2) {
                        if ast.stmts.get(st).kind() == StmtKind::DeclStmt {
                            for d in ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(st)) {
                                push_decl_exprs(ast, d, stack, true);
                            }
                        }
                    }
                }
            }
            ExpansionForm::Destructuring => {
                // `prelude[0]` is `auto&& [__u...] = written_range`: keep its
                // initializer written, mark its synthesized bindings unwritten.
                for (idx, ds) in ast.lists.iter::<StmtId>(x.prelude).enumerate() {
                    if ast.stmts.get(ds).kind() == StmtKind::DeclStmt {
                        for d in ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(ds)) {
                            push_decl_exprs(ast, d, stack, idx > 0);
                        }
                    }
                }
                // Each expansion compound's leading statement initializes
                // `decl` from `__u_i` or `static_cast<...>(__u_i)`; any later
                // statement is the instantiated body (which may be a `DeclStmt`).
                for comp in ast.lists.iter::<StmtId>(x.expansions) {
                    if ast.stmts.get(comp).kind() != StmtKind::CompoundStmt {
                        continue;
                    }
                    for st in ast.lists.iter::<StmtId>(ast.stmts.compound_body(comp)).take(1) {
                        if ast.stmts.get(st).kind() == StmtKind::DeclStmt {
                            for d in ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(st)) {
                                push_decl_exprs(ast, d, stack, true);
                            }
                        }
                    }
                }
            }
            ExpansionForm::Enumerating | ExpansionForm::Dependent => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_extents_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<WrittenExtents<'_>>();
    }

    #[test]
    fn extent_memo_lazy_allocation_and_exact_bytes() {
        let mut memo = ExtentMemo::default();
        assert_eq!(memo.allocated_bytes(), 0);

        let n = 100;
        let e1 = ExprId::new(1);
        let e2 = ExprId::new(2);
        let max_loc = Loc::from_raw(u32::MAX);

        memo.record_first(&[e1], Some(max_loc), 0, MAX_STEPS, n);
        memo.record_first(&[e2], None, 0, MAX_STEPS, n);
        assert_eq!(memo.get_first(e1), Cached::Hit(Some(max_loc), 0));
        assert_eq!(memo.get_first(e2), Cached::Hit(None, 0));
        assert_eq!(memo.get_first(ExprId::new(3)), Cached::Miss);
        assert_eq!(memo.allocated_bytes(), 9 * n);

        memo.record_last(&[e1], Some(Loc::from_raw(42)), 0, MAX_STEPS, n);
        assert_eq!(memo.get_last(e1), Cached::Hit(Some(Loc::from_raw(42)), 0));
        assert_eq!(memo.allocated_bytes(), 17 * n);

        memo.record_written(&[e1], Some(e2), 0, MAX_STEPS, n);
        memo.record_written(&[e2], None, 0, MAX_STEPS, n);
        assert_eq!(memo.get_written(e1), Cached::Hit(Some(e2), 0));
        assert_eq!(memo.get_written(e2), Cached::Hit(None, 0));
        assert_eq!(memo.allocated_bytes(), 25 * n);
    }
}
