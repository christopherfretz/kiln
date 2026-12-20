//! Selection-place performers (spec/ast.md §18.14.12).
//!
//! Every selection-place link in `kiln_sema` and `kiln_parse` flows through a
//! [`Performer`] value constructed exclusively in this module. A `Performer`
//! pairs an optional [`SelectionPlace`] with the head token/node [`Loc`] read
//! from the AST or token stream (never from the row) and a [`SiteKind`].
//!
//! No other production module in `kiln_sema` or `kiln_parse` constructs
//! `SelectionPlace::{Written, Spec, SpecEntry, TokenLess}`. A construct whose
//! head row handle is not yet threaded through produces
//! [`Performer::unswept`], flagging its keys `PLACE_INCOMPLETE` with the
//! matching `unswept:*` reason instead of guessing from a row-table range or
//! ambient state.

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::written_refs::{
    PatternNode, PlaceIncomplete, SelectionPlace, SpecRefId, TokenLessCause, TokenLessId,
    TokenLessRole, WrittenRefId, WrittenRefs,
};
use kiln_ast::{DeclId, ExprId};
use kiln_source::Loc;

use crate::Sema;
use crate::written_keys::SelectionHome;

/// Syntactic category of a selection performer (spec/ast.md §18.14.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SiteKind {
    /// Written call, member call, operator, or address of an overload set.
    ExprRow,
    /// Type-headed construct (declaration, cast, functional cast, type operand,
    /// `new T`, `catch`, base specifier, or mem-initializer).
    TypeHead,
    /// Implicit conversion by converting constructor or conversion function.
    Conversion,
    /// Compiler-initiated hook or on-demand token-less construct.
    Hook,
    /// Instantiation replay of a pattern construct.
    SpecReplay,
    /// Selection that would have borrowed an ambient declared place.
    Ambient,
}

impl SiteKind {
    /// The `unswept:*` [`PlaceIncomplete`] reason for a performer of this kind
    /// that carries no row handle.
    #[inline]
    #[must_use]
    pub const fn unswept_reason(self) -> PlaceIncomplete {
        match self {
            Self::TypeHead => PlaceIncomplete::UnsweptTypeHead,
            Self::SpecReplay => PlaceIncomplete::UnsweptSpecReplay,
            Self::Hook | Self::Conversion | Self::ExprRow => PlaceIncomplete::UnsweptHook,
            Self::Ambient => PlaceIncomplete::UnsweptAmbient,
        }
    }
}

/// Row handle captured when the type-specifier parser records a specifier's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub enum TypeHeadRow {
    /// A written-reference row pushed during parsing.
    Written(WrittenRefId),
    /// A per-specialization row pushed during instantiation.
    Spec(SpecRefId),
}

/// The head row and token location of a parsed type specifier, carried on
/// [`crate::declspec::DeclSpec`] and parsed type-id/base/mem-init structs
/// rather than ambient parser or sema state (spec/ast.md §18.14.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct TypeHead {
    /// The row returned when recording this type specifier.
    pub row: TypeHeadRow,
    /// Location of the type-name (or template-name) token, read from the token
    /// stream when the specifier was parsed.
    pub name_loc: Loc,
}

impl TypeHead {
    /// Builds a [`TypeHead`] from a written-reference handle and its name token
    /// location.
    #[inline]
    #[must_use]
    pub const fn written(id: WrittenRefId, name_loc: Loc) -> Self {
        Self { row: TypeHeadRow::Written(id), name_loc }
    }

    /// Builds a [`TypeHead`] from a per-specialization row handle and its name
    /// token location.
    #[inline]
    #[must_use]
    pub const fn spec(id: SpecRefId, name_loc: Loc) -> Self {
        Self { row: TypeHeadRow::Spec(id), name_loc }
    }
}

/// A selection performer carrying its optional head [`SelectionPlace`], its
/// AST/token head location, and its [`SiteKind`] (spec/ast.md §18.14.12).
///
/// Fields are private so places are built only through the constructors in
/// this module and consumed only by the routing sink and node-keyed recorders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Performer {
    place: Option<SelectionPlace>,
    head: Loc,
    kind: SiteKind,
}

impl Performer {
    /// A performer without a row handle: flags attempts routed to it with
    /// `kind.unswept_reason()`.
    #[inline]
    #[must_use]
    pub const fn unswept(kind: SiteKind) -> Self {
        Self { place: None, head: Loc::INVALID, kind }
    }

    /// The one place-carrying constructor ("head or refuse", spec/ast.md
    /// §18.14.12): a performer whose AST/token `head` is invalid has nothing
    /// to tie its row to, so it refuses as [`Self::unswept`] with `kind`'s
    /// reason instead of carrying `place` (it never links).
    #[inline]
    #[must_use]
    const fn placed(place: SelectionPlace, head: Loc, kind: SiteKind) -> Self {
        if head.is_valid() { Self { place: Some(place), head, kind } } else { Self::unswept(kind) }
    }

    /// Builds a performer from a parser-captured [`TypeHead`].
    #[inline]
    #[must_use]
    pub const fn from_type_head(th: TypeHead) -> Self {
        let place = match th.row {
            TypeHeadRow::Written(id) => SelectionPlace::Written(id),
            TypeHeadRow::Spec(id) => SelectionPlace::Spec(id),
        };
        Self::placed(place, th.name_loc, SiteKind::TypeHead)
    }

    /// Builds a performer for an expression's own written row at AST/token
    /// location `head`.
    #[inline]
    #[must_use]
    pub const fn written_expr(id: WrittenRefId, head: Loc) -> Self {
        Self::placed(SelectionPlace::Written(id), head, SiteKind::ExprRow)
    }

    /// Builds a performer for a written type/declarator/base/mem-init row at
    /// token location `head`.
    #[inline]
    #[must_use]
    pub const fn written_type(id: WrittenRefId, head: Loc) -> Self {
        Self::placed(SelectionPlace::Written(id), head, SiteKind::TypeHead)
    }

    /// Builds a performer for an expression's own per-specialization row at
    /// AST/token location `head`.
    #[inline]
    #[must_use]
    pub const fn spec_expr(id: SpecRefId, head: Loc) -> Self {
        Self::placed(SelectionPlace::Spec(id), head, SiteKind::ExprRow)
    }

    /// Builds a performer for a per-specialization type row at location `head`.
    #[inline]
    #[must_use]
    pub const fn spec_type(id: SpecRefId, head: Loc) -> Self {
        Self::placed(SelectionPlace::Spec(id), head, SiteKind::TypeHead)
    }

    /// Builds a performer from the [`TokenLessId`] returned by the call that
    /// created the row and the construct's AST/token location `head`.
    #[inline]
    #[must_use]
    pub const fn token_less(id: TokenLessId, head: Loc, kind: SiteKind) -> Self {
        Self::placed(SelectionPlace::TokenLess(id), head, kind)
    }

    /// Builds a performer for an implicit converting constructor or conversion
    /// function row at `head`.
    #[inline]
    #[must_use]
    pub const fn conversion(id: TokenLessId, head: Loc) -> Self {
        Self::token_less(id, head, SiteKind::Conversion)
    }

    /// Builds a performer for a compiler-initiated hook or on-demand site row
    /// at `head`.
    #[inline]
    #[must_use]
    pub const fn hook(id: TokenLessId, head: Loc) -> Self {
        Self::token_less(id, head, SiteKind::Hook)
    }

    /// True when this performer carries a concrete [`SelectionPlace`].
    #[inline]
    #[must_use]
    pub const fn is_placed(self) -> bool {
        self.place.is_some()
    }

    /// The site kind of this performer.
    #[inline]
    #[must_use]
    pub const fn kind(self) -> SiteKind {
        self.kind
    }

    /// The carried selection place, if any (for the routing sink).
    #[inline]
    pub(crate) const fn place(self) -> Option<SelectionPlace> {
        self.place
    }

    /// The AST/token head location (for the verifier head check).
    #[inline]
    pub(crate) const fn head(self) -> Loc {
        self.head
    }

    /// The `unswept:*` reason to record when `self.place()` is `None`.
    #[inline]
    pub(crate) const fn unswept_reason(self) -> PlaceIncomplete {
        self.kind.unswept_reason()
    }

    /// Underlying written pattern entry for node-keyed pattern recorders.
    #[inline]
    pub(crate) fn written_pattern_entry(self, refs: &WrittenRefs) -> Option<WrittenRefId> {
        match self.place {
            Some(SelectionPlace::Written(e) | SelectionPlace::SpecEntry { entry: e, .. }) => {
                Some(e)
            }
            Some(SelectionPlace::Spec(sid)) => Some(refs.spec(sid).entry),
            _ => None,
        }
    }

    /// Direct written entry when `self` holds `SelectionPlace::Written(id)`.
    #[inline]
    pub(crate) const fn direct_written_entry(self) -> Option<WrittenRefId> {
        match self.place {
            Some(SelectionPlace::Written(e)) => Some(e),
            _ => None,
        }
    }
}

impl Sema<'_, '_> {
    /// Converts a parser-captured `Option<TypeHead>` into an `Option<Performer>`
    /// (returns `None` when substitution keys are off or `head` is `None`).
    #[inline]
    pub fn performer_from_type_head(&self, head: Option<TypeHead>) -> Option<Performer> {
        if !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        head.map(Performer::from_type_head)
    }

    /// Converts a parser-captured `Option<TypeHead>` into a [`Performer`],
    /// refusing with [`Performer::unswept(SiteKind::TypeHead)`] when the type
    /// specifier has no written row (such as `decltype(...)`) rather than
    /// falling through to `None` -> `Unplaced`.
    #[inline]
    pub fn performer_from_type_head_or_unswept(&self, head: Option<TypeHead>) -> Performer {
        head.map_or(Performer::unswept(SiteKind::TypeHead), Performer::from_type_head)
    }

    /// Builds a [`Performer`] for a written row handle and its AST/token `head`.
    #[inline]
    pub fn performer_from_written(&self, id: WrittenRefId, head: Loc) -> Performer {
        Performer::written_type(id, head)
    }

    /// Records the node-keyed handle of a token-less conversion row created for
    /// `expr` (written strictly from the `TokenLessId` returned by the creator).
    #[inline]
    pub(crate) fn note_expr_token_less(&mut self, expr: ExprId, tl: TokenLessId, is_udc: bool) {
        if self.ast.written_refs.subst_keys_on() {
            self.key_scopes.expr_token_less.insert(expr, (tl, is_udc));
        }
    }

    /// Records the live `SpecRefId` pushed for `(spec, entry)` so pattern-entry
    /// replays inside `spec` can resolve the exact per-specialization row by
    /// keyed lookup rather than a table scan.
    #[inline]
    pub(crate) fn note_spec_row_for_entry(
        &mut self,
        spec: DeclId,
        entry: WrittenRefId,
        sid: SpecRefId,
    ) {
        if self.ast.written_refs.subst_keys_on() {
            let spec = self.ast.first(spec);
            self.key_scopes.spec_row_by_entry.insert((spec, entry), sid);
        }
    }

    /// Looks up a UDC (`ConvertingCtor` / `ConversionFunction`) performer for
    /// conversion result `expr`, unwrapping only implicit wrapper nodes built
    /// on top of `stop_at` (never descending into `stop_at` or sub-operands).
    pub(crate) fn udc_performer_of_expr(&self, expr: ExprId, stop_at: ExprId) -> Option<Performer> {
        self.token_less_performer_of_expr_inner(expr, Some(stop_at), true)
    }

    /// Looks up a UDC (`ConvertingCtor` / `ConversionFunction`) performer for
    /// a newly built conversion expression `expr` with no prior expression
    /// operand (such as copy-list-initialization `{...}`).
    pub(crate) fn udc_performer_of_new_expr(&self, expr: ExprId) -> Option<Performer> {
        self.token_less_performer_of_expr_inner(expr, None, true)
    }

    /// Looks up a UDC or `BuiltinConversion` performer for conversion result
    /// `expr`, unwrapping only implicit wrapper nodes built on top of `stop_at`.
    pub(crate) fn token_less_performer_of_expr(
        &self,
        expr: ExprId,
        stop_at: Option<ExprId>,
    ) -> Option<Performer> {
        self.token_less_performer_of_expr_inner(expr, stop_at, false)
    }

    fn token_less_performer_of_expr_inner(
        &self,
        expr: ExprId,
        stop_at: Option<ExprId>,
        udc_only: bool,
    ) -> Option<Performer> {
        if !self.ast.written_refs.subst_keys_on() || self.key_scopes.expr_token_less.is_empty() {
            return None;
        }
        let mut cur = expr;
        for _ in 0..8 {
            if Some(cur) == stop_at {
                return None;
            }
            if let Some(&(tl, is_udc)) = self.key_scopes.expr_token_less.get(&cur)
                && (!udc_only || is_udc)
                && self.ast.written_refs.is_selection_place_live(SelectionPlace::TokenLess(tl))
            {
                let head = self.ast.exprs.get(cur).loc();
                let kind = if is_udc { SiteKind::Conversion } else { SiteKind::Hook };
                return Some(Performer::token_less(tl, head, kind));
            }
            let k = self.ast.exprs.get(cur).kind();
            match k {
                ExprKind::CXXBindTemporaryExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::ImplicitCastExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::ConstantExpr => {
                    let next = self.ast.exprs.operand(cur);
                    if next == cur {
                        break;
                    }
                    cur = next;
                }
                _ => break,
            }
        }
        None
    }

    /// Converts a carried pattern `WrittenRefId` and its AST/token `head` into
    /// a [`Performer`] for the current home:
    /// - `Unit`: `Written(entry)`
    /// - `Entity { synth_class: Some(cls), .. }`: `Written(entry)` if `entry`'s
    ///   `enclosing` chain reaches `cls`, else `Spec` (if keyed) or `SpecEntry`
    /// - `Entity { entity, synth_class: None }`: `Spec(sid)` when a live
    ///   per-specialization row is keyed for `(entity, entry)`, else
    ///   `SpecEntry { spec: entity, entry }`
    /// - `Key(_)` / `Exempt(_)`: `None`
    pub(crate) fn performer_for_pattern_entry(
        &self,
        entry: WrittenRefId,
        head: Loc,
        kind: SiteKind,
    ) -> Option<Performer> {
        if !self.ast.written_refs.is_selection_place_live(SelectionPlace::Written(entry)) {
            return None;
        }
        match self.selection_home() {
            SelectionHome::Unit => {
                Some(Performer::placed(SelectionPlace::Written(entry), head, kind))
            }
            SelectionHome::Entity { entity, synth_class } => {
                if let Some(cls) = synth_class {
                    let target = self.ast.first(cls);
                    let mut cur = self.ast.written_refs.get(entry).enclosing;
                    for _ in 0..32 {
                        let Some(d) = cur else { break };
                        if self.ast.first(d) == target {
                            return Some(Performer::placed(
                                SelectionPlace::Written(entry),
                                head,
                                kind,
                            ));
                        }
                        cur = self
                            .ast
                            .written_refs
                            .prototype_param_owner(d)
                            .or_else(|| self.ast.decls.get(d).ctx());
                    }
                }
                if let Some(&sid) = self.key_scopes.spec_row_by_entry.get(&(entity, entry))
                    && self.ast.written_refs.is_selection_place_live(SelectionPlace::Spec(sid))
                {
                    return Some(Performer::placed(SelectionPlace::Spec(sid), head, kind));
                }
                Some(Performer::placed(
                    SelectionPlace::SpecEntry { spec: entity, entry },
                    head,
                    kind,
                ))
            }
            SelectionHome::Key(_) | SelectionHome::Exempt(_) => None,
        }
    }

    /// Reads the head location of an AST node for `PatternNode` variants whose
    /// node directly holds its own token location (`Expr`, `Oper`, `Type`,
    /// `Template`). Never reads from `WrittenRef`.
    fn ast_pattern_node_head(&self, node: PatternNode) -> Option<Loc> {
        match node {
            PatternNode::Expr(e) | PatternNode::ExprRow(e) | PatternNode::Oper(e, _) => {
                let l = self.ast.exprs.get(e).loc();
                l.is_valid().then_some(l)
            }
            PatternNode::Type(_, l) | PatternNode::Template(_, l) => l.is_valid().then_some(l),
            PatternNode::Decl(d) => {
                let l = self.ast.decls.get(d).loc();
                l.is_valid().then_some(l)
            }
            PatternNode::DeclType(_)
            | PatternNode::ExprType(_)
            | PatternNode::Base(_, _)
            | PatternNode::MemInit(_, _) => None,
        }
    }

    /// Resolves a recorded `PatternNode` directly into the current home's
    /// [`Performer`], reading `head` from the carried pattern head table or
    /// AST node (never from the row).
    pub(crate) fn pattern_node_performer(
        &self,
        node: PatternNode,
        kind: SiteKind,
    ) -> Option<Performer> {
        if !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        let entry = self.ast.written_refs.pattern_entry(node)?;
        let head = self
            .ast
            .written_refs
            .pattern_head(node)
            .or_else(|| self.ast_pattern_node_head(node))?;
        self.performer_for_pattern_entry(entry, head, kind)
    }

    /// Resolves the qualifier of `node` into the current home's [`Performer`]
    /// using the AST-derived `nns_head` (for `QualLink::Entry(q)`) or
    /// `node_head` (when `node` carries no separate qualifier entry). Never
    /// reads a head location from `WrittenRef`; returns `unswept(SpecReplay)`
    /// if the head location is unavailable.
    pub(crate) fn pattern_qualifier_performer(
        &self,
        node: PatternNode,
        nns_head: Loc,
        node_head: Loc,
    ) -> Option<Performer> {
        if !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        let w = self.ast.written_refs.pattern_entry(node)?;
        if let kiln_ast::written_refs::QualLink::Entry(q) =
            self.ast.written_refs.get(w).qualifier.link()
        {
            if nns_head.is_valid() {
                self.performer_for_pattern_entry(q, nns_head, SiteKind::SpecReplay)
            } else {
                Some(Performer::unswept(SiteKind::SpecReplay))
            }
        } else {
            let head = self
                .ast
                .written_refs
                .pattern_head(node)
                .or_else(|| self.ast_pattern_node_head(node))
                .or_else(|| node_head.is_valid().then_some(node_head));
            match head {
                Some(h) => self.performer_for_pattern_entry(w, h, SiteKind::SpecReplay),
                None => Some(Performer::unswept(SiteKind::SpecReplay)),
            }
        }
    }

    /// Resolves the qualifier of the pattern member access `e` (`p->C<T>::m`,
    /// `r.C<T>::f()`, `this->B::m`, `p->C<T>::~D()`) into the current home's
    /// [`Performer`]: the qualifier entry of the access's own pattern row
    /// (`PatternNode::Expr` for a dependent access, else
    /// `PatternNode::ExprRow`) at the AST-derived `nns_head`, through
    /// [`Self::pattern_qualifier_performer`]. Refuses with
    /// `unswept(SpecReplay)` when the access has no pattern row; an invalid
    /// `nns_head` (a non-dependent qualifier records no written occurrence to
    /// read a head from) refuses the same way.
    pub(crate) fn member_qualifier_performer(
        &self,
        e: ExprId,
        nns_head: Loc,
        node_head: Loc,
    ) -> Option<Performer> {
        if !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        let refs = &self.ast.written_refs;
        let Some(node) = [PatternNode::Expr(e), PatternNode::ExprRow(e)]
            .into_iter()
            .find(|&n| refs.pattern_entry(n).is_some())
        else {
            return Some(Performer::unswept(SiteKind::SpecReplay));
        };
        self.pattern_qualifier_performer(node, nns_head, node_head)
    }

    /// Resolves a carried `LambdaCapture` or `DeclInit` token-less row caused
    /// by `first_decl` in the current home (or for a closure capture field,
    /// inside its closure's synthesized special member).
    fn token_less_decl_performer(&self, first_decl: DeclId) -> Option<Performer> {
        let home = self.selection_home();
        for (tl_id, row) in
            self.ast.written_refs.token_less_ids_for_cause(TokenLessCause::Decl(first_decl))
        {
            if !matches!(row.role, TokenLessRole::LambdaCapture | TokenLessRole::DeclInit) {
                continue;
            }
            let ok = match home {
                SelectionHome::Unit => row.spec.is_none(),
                SelectionHome::Entity { entity, synth_class } => {
                    if let Some(cls) = synth_class
                        && row.role == TokenLessRole::LambdaCapture
                        && self
                            .ast
                            .decls
                            .get(first_decl)
                            .ctx()
                            .is_some_and(|p| self.ast.first(p) == self.ast.first(cls))
                    {
                        true
                    } else if let Some(s) = row.spec {
                        self.ast.first(s) == entity
                    } else {
                        synth_class.is_some()
                            && row.holder.is_some_and(|h| self.ast.first(h) == entity)
                    }
                }
                SelectionHome::Key(_) => true,
                SelectionHome::Exempt(_) => false,
            };
            if ok {
                let head = if row.role == TokenLessRole::LambdaCapture {
                    self.lambda_capture_field_loc_index(first_decl)
                        .map_or_else(|| self.ast.decls.get(first_decl).loc(), |(_, at, _)| at)
                } else {
                    self.ast.decls.get(first_decl).loc()
                };
                return Some(Performer::hook(tl_id, head));
            }
        }
        None
    }

    /// Resolves the carried `PatternNode::DeclType` entry for `decl` (walking
    /// `instantiated_from` / pattern template) into the current home's
    /// [`Performer`], or a carried `LambdaCapture`/`DeclInit` token-less row.
    ///
    /// For defaulted comparison operators (`==`, `<=>`, `!=`) without a
    /// written return-type entry, checks the operator's own declarator-id
    /// row (`PatternNode::Decl`) whose head is the operator token — never a
    /// parameter's type row. Any other declaration without a carried type row
    /// (such as a `decltype(...)` specifier) refuses with
    /// [`Performer::unswept(SiteKind::TypeHead)`] rather than returning `None`.
    pub(crate) fn decl_type_performer(&self, decl: DeclId) -> Performer {
        use kiln_ast::names::OverloadedOperator as OO;
        if !self.ast.written_refs.subst_keys_on() {
            return Performer::unswept(SiteKind::TypeHead);
        }
        let mut cur = Some(decl);
        for _ in 0..8 {
            let Some(d) = cur else { break };
            let first = self.ast.first(d);
            if let Some(p) = self
                .pattern_node_performer(PatternNode::DeclType(first), SiteKind::TypeHead)
                .or_else(|| {
                    self.pattern_node_performer(PatternNode::DeclType(d), SiteKind::TypeHead)
                })
            {
                return p;
            }
            if let Some(p) = self.token_less_decl_performer(first) {
                return p;
            }
            if self.is_defaulted_cmp(d)
                && matches!(
                    self.ast.decls.get(first).name().as_operator(),
                    Some(OO::EqualEqual | OO::Spaceship | OO::ExclaimEqual)
                )
                && let Some(p) = self
                    .pattern_node_performer(PatternNode::Decl(first), SiteKind::TypeHead)
                    .or_else(|| {
                        self.pattern_node_performer(PatternNode::Decl(d), SiteKind::TypeHead)
                    })
            {
                return p;
            }
            if self.kind_of(d) == DeclKind::ParmVar
                && let Some(fn_decl) = self.ast.decls.get(d).ctx()
                && let Some(fn_data) = self.ast.decls.function(fn_decl)
                && let Some(idx) = self
                    .ast
                    .lists
                    .iter::<DeclId>(fn_data.params)
                    .position(|p| p == d || self.ast.first(p) == first)
            {
                let pat_fn = self
                    .ast
                    .instantiated_from(fn_decl)
                    .or_else(|| self.ast.instantiated_from(self.ast.first(fn_decl)))
                    .or_else(|| {
                        self.ast.spec_info(fn_decl).and_then(|(_, s)| {
                            self.ast.template_info(s.from).and_then(|t| t.pattern).or(Some(s.from))
                        })
                    });
                if let Some(pf) = pat_fn
                    && let Some(pf_data) = self.ast.decls.function(pf)
                {
                    let pat_params: Vec<DeclId> =
                        self.ast.lists.iter::<DeclId>(pf_data.params).collect();
                    if let Some(&pat_p) = pat_params.get(idx).or_else(|| pat_params.last())
                        && pat_p != d
                        && self.ast.first(pat_p) != first
                    {
                        cur = Some(pat_p);
                        continue;
                    }
                }
            }
            cur = self
                .ast
                .instantiated_from(d)
                .or_else(|| self.ast.instantiated_from(first))
                .or_else(|| {
                    self.ast.spec_info(d).and_then(|(_, s)| {
                        self.ast.template_info(s.from).and_then(|t| t.pattern).or(Some(s.from))
                    })
                })
                .filter(|&src| src != d && src != first);
        }
        Performer::unswept(SiteKind::TypeHead)
    }

    /// Resolves the carried `PatternNode::Base` entry for class `owner` at
    /// `loc` (walking `instantiated_from` / pattern) into the current home's
    /// [`Performer`].
    pub(crate) fn base_performer(&self, owner: DeclId, loc: Loc) -> Option<Performer> {
        if !loc.is_valid() || !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        let mut cur = Some(owner);
        for _ in 0..8 {
            let Some(d) = cur else { break };
            let first = self.ast.first(d);
            if let Some(p) =
                self.pattern_node_performer(PatternNode::Base(first, loc), SiteKind::TypeHead)
            {
                return Some(p);
            }
            cur = self
                .ast
                .instantiated_from(d)
                .or_else(|| self.ast.instantiated_from(first))
                .or_else(|| {
                    self.ast.spec_info(d).and_then(|(_, s)| {
                        self.ast.template_info(s.from).and_then(|t| t.pattern).or(Some(s.from))
                    })
                })
                .filter(|&src| src != d && src != first);
        }
        None
    }

    /// Resolves the carried `PatternNode::Base` entry matching base class
    /// `base_rec` of class `owner` (used by implicit special members).
    pub(crate) fn base_type_performer(&self, owner: DeclId, base_rec: DeclId) -> Option<Performer> {
        if !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        let base_first = self.ast.first(base_rec);
        let def = self.ast.definition(owner).unwrap_or(owner);
        for b in self.ast.decls.bases(def, &self.ast.lists) {
            if let Some(bt) = self.ast.types.as_record(b.ty)
                && self.ast.first(bt) == base_first
                && let Some(p) = self.base_performer(owner, b.loc)
            {
                return Some(p);
            }
        }
        None
    }

    /// Resolves the carried `PatternNode::MemInit` entry for constructor `ctor`
    /// at `loc` (walking `instantiated_from` / pattern) into the current home's
    /// [`Performer`].
    pub(crate) fn mem_init_performer(&self, ctor: DeclId, loc: Loc) -> Option<Performer> {
        if !loc.is_valid() || !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        let mut cur = Some(ctor);
        for _ in 0..8 {
            let Some(d) = cur else { break };
            let first = self.ast.first(d);
            if let Some(p) =
                self.pattern_node_performer(PatternNode::MemInit(first, loc), SiteKind::TypeHead)
            {
                return Some(p);
            }
            cur = self
                .ast
                .instantiated_from(d)
                .or_else(|| self.ast.instantiated_from(first))
                .filter(|&src| src != d && src != first);
        }
        None
    }

    /// Resolves the `ExprType` entry for a type-naming expression `expr`
    /// (transient `local_expr_types`, else carried `PatternNode::ExprType`)
    /// into the current home's [`Performer`].
    #[inline]
    pub(crate) fn expr_type_performer(&self, expr: ExprId) -> Option<Performer> {
        if !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        if let Some(&(entry, head)) = self.key_scopes.local_expr_types.get(&expr)
            && entry.index() < self.ast.written_refs.len()
        {
            return self.performer_for_pattern_entry(entry, head, SiteKind::TypeHead);
        }
        self.pattern_node_performer(PatternNode::ExprType(expr), SiteKind::TypeHead)
    }

    /// Resolves the operand/operator/callee row for expression `expr`
    /// (transient `local_expr_rows`, else carried `PatternNode::ExprRow`,
    /// else `PatternNode::Expr`, else `PatternNode::Oper(expr, 0)`) into the
    /// current home's [`Performer`].
    #[inline]
    pub(crate) fn expr_row_performer(&self, expr: ExprId) -> Option<Performer> {
        if !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        if let Some(&(entry, head)) = self.key_scopes.local_expr_rows.get(&expr)
            && entry.index() < self.ast.written_refs.len()
        {
            return self.performer_for_pattern_entry(entry, head, SiteKind::ExprRow);
        }
        self.pattern_node_performer(PatternNode::ExprRow(expr), SiteKind::ExprRow)
            .or_else(|| self.pattern_node_performer(PatternNode::Expr(expr), SiteKind::ExprRow))
            .or_else(|| self.pattern_node_performer(PatternNode::Oper(expr, 0), SiteKind::ExprRow))
    }

    /// Finds an already-recorded live token-less row id matching `(loc, role, index)`
    /// in the current home.
    pub(crate) fn existing_token_less_id_indexed(
        &self,
        loc: Loc,
        role: TokenLessRole,
        index: u32,
    ) -> Option<TokenLessId> {
        self.existing_token_less_id_matching(loc, role, Some(index), None)
    }

    /// Finds an already-recorded live token-less row matching `(loc, role)` in
    /// the current home and returns its [`Performer`] with `head = loc`.
    pub(crate) fn existing_token_less_performer(
        &self,
        loc: Loc,
        role: TokenLessRole,
    ) -> Option<Performer> {
        self.existing_token_less_id_matching(loc, role, None, None)
            .map(|id| Performer::hook(id, loc))
    }

    /// Indexed twin of [`Self::existing_token_less_performer`].
    pub(crate) fn existing_token_less_performer_indexed(
        &self,
        loc: Loc,
        role: TokenLessRole,
        index: u32,
    ) -> Option<Performer> {
        self.existing_token_less_id_matching(loc, role, Some(index), None)
            .map(|id| Performer::hook(id, loc))
    }

    /// Entity-matched twin of [`Self::existing_token_less_performer`] so sites
    /// sharing a `loc` with different selected constructors (for example a pack
    /// expansion `Base<Ts>(args)...` or an aggregate initializer) never reuse a
    /// row for another constructor.
    pub(crate) fn existing_token_less_performer_with_entity(
        &self,
        loc: Loc,
        role: TokenLessRole,
        entity: DeclId,
    ) -> Option<Performer> {
        let canon = self.ast.first(entity);
        self.existing_token_less_id_matching(loc, role, None, Some(canon))
            .map(|id| Performer::hook(id, loc))
    }

    fn existing_token_less_id_matching(
        &self,
        loc: Loc,
        role: TokenLessRole,
        index: Option<u32>,
        want_entity: Option<DeclId>,
    ) -> Option<TokenLessId> {
        if !self.ast.written_refs.subst_keys_on() || !loc.is_valid() {
            return None;
        }
        let home = self.selection_home();
        let raw_len = self.ast.written_refs.token_less_len_raw();
        for i in (0..raw_len).rev() {
            let Some((id, row)) = self.ast.written_refs.token_less_id_at(i) else { continue };
            if row.role != role
                || row.loc != loc
                || index.is_some_and(|want| row.index != want)
                || want_entity.is_some_and(|want| row.entity != Some(want))
            {
                continue;
            }
            let home_ok = match home {
                SelectionHome::Unit => row.spec.is_none(),
                SelectionHome::Entity { entity, synth_class } => {
                    row.spec.is_some_and(|s| self.ast.first(s) == entity)
                        || (synth_class.is_some() && row.spec.is_none())
                }
                SelectionHome::Key(_) => true,
                SelectionHome::Exempt(_) => false,
            };
            if home_ok {
                return Some(id);
            }
        }
        None
    }
}
