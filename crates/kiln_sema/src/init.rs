//! Initialization ([dcl.init]): copy-, direct- and list-initialization
//! of scalars, references, arrays and aggregates (spec/sema.md §6).

use kiln_ast::decl::{DeclFlags, DeclKind, DefinitionBits, FieldData, TagKind};
use kiln_ast::expr::{CastKind, ExprKind, UnaryOp, ValueCategory};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use crate::Sema;
use crate::class::{ConstructSite, DeletedAs, InitStyle};
use crate::conv::{self, ConvCtx};

/// clang `InitializedEntity` kinds a failed initialization names: the
/// `{0:...}` select of `sema_init_conversion_failed` (spec/sema-conv.md
/// §5). `"0"` ("a variable") is the default, replaced through
/// [`Sema::init_entity`].
pub(crate) mod entity {
    /// `EK_Temporary`: "a value" (`T{x}`).
    pub(crate) const VALUE: &str = "3";
    /// `EK_New`: "a new value".
    pub(crate) const NEW: &str = "4";
    /// `EK_Member` / `EK_ParenAggInitMember`: "a member subobject".
    pub(crate) const MEMBER: &str = "5";
    /// `EK_ArrayElement`: "an array element".
    pub(crate) const ELEMENT: &str = "6";
    /// `EK_Base`: "a base class".
    pub(crate) const BASE: &str = "7";
    /// `EK_Exception`: "an exception object".
    pub(crate) const EXCEPTION: &str = "8";
    /// `EK_LambdaCapture`: "a lambda capture".
    pub(crate) const CAPTURE: &str = "9";
}

/// An initializer as written ([dcl.init.general]/1).
#[derive(Clone, Debug, kiln_snap::Snap)]
pub enum Initializer {
    /// `= expr`, or a single expression.
    Expr(ExprId),
    /// `( expr-list )`.
    Paren(Vec<ExprId>, Loc, Loc),
    /// `{ ... }` or `= { ... }`.
    List(InitList),
}

/// A braced-init-list.
#[derive(Clone, Debug, kiln_snap::Snap)]
pub struct InitList {
    /// The initializer-clauses.
    pub items: Vec<InitItem>,
    /// `{`.
    pub lbrace: Loc,
    /// `}`.
    pub rbrace: Loc,
    /// Formed again by substitution from the braces a pattern keeps
    /// ([`kiln_ast::ExprArena::is_braced_element`]), which were checked
    /// there: too many of them do not fail the substitution
    /// (spec/sema-templates.md §8.5).
    pub kept: bool,
}

/// One initializer-clause, possibly designated ([dcl.init.aggr]/3).
#[derive(Clone, Debug, kiln_snap::Snap)]
pub struct InitItem {
    /// `.x` / `[i]` designators (outermost first); empty when not
    /// designated.
    pub designator: Vec<Designator>,
    /// The clause.
    pub value: InitValue,
}

/// A designator.
#[derive(Copy, Clone, Debug, kiln_snap::Snap)]
pub enum Designator {
    /// `.name`: the name and its location, and where the designator
    /// begins (the `.`; the name of a GNU `name:`, or of a designator
    /// rebuilt from the tree).
    Field(Symbol, Loc, Loc),
    /// `[index]` (a GNU extension in C++).
    Index(ExprId, Loc),
    /// `[first ... last]` (a GNU extension): the bounds, the `[` and
    /// the `...`.
    Range(ExprId, ExprId, Loc, Loc),
}

impl Designator {
    /// The location of the designator (the name of `.name`, the `[`).
    pub fn loc(&self) -> Loc {
        match *self {
            Designator::Field(_, l, _)
            | Designator::Index(_, l)
            | Designator::Range(_, _, l, _) => l,
        }
    }

    /// The AST form (a `DesignatedInitExpr` designator).
    pub fn to_ast(&self) -> kiln_ast::expr::Designator {
        match *self {
            Designator::Field(name, loc, _) => kiln_ast::expr::Designator::Field { name, loc },
            Designator::Index(index, loc) => kiln_ast::expr::Designator::Index { index, loc },
            Designator::Range(first, last, loc, ellipsis) => {
                kiln_ast::expr::Designator::Range { first, last, loc, ellipsis }
            }
        }
    }
}

/// An initializer-clause.
#[derive(Clone, Debug, kiln_snap::Snap)]
pub enum InitValue {
    /// An assignment-expression.
    Expr(ExprId),
    /// A nested braced-init-list (`cycle`: `InitList` reaches
    /// `InitValue` again, spec/snap.md "Schema hash").
    List(#[snap(cycle)] InitList),
}

impl InitValue {
    fn loc(&self, s: &Sema<'_, '_>) -> Loc {
        match self {
            InitValue::Expr(e) => s.ast.exprs.get(*e).loc(),
            InitValue::List(l) => l.lbrace,
        }
    }
}

/// Whether a string literal may initialize an array of a given element
/// type ([dcl.init.string]/1; clang's `StringInitFailureKind`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StringInit {
    /// A string initialization.
    Ok,
    /// `signed char a[] = u8"..."` with `char8_t` on.
    Utf8IntoPlainChar,
    /// `char8_t a[] = "..."`.
    PlainIntoChar8,
    /// `wchar_t a[] = "..."`.
    NarrowIntoWide,
    /// `char a[] = L"..."`.
    WideIntoChar,
    /// `char16_t a[] = U"..."`.
    IncompatWide,
    /// Not a character array for this literal (clang `SIF_Other`).
    Other,
}

impl Sema<'_, '_> {
    /// The `StringLiteral` `e` is (through parentheses), if any.
    pub(crate) fn string_lit_of(&self, mut e: ExprId) -> Option<ExprId> {
        for _ in 0..64 {
            match self.ast.exprs.get(e).kind() {
                ExprKind::StringLiteral => return Some(e),
                ExprKind::ParenExpr => e = self.ast.exprs.operand(e),
                // clang `IsStringInit` (`IgnoreParens`): GNU `__extension__`.
                ExprKind::UnaryOperator if self.ast.exprs.unary_op(e) == UnaryOp::Extension => {
                    e = self.ast.exprs.operand(e);
                }
                _ => return None,
            }
        }
        None
    }

    /// Whether the string literal `s` may initialize an array of `elem`
    /// ([dcl.init.string]/1; clang `IsStringInit`). Only `Ok` makes it a
    /// string initialization: a braced list with any other answer is
    /// initialized element by element, and an unbraced one is diagnosed by
    /// the answer.
    pub(crate) fn string_init_compat(&self, elem: QualType, s: ExprId) -> StringInit {
        use kiln_ast::expr::StringKind as K;
        use kiln_ast::types::BuiltinType as B;
        if self.is_c() {
            return self.c_string_init_compat(elem, s);
        }
        let c = self.ast.types.canonical(elem);
        let b = self.ast.types.builtin(c.without_quals());
        let char_like = matches!(b, Some(B::Char | B::SChar | B::UChar));
        // clang `IsWideCharCompatible`, qualifiers ignored.
        let wide = matches!(b, Some(B::WChar | B::Char16 | B::Char32));
        let narrow = || {
            if char_like {
                StringInit::Ok
            } else if b == Some(B::Char8) {
                StringInit::PlainIntoChar8
            } else if wide {
                StringInit::NarrowIntoWide
            } else {
                StringInit::Other
            }
        };
        let wide_kind = |own: B| {
            if b == Some(own) {
                StringInit::Ok
            } else if char_like || b == Some(B::Char8) {
                StringInit::WideIntoChar
            } else if wide {
                StringInit::IncompatWide
            } else {
                StringInit::Other
            }
        };
        match self.ast.exprs.string_kind(s) {
            K::Utf8 if self.char8() => {
                // C++20 [dcl.init.string]/1 (P2513): `char8_t`, `char` and
                // `unsigned char` arrays take a UTF-8 literal.
                if matches!(b, Some(B::Char8 | B::Char | B::UChar)) {
                    StringInit::Ok
                } else if b == Some(B::SChar) {
                    StringInit::Utf8IntoPlainChar
                } else {
                    narrow()
                }
            }
            K::Ordinary | K::Utf8 | K::Unevaluated => narrow(),
            K::Wide => wide_kind(B::WChar),
            K::Utf16 => wide_kind(B::Char16),
            K::Utf32 => wide_kind(B::Char32),
        }
    }

    pub(crate) fn is_char_type(&self, t: QualType) -> bool {
        use kiln_ast::types::BuiltinType as B;
        matches!(
            self.ast.types.builtin(self.ast.types.canonical(t).without_quals()),
            Some(B::Char | B::SChar | B::UChar | B::Char8 | B::Char16 | B::Char32 | B::WChar)
        )
    }

    /// True for array types and aggregate classes ([dcl.init.aggr]/1);
    /// an incomplete class counts as one (its initialization is
    /// diagnosed as incomplete).
    pub(crate) fn is_aggregate(&self, t: QualType) -> bool {
        if self.ast.types.is_array(t) {
            return true;
        }
        let Some(r) = self.ast.types.as_record(t) else { return false };
        match self.ast.definition(r) {
            Some(d) => {
                let bits = self.defn_bits(d);
                !bits.contains(DefinitionBits::COMPLETE) || bits.contains(DefinitionBits::AGGREGATE)
            }
            None => true,
        }
    }

    /// [`Self::is_aggregate`] for list-initialization: a
    /// `std::initializer_list<E>` that happens to be an aggregate (a
    /// library without private members) is still built from a backing
    /// array ([dcl.init.list]/3.6, as clang and GCC do): `V a{{}}` passes a
    /// list of one value-initialized element, not an empty one.
    pub(crate) fn is_list_aggregate(&mut self, t: QualType) -> bool {
        self.is_aggregate(t)
            && (self.ast.types.as_record(t).is_none() || self.initializer_list_element(t).is_none())
    }

    /// Whether `ty` is a class whose definition is invalid (its
    /// instantiation failed, [temp.inst]/2): clang initializes no object
    /// of it and says nothing more (the failure was diagnosed).
    pub(crate) fn is_invalid_class(&self, ty: QualType) -> bool {
        self.ast
            .types
            .as_record(ty)
            .and_then(|r| self.ast.definition(r))
            .is_some_and(|d| self.ast.decls.get(d).has(DeclFlags::INVALID))
    }

    /// `init_from_list_at(ty, l, Some(entity))` where a copy of the list's
    /// single element begins at `begin` (a direct-list-initialized
    /// variable's name, the type of a `T{...}` temporary) rather than at
    /// the `{` (`direct_list_entity`, spec/ast.md §21.2).
    pub(crate) fn init_from_list_begun_at(
        &mut self,
        ty: QualType,
        l: &InitList,
        entity: Loc,
        begin: Loc,
    ) -> ExprId {
        let saved = self.direct_list_entity.replace((l.lbrace, begin));
        let e = self.init_from_list_at(ty, l, Some(entity));
        self.direct_list_entity = saved;
        e
    }

    /// Where the construction of the list `l` begins: the
    /// `direct_list_entity` recorded for it, else its `{`.
    fn list_copy_begin(&self, l: &InitList) -> Loc {
        match self.direct_list_entity {
            Some((lbrace, begin)) if lbrace == l.lbrace => begin,
            _ => l.lbrace,
        }
    }

    /// The copy `e` that the single element `x` of a braced list of its
    /// class (or a derived class) made ([dcl.init.list]/3.2) is that
    /// list's construction: list-flagged, from `begin` (the `{`, or a
    /// direct-list-initialized variable's name) to the `}` `rbrace`, as
    /// clang's `CXXConstructExpr ... list` (spec/ast.md §21.2, WP-2723).
    /// Nothing changes when no construction was made (a prvalue of the
    /// class initializes the object itself, [dcl.init.general]/16.6.1).
    /// `temporary`: the list is a written `T{x}` ([expr.type.conv]/2) whose
    /// construction is a `CXXTemporaryObjectExpr`. A list-flagged
    /// `CXXConstructExpr` is a bare list `{x}` to the substitution, which
    /// would initialize again from the list without the type (WP-5987).
    fn keep_list_copy_braces(
        &mut self,
        e: ExprId,
        x: ExprId,
        begin: Loc,
        rbrace: Loc,
        temporary: bool,
    ) -> ExprId {
        let mut c = e;
        while self.ast.exprs.get(c).kind() == ExprKind::ConstantExpr {
            c = self.ast.exprs.operand(c);
        }
        if c != x && self.ast.exprs.get(c).kind() == ExprKind::CXXConstructExpr {
            self.ast.exprs.set_construct_list_braces(c, begin, rbrace, temporary);
        }
        e
    }

    /// List-initialization of a non-aggregate class `ty` by a constructor
    /// ([dcl.init.list]/3.5, /3.7): the elements are the arguments (an
    /// empty list value-initializes). `None` when `ty` is not such a
    /// class. `at` is the entity; `temp_end` makes the call a
    /// `CXXTemporaryObjectExpr` (`T{...}`).
    pub(crate) fn list_construct(
        &mut self,
        ty: QualType,
        l: &InitList,
        style: InitStyle,
        at: Loc,
        temp_end: Option<Loc>,
    ) -> Option<ExprId> {
        self.list_construct_at(ty, l, style, at, temp_end, at)
    }

    /// [`Self::list_construct`] with the constructor call (and an access
    /// error) at `ctor_at`: clang `PerformConstructorInitialization` puts
    /// a variable's copy-list-initialization `S s = {a}` at the `{` (its
    /// `EqualLoc` side); overload and deletion errors stay at the entity
    /// `at`.
    fn list_construct_at(
        &mut self,
        ty: QualType,
        l: &InitList,
        style: InitStyle,
        at: Loc,
        temp_end: Option<Loc>,
        ctor_at: Loc,
    ) -> Option<ExprId> {
        let param_note = self.list_param_note.take();
        if let Some(r) = self.ast.types.as_record(ty) {
            // Whether it is an aggregate needs its definition.
            self.instantiate_for_init(r, at);
        }
        if self.is_error_type(ty)
            || self.ast.types.as_record(ty).is_none()
            || self.is_list_aggregate(ty)
        {
            return None;
        }
        // [dcl.init.list]/3.1: a designated-initializer-list needs an
        // aggregate class, before any constructor is considered (clang
        // `FK_DesignatedInitForNonAggregate`, ahead of phase 1).
        if l.items.iter().any(|i| !i.designator.is_empty()) {
            return Some(self.designated_non_aggregate(ty, l, at));
        }
        if let [InitItem { value: InitValue::Expr(x), designator }] = l.items.as_slice()
            && designator.is_empty()
            && self.clang_compat < 22
            && self.std >= kiln_lex::Std::Cxx11
            && !self.expr_is_type_dependent(*x)
            && self.is_class_or_derived_at(*x, ty, l.lbrace)
        {
            // [dcl.init.list]/3.2 as clang 19 applies DR1467 to every class
            // (not only aggregates): a single element of the class or a
            // derived class initializes the object, copy-initialized for
            // copy-list-initialization (explicit constructors are not
            // candidates) and direct-initialized for direct-list; no
            // initializer-list constructor is considered. clang 20+
            // (CWG2137) keeps it to aggregates: a non-aggregate goes through
            // [over.match.list] like any other list. A C++11 rule: C++03
            // has no list-initialization of a non-aggregate.
            let ctx = if style == InitStyle::DirectList {
                ConvCtx::DirectInitialization
            } else {
                ConvCtx::Initialization
            };
            let e = self.init_from_expr(ty, *x, ctx, at);
            let temporary = temp_end.is_some();
            return Some(self.keep_list_copy_braces(e, *x, ctor_at, l.rbrace, temporary));
        }
        // [dcl.init.list]/3.5-3.6: an empty list value-initializes a class
        // with a default constructor; only an `initializer_list<E>` without
        // one is list-initialized from `{}` (an empty backing array, CWG1070).
        if (!l.items.is_empty()
            || self.initializer_list_element(ty).is_some() && !self.list_has_default_ctor(ty))
            && let Some(e) = self.std_initializer_list_init(ty, l, at)
        {
            return Some(e);
        }
        let copy_list_collecting = (style == InitStyle::CopyList) && self.push_attempt_collector();
        if let Some(e) =
            self.init_list_ctor_init(ty, l, style, at, temp_end, ctor_at, param_note.as_ref())
        {
            self.finish_copy_list_attempts(copy_list_collecting, Some(at), None);
            return Some(e);
        }
        // clang 20+ (CWG2137, the single-element copy above gone): in phase
        // 2, a lone prvalue element of the class itself initializes the
        // object directly ([dcl.init.general]/16.6.1, clang
        // `TryConstructorInitialization`), except for a base subobject.
        if let [InitItem { value: InitValue::Expr(x), .. }] = l.items.as_slice()
            && self.clang_compat >= 22
            && !matches!(self.ctor_entity, Some((crate::class::InitEntity::Base { .. }, _)))
            && self.is_prvalue_of_class(*x, ty)
        {
            let ctx = if style == InitStyle::DirectList {
                ConvCtx::DirectInitialization
            } else {
                ConvCtx::Initialization
            };
            let res = self.init_from_expr(ty, *x, ctx, at);
            self.finish_copy_list_attempts(copy_list_collecting, Some(at), None);
            return Some(res);
        }
        let mut args = Vec::with_capacity(l.items.len());
        for item in &l.items {
            match &item.value {
                InitValue::Expr(e) => args.push(*e),
                // A nested braced-init-list is an argument converted by
                // [over.ics.list] (WP-152): the call-argument placeholder,
                // as for `T x({...})`.
                InitValue::List(n) => args.push(self.act_on_braced_arg(n.clone())),
            }
        }
        if args.iter().any(|&a| self.expr_is_type_dependent(a)) {
            for &a in &args {
                let _ = self.take_braced_arg(a);
            }
            self.finish_copy_list_attempts(copy_list_collecting, None, None);
            return None;
        }
        let mut site = ConstructSite::at(at);
        site.temp_end = temp_end;
        // The construction ends at the list's `}` (clang's
        // `CXXConstructExpr ... list` range, spec/ast.md §21.2); a
        // `T{...}` keeps its own end.
        if temp_end.is_none() {
            site.rparen = Some(l.rbrace);
        }
        site.loc = ctor_at;
        site.sites.access = ctor_at;
        if let Some(n) = param_note {
            site.sites.deleted_as = DeletedAs::Param(n);
        }
        let res = self.construct_class(ty, &args, style, site);
        let tl_id = if self.records_written_refs()
            && style == InitStyle::CopyList
            && let Some(c) = res
            && !self.is_err_expr(c)
        {
            self.note_token_less_converting_ctor(c, c).map(|id| (id, self.ast.exprs.get(c).loc()))
        } else {
            None
        };
        self.finish_copy_list_attempts(copy_list_collecting, None, tl_id);
        res
    }

    fn finish_copy_list_attempts(
        &mut self,
        collecting: bool,
        direct_at: Option<Loc>,
        tl_id: Option<(kiln_ast::written_refs::TokenLessId, Loc)>,
    ) {
        if !collecting {
            return;
        }
        let attempts = self.pop_attempt_collector();
        if attempts.is_empty() {
            self.recycle_attempt_vec(attempts);
            return;
        }
        if let Some((id, head)) = tl_id {
            self.attach_selection_attempts_held(
                crate::performer::Performer::conversion(id, head),
                attempts,
            );
        } else {
            let _ = direct_at;
            self.propagate_selection_attempts(attempts);
        }
    }

    /// "initialization of non-aggregate type 'T' with a designated
    /// initializer list" at the entity `at`, the list underlined
    /// ([dcl.init.list]/3.1); the result is a recovery expression.
    pub(crate) fn designated_non_aggregate(
        &mut self,
        ty: QualType,
        l: &InitList,
        at: Loc,
    ) -> ExprId {
        if self.records_written_refs() && !self.inst.stack.is_empty() {
            self.note_written_spec_init_list_designators_failed(l);
        }
        let end = self.token_end(l.rbrace).unwrap_or(l.rbrace);
        let msg = self
            .diag(DiagId::sema_designated_init_non_aggregate, at)
            .arg(self.ty_arg(ty))
            .range(Span::new(l.lbrace, end));
        self.emit(msg);
        let flat = Self::list_exprs(l);
        self.recover(ty, &flat, l.lbrace)
    }

    /// An initializer-clause `e` of a braced-init-list as parsed: clang's
    /// `ActOnInitList` checks each non-overload placeholder at once, so a
    /// bound member function element is recovered by calling it
    /// ([expr.ref]/7.3.2, spec/sema.md §1.2) before the list is used.
    pub fn act_on_init_clause(&mut self, e: ExprId) -> ExprId {
        self.recover_bound_member(e)
    }

    /// The C++ checks on the designators of a braced-init-list as
    /// written (clang `ActOnInitList`): `-Wc99-designator` for nested
    /// designators, array designators and a mix of designated and
    /// non-designated clauses, each at most once per list. Run once,
    /// when the list is parsed (not again at instantiation).
    pub fn act_on_init_list_syntax(&mut self, l: &InitList) {
        let Some(first) = l.items.first() else { return };
        // A designated pack expansion `.m = e...` is a
        // `PackExpansionExpr`, not a `DesignatedInitExpr`, to these
        // checks (clang `ActOnInitList`).
        let heads: Vec<Option<Designator>> = l
            .items
            .iter()
            .map(|item| match item.value {
                InitValue::Expr(e) if crate::templ::pack::expr_pattern(self, e).is_some() => None,
                _ => item.designator.first().copied(),
            })
            .collect();
        let first_designator = heads[0];
        // C99 allows every designator form (C23 6.7.10), so C has only
        // C89's one "designated initializers are a C99 feature", at the
        // list's first designator (clang `ActOnInitList` stops these C++
        // checks at `!CPlusPlus`).
        if self.is_c() {
            if !self.c_at_least(kiln_lex::CStd::C99)
                && let Some(d) = heads.iter().flatten().next()
            {
                let msg = self.diag(DiagId::sema_designated_init_c89, self.designator_begin(d));
                self.emit(msg);
            }
            return;
        }
        let (mut nested, mut array, mut mixed) = (false, false, false);
        for (item, head) in l.items.iter().zip(&heads) {
            if let Some(d) = head {
                if !nested && item.designator.len() > 1 {
                    nested = true;
                    let last = item.designator.last().unwrap_or(d);
                    let range = Span::new(self.designator_begin(d), self.designator_end(last));
                    let msg = self
                        .diag(DiagId::sema_designated_init_nested, self.designator_begin(d))
                        .range(range);
                    self.emit(msg);
                }
                for d in &item.designator {
                    if let Designator::Index(_, at) | Designator::Range(_, _, at, _) = *d
                        && !array
                    {
                        array = true;
                        let range = Span::new(at, self.designator_end(d));
                        let msg = self.diag(DiagId::sema_designated_init_array, at).range(range);
                        self.emit(msg);
                    }
                }
                if !mixed && first_designator.is_none() {
                    mixed = true;
                    let msg = self
                        .diag(DiagId::sema_designated_init_mixed, self.designator_begin(d))
                        .range(Span::new(self.item_begin(item), self.value_end(item)));
                    let note =
                        self.diag(DiagId::note_designated_init_mixed, self.item_begin(first));
                    self.emit(msg.with_note(note));
                }
            } else if !mixed && let Some(d) = first_designator.as_ref() {
                mixed = true;
                let range = l
                    .items
                    .iter()
                    .find(|i| !i.designator.is_empty())
                    .map(|i| Span::new(self.item_begin(i), self.value_end(i)));
                let msg = self.diag(DiagId::sema_designated_init_mixed, self.designator_begin(d));
                let msg = match range {
                    Some(r) => msg.range(r),
                    None => msg,
                };
                let note = self.diag(DiagId::note_designated_init_mixed, self.item_begin(item));
                self.emit(msg.with_note(note));
            }
        }
    }

    /// The checks clang makes on a designation as it is parsed
    /// (`ActOnDesignatedInitializer`): each non-dependent array index is
    /// an integral constant expression that is not negative, and a GNU
    /// range `[a ... b]` is not empty. False if one failed (diagnosed);
    /// the parser then drops the whole braced-init-list, as clang does.
    pub fn act_on_designation(&mut self, ds: &[Designator]) -> bool {
        let mut ok = true;
        for d in ds {
            match *d {
                Designator::Field(..) => {}
                Designator::Index(e, _) => {
                    if !self.expr_is_value_dependent(e) && self.designator_index(e).is_none() {
                        ok = false;
                    }
                }
                Designator::Range(a, b, _, ellipsis) => {
                    let va = if self.expr_is_value_dependent(a) {
                        Some(None)
                    } else {
                        self.designator_index(a).map(Some)
                    };
                    let vb = if self.expr_is_value_dependent(b) {
                        Some(None)
                    } else {
                        self.designator_index(b).map(Some)
                    };
                    match (va, vb) {
                        (Some(Some(x)), Some(Some(y))) if y < x => {
                            self.empty_range(a, b, ellipsis, x, y);
                            ok = false;
                        }
                        (Some(_), Some(_)) => {}
                        _ => ok = false,
                    }
                }
            }
        }
        ok
    }

    /// "array designator range [a, b] is empty" at the `...`.
    fn empty_range(&mut self, a: ExprId, b: ExprId, ellipsis: Loc, x: u64, y: u64) {
        let msg = self
            .diag(DiagId::sema_array_designator_empty_range, ellipsis)
            .arg(x.to_string())
            .arg(y.to_string())
            .range(self.expr_range(a))
            .range(self.expr_range(b));
        self.emit(msg);
    }

    /// The value of the array designator index `ie` (clang
    /// `CheckArrayDesignatorExpr`), diagnosed at the index when it is
    /// not an integral constant expression or is negative.
    pub(crate) fn designator_index(&mut self, ie: ExprId) -> Option<u64> {
        let at = self.begin_loc(ie);
        let ty = self.ast.exprs.get(ie).ty();
        if self.is_err_expr(ie) || self.is_error_type(ty) {
            return None;
        }
        let t = &self.ast.types;
        let integral =
            t.is_integral(ty) || t.as_enum(ty).is_some_and(|en| !self.is_scoped_enum(en));
        if !integral {
            let msg = self
                .diag(DiagId::sema_ice_not_integral, at)
                .arg(self.ty_arg(ty))
                .range(self.expr_range(ie));
            self.emit(msg);
            return None;
        }
        let c = conv::lvalue_to_rvalue(self, ie);
        let c = self.setting_aside_uses_outside(&[c], |s| s.act_on_full_expr(c));
        match self.eval_int(c, kiln_oven::EvalContext::new(kiln_oven::EvalKind::Other, at)) {
            Ok(v) if v < 0 => {
                let msg = self
                    .diag(DiagId::sema_array_designator_negative, at)
                    .arg(v.to_string())
                    .range(self.expr_range(ie));
                self.emit(msg);
                None
            }
            Ok(v) => Some(u64::try_from(v).unwrap_or(u64::MAX)),
            // clang `CheckArrayDesignatorExpr`: `AllowFold`.
            Err(f) => {
                let v = self.fold_not_ice(c, f, at)?;
                if v < 0 {
                    let msg = self
                        .diag(DiagId::sema_array_designator_negative, at)
                        .arg(v.to_string())
                        .range(self.expr_range(ie));
                    self.emit(msg);
                    return None;
                }
                Some(u64::try_from(v).unwrap_or(u64::MAX))
            }
        }
    }

    /// Where a designator begins: the `.` of `.name`, the `[` of `[i]`.
    fn designator_begin(&self, d: &Designator) -> Loc {
        match *d {
            Designator::Field(_, at, dot) if dot == at => self.period_before(at),
            Designator::Field(_, _, dot) => dot,
            Designator::Index(_, at) | Designator::Range(_, _, at, _) => at,
        }
    }

    /// The end of designator `d`: past its name, or its `]`.
    fn designator_end(&self, d: &Designator) -> Loc {
        let last = match *d {
            Designator::Field(_, at, _) => return self.token_end(at).unwrap_or(at),
            Designator::Index(e, _) | Designator::Range(_, e, _, _) => self.expr_range(e).hi,
        };
        let sm = self.diags.sm();
        let Some((file, pos)) = sm.offset_of(last) else { return last };
        let text = sm.text(file).as_bytes();
        let after = text.get(pos as usize..).unwrap_or_default();
        match after.iter().position(|c| !c.is_ascii_whitespace()) {
            Some(i) if after[i] == b']' => u32::try_from(pos as usize + i + 1)
                .ok()
                .and_then(|o| sm.loc_in_range_of(last, o))
                .unwrap_or(last),
            _ => last,
        }
    }

    /// Where an initializer-clause begins (its first designator if any).
    fn item_begin(&self, item: &InitItem) -> Loc {
        match (item.designator.first(), &item.value) {
            (Some(d), _) => self.designator_begin(d),
            (None, InitValue::List(l)) => l.lbrace,
            (None, InitValue::Expr(e)) => self.begin_loc(*e),
        }
    }

    /// Whether the token before `at` is `=` (from the source text).
    fn preceded_by_equal(&self, at: Loc) -> bool {
        let sm = self.diags.sm();
        let Some((file, pos)) = sm.offset_of(at) else { return false };
        let text = sm.text(file).as_bytes();
        let before = text.get(..pos as usize).unwrap_or_default();
        before.iter().rev().find(|c| !c.is_ascii_whitespace()) == Some(&b'=')
    }

    /// The `.` of the field designator whose name is at `name`
    /// (`name` itself when the source text has none).
    fn period_before(&self, name: Loc) -> Loc {
        let sm = self.diags.sm();
        let Some((file, pos)) = sm.offset_of(name) else { return name };
        let text = sm.text(file).as_bytes();
        let before = text.get(..pos as usize).unwrap_or_default();
        match before.iter().rposition(|c| !c.is_ascii_whitespace()) {
            Some(i) if before[i] == b'.' => {
                u32::try_from(i).ok().and_then(|o| sm.loc_in_range_of(name, o)).unwrap_or(name)
            }
            _ => name,
        }
    }

    /// [over.match.list]/1.1 (phase 1): the initializer-list
    /// constructors of class `ty` with the whole list `l` as their one
    /// argument ([dcl.init.list]/3.7). `None` when phase 1 does not apply
    /// (no initializer-list constructor, an empty list and a default
    /// constructor, a type-dependent element) or selects nothing (phase 2
    /// follows). The argument is built as list-initialization of the
    /// parameter (a `CXXStdInitializerListExpr`, bound to a temporary for
    /// a reference parameter). `param_note` notes the parameter a list
    /// argument initializes, for an ambiguous selection.
    #[allow(clippy::too_many_arguments, reason = "the list initialization's sites")]
    fn init_list_ctor_init(
        &mut self,
        ty: QualType,
        l: &InitList,
        style: InitStyle,
        at: Loc,
        temp_end: Option<Loc>,
        ctor_at: Loc,
        param_note: Option<&Diag>,
    ) -> Option<ExprId> {
        use crate::class::{CtorCall, InitEntity, Selected, SpecialKind};
        use crate::overload::{ArgInfo, IcsOptions, SetKind};
        use crate::written_keys::AttemptBuf;
        use kiln_ast::expr::{ConstructInfo, ConstructionKind};
        let target = self.ast.types.as_record(ty)?;
        // G7 (spec/ast.md §18.14.11, WP-5055): the class is read.
        self.note_class_read(target);
        let class = self.ast.definition(target)?;
        let class = conv::bases::complete_class(self, class)?;
        // A `std::initializer_list<E>` is list-initialized by
        // [dcl.init.list]/3.6 (`std_initializer_list_init`) or
        // value-initialized (3.5), never through [over.match.list]: its
        // own copy constructor's parameter is a reference to
        // `initializer_list<E>`, and selecting it would list-initialize
        // the reference's temporary from the same list again.
        if self.initializer_list_element(ty).is_some()
            || self.list_ctor_active.contains(&(class, l.lbrace))
        {
            return None;
        }
        if !self.has_init_list_ctor(class)
            || (l.items.is_empty() && self.has_default_ctor_cheap(class))
            || l.items.iter().any(|i| match i.value {
                InitValue::Expr(e) => self.expr_is_type_dependent(e),
                InitValue::List(_) => false,
            })
        {
            return None;
        }
        // Not seen by what the overload resolution makes.
        let entity = self.ctor_entity.take();
        let collecting = self.push_attempt_collector();
        let idx = u32::try_from(self.ovl.lists.len()).unwrap_or(u32::MAX);
        self.ovl.lists.push(l.clone());
        let mut set = self.begin_set(SetKind::ListCtor { phase: 1 }, at);
        set.args.push(ArgInfo {
            list: Some(idx),
            ..ArgInfo::of_type(QualType::VOID, ValueCategory::PRValue)
        });
        self.add_ctor_candidates(&mut set, class, IcsOptions::NONE, true);
        if set.viable().next().is_none() {
            self.end_set(set);
            self.ovl.lists.pop();
            if collecting {
                let attempts = self.pop_attempt_collector();
                self.propagate_selection_attempts(attempts);
            }
            self.ctor_entity = entity;
            return None;
        }
        let (entity, ck) = entity.unwrap_or((InitEntity::Var, ConstructionKind::Complete));
        let out = self.best_viable(&mut set);
        let sel = self.selected_of(set, out);
        self.ovl.lists.pop();
        let attempts = if collecting { self.pop_attempt_collector() } else { AttemptBuf::new() };
        let (Selected::Found(f) | Selected::Deleted(f)) = sel else {
            self.propagate_selection_attempts(attempts);
            // [over.match.list]/1.1, [over.match.best.general]/3: viable
            // initializer-list constructors without a best one make the
            // initialization ill-formed (clang's `err_ovl_ambiguous_init`
            // with the candidates as notes, at the initialized entity).
            let mut site = ConstructSite::at(at);
            site.sites.access = ctor_at;
            if let Some(n) = param_note {
                site.sites.deleted_as = DeletedAs::Param(n.clone());
            }
            let call = CtorCall { temp_end, ..CtorCall::new(&[]) };
            let _ = self.use_ctor(
                sel,
                ty,
                class,
                SpecialKind::CopyCtor,
                call,
                ctor_at,
                entity,
                site.sites,
            );
            let flat = Self::list_exprs(l);
            return Some(self.recover(ty, &flat, l.lbrace));
        };
        let p = self.param_decls(f)[0];
        let pty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
        let pty = if self.ast.types.is_reference(pty) { pty } else { conv::strip_cv(self, pty) };
        // The visited guard: the argument's initialization re-entering
        // this class with this list (above) takes the ordinary
        // constructor path instead, which diagnoses.
        self.list_ctor_active.push((class, l.lbrace));
        let arg = self.init_from_list_at(pty, l, Some(l.lbrace));
        self.list_ctor_active.pop();
        if self.is_err_expr(arg) {
            self.propagate_selection_attempts(attempts);
            return Some(self.recover(ty, &[arg], l.lbrace));
        }
        let call = CtorCall {
            info: ConstructInfo {
                kind: ck,
                list: style.is_list(),
                std_init_list: true,
                ..ConstructInfo::COMPLETE
            },
            temp_end,
            rparen: temp_end.is_none().then_some(l.rbrace),
            reject_explicit: style == InitStyle::CopyList,
            ..CtorCall::new(std::slice::from_ref(&arg))
        };
        let mut site = ConstructSite::at(at);
        site.sites.access = ctor_at;
        let built =
            self.use_ctor(sel, ty, class, SpecialKind::CopyCtor, call, ctor_at, entity, site.sites);
        if style == InitStyle::DirectList {
            self.finish_selected_ctor_attempts(sel, built, attempts);
        } else {
            self.propagate_selection_attempts(attempts);
        }
        Some(built.unwrap_or_else(|| self.recover(ty, &[arg], ctor_at)))
    }

    /// Whether class type `ty` has a default constructor, for the `{}` rule
    /// of [dcl.init.list]/3.5 (true when that cannot be decided: the
    /// value-initialization path then reports what is wrong).
    fn list_has_default_ctor(&mut self, ty: QualType) -> bool {
        // G7 (spec/ast.md §18.14.11, WP-5055): the class is read.
        self.note_type_read(ty);
        let Some(class) = self
            .ast
            .types
            .as_record(ty)
            .and_then(|r| self.ast.definition(r))
            .and_then(|c| conv::bases::complete_class(self, c))
        else {
            return true;
        };
        self.has_default_ctor_cheap(class)
    }

    /// [dcl.init.list]/3.6, /5: list-initialization of
    /// `std::initializer_list<E>` from a list (an empty one only when the
    /// specialization has no default constructor): a backing array
    /// `const E[N]` is copy-initialized from the elements and the object
    /// refers to it (`CXXStdInitializerListExpr` over the materialized
    /// array; the array's lifetime is extended with the object's,
    /// [dcl.init.list]/6). `None` for other types and while an element is
    /// type-dependent.
    pub(crate) fn std_initializer_list_init(
        &mut self,
        ty: QualType,
        l: &InitList,
        at: Loc,
    ) -> Option<ExprId> {
        let elem = self.initializer_list_element(ty)?;
        let dependent = l.items.iter().any(|i| match i.value {
            InitValue::Expr(e) => self.expr_is_type_dependent(e),
            InitValue::List(_) => false,
        });
        if dependent || self.ast.types.is_dependent(elem) {
            return None;
        }
        if l.items.is_empty() && !self.require_complete(elem, at) {
            // The backing array `const E[0]` needs a complete element
            // type (clang `InitializationSequence::Perform`).
            let msg = self.diag(DiagId::sema_init_incomplete_type, at).arg(self.ty_arg(elem));
            self.emit(self.incomplete_note(msg, elem));
            return Some(self.recover(ty, &[], at));
        }
        let n = u64::try_from(l.items.len()).unwrap_or(u64::MAX);
        let celem = self.ast.types.qualify(elem, kiln_ast::types::Quals::CONST);
        // [class.abstract]/3: the backing array holds objects of the
        // element type, also those a call returns (no constructor call,
        // from C++17 on, that `use_ctor` could check).
        let made = self.base_element(elem);
        if let Some(r) = self.ast.types.as_record(made).filter(|_| n > 0) {
            self.instantiate_for_init(r, at);
        }
        if n > 0 && self.require_non_abstract_alloc(at, celem) {
            return Some(self.recover(ty, &[], at));
        }
        let arr = self.ast.types.constant_array(celem, n, None);
        let init = self.init_from_list_at(arr, l, Some(at));
        let mte = self.materialize_temporary(init, arr, false);
        if !self.std_initializer_list_layout_ok(ty, elem) {
            // clang `InitializationSequence::Perform` (SK_StdInitializerList):
            // the error at the class, and the initialization fails.
            let loc = match self.ast.types.as_record(ty) {
                Some(r) => {
                    let def = self.class_def(r);
                    self.ast.decls.get(def).loc()
                }
                None => at,
            };
            let t = self.ty_arg(ty.without_quals());
            // Once per initialization, all at the class (clang).
            self.emit(
                self.diag(DiagId::sema_std_initializer_list_malformed, loc)
                    .arg(t)
                    .allow_duplicate(),
            );
            return Some(self.recover(ty, &[mte], at));
        }
        Some(self.builder().std_initializer_list(mte, ty))
    }

    /// Whether `std::initializer_list<E>` `ty` (a complete class) has the
    /// layout the backing array is bound through ([dcl.init.list]/5,
    /// [support.initlist]/1; clang checks it at each such initialization):
    /// a non-union class without bases or virtual functions whose only
    /// two non-static data members are a `const E *` and either another
    /// `const E *` or a `std::size_t` that is not a bit-field.
    fn std_initializer_list_layout_ok(&mut self, ty: QualType, elem: QualType) -> bool {
        let Some(r) = self.ast.types.as_record(ty) else { return false };
        let def = self.class_def(r);
        if self.is_union(def)
            || self.ast.decls.bases(def, &self.ast.lists).next().is_some()
            || self.defn_bits(def).contains(DefinitionBits::POLYMORPHIC)
        {
            return false;
        }
        let fields: Vec<DeclId> =
            self.ast.decls.members(def).filter(|&f| self.kind_of(f) == DeclKind::Field).collect();
        let &[first, second] = fields.as_slice() else { return false };
        let celem = self.ast.types.qualify(elem, kiln_ast::types::Quals::CONST);
        let ptr = |s: &Self, f: DeclId| {
            let q = s.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
            match s.ast.types.canonical_view(q) {
                kiln_ast::types::TypeView::Pointer(p) => Some(s.ast.types.same_type(p, celem)),
                _ => None,
            }
        };
        if ptr(self, first) != Some(true) {
            return false;
        }
        if let Some(ok) = ptr(self, second) {
            return ok;
        }
        let q = self.ast.decls.get(second).ty().unwrap_or(QualType::ERROR);
        let bit_field = self.ast.decls.field(second).is_some_and(|x| x.bit_width.is_some());
        let st = self.size_type();
        !bit_field && self.ast.types.same_type(q, st)
    }

    /// Whether braced list `l` holds, at any depth, an element clang's
    /// parser saw as invalid ([`Sema::is_expr_error`]): clang's
    /// `ParseBraceInitializer` then fails the whole list.
    pub(crate) fn list_has_expr_error(&self, l: &InitList) -> bool {
        l.items.iter().any(|i| match &i.value {
            InitValue::Expr(e) => self.is_expr_error(*e),
            InitValue::List(n) => self.list_has_expr_error(n),
        })
    }

    /// `init` left unperformed: a recovery expression of type `ty` over
    /// its expressions (a lone expression as itself).
    fn unperformed_init(&mut self, ty: QualType, init: Initializer) -> ExprId {
        match init {
            Initializer::Expr(e) => e,
            Initializer::Paren(v, l, _) => self.recover(ty, &v, l),
            Initializer::List(l) => {
                let items: Vec<ExprId> = l
                    .items
                    .iter()
                    .filter_map(|i| if let InitValue::Expr(e) = i.value { Some(e) } else { None })
                    .collect();
                self.recover(ty, &items, l.lbrace)
            }
        }
    }

    /// Diagnoses parenthesized initialization of array type `ty` by `v`
    /// (`settled` if no argument is dependent or erroneous) that is
    /// ill-formed: `()` value-initializes and an array of unknown bound is
    /// incomplete ([dcl.init.general]/16.4, `T t(f<A>()...)` with an empty
    /// pack; a complete array is value-initialized), and a non-empty
    /// parenthesized expression list initializes an array
    /// (other than from a string literal) only from C++20
    /// ([dcl.init.general]/16.5, P0960; clang `FK_ArrayNeedsInitList`).
    fn paren_init_rejected(&mut self, ty: QualType, v: &[ExprId], settled: bool, loc: Loc) -> bool {
        if v.is_empty()
            && self.ast.types.canonical_kind(ty) == kiln_ast::types::TypeKind::IncompleteArray
        {
            let msg =
                self.diag(DiagId::sema_typecheck_decl_incomplete_type, loc).arg(self.ty_arg(ty));
            self.emit(msg);
            return true;
        }
        if v.is_empty()
            || self.std >= kiln_lex::Std::Cxx20
            || !settled
            || !self.ast.types.is_array(ty)
            || (v.len() == 1 && self.string_lit_of(v[0]).is_some())
        {
            return false;
        }
        let msg = self.diag(DiagId::sema_array_init_not_init_list, loc).arg(0u8);
        self.emit(msg);
        true
    }

    /// `T& r(a, b)`: [dcl.init.ref]/5 binds a reference to one
    /// expression; P0960's parenthesized aggregate initialization
    /// ([dcl.init.general]/16.6.2.2, /16.5) is of an object, not of a
    /// reference's temporary (clang `FK_TooManyInitsForReference`, at the
    /// entity, the expressions underlined). `v` has two or more elements.
    fn reference_multiple_inits(&mut self, v: &[ExprId], loc: Loc) {
        let (first, last) = (v[0], v[v.len() - 1]);
        let span = Span::new(self.begin_loc(first), self.expr_range(last).hi);
        let msg = self.diag(DiagId::sema_reference_has_multiple_inits, loc).range(span);
        self.emit(msg);
    }

    /// The initialization of an object of type `ty` by `init`
    /// ([dcl.init.general]/16); `direct_list` for `T x{...}`
    /// (direct-list-initialization, [dcl.init.list]/1).
    pub fn perform_init(
        &mut self,
        ty: QualType,
        init: Initializer,
        loc: Loc,
        direct_list: bool,
    ) -> ExprId {
        if self.is_error_type(ty) {
            return self.unperformed_init(QualType::ERROR, init);
        }
        // clang's `ActOnInitializerError`: an element the parser saw as
        // invalid (`int w(S::nom, 2);`, `int a{1, nom}`) leaves the
        // initialization unperformed and undiagnosed (WP-408).
        let invalid = match &init {
            Initializer::Expr(_) => false,
            Initializer::Paren(v, _, _) => v.iter().any(|&a| self.is_expr_error(a)),
            Initializer::List(l) => self.list_has_expr_error(l),
        };
        if invalid {
            return self.unperformed_init(ty, init);
        }
        match init {
            Initializer::Expr(e) => {
                self.settle_typo_tie(e, ty);
                self.init_from_expr(ty, e, ConvCtx::Initialization, loc)
            }
            Initializer::Paren(v, l, r) => {
                let e = self.perform_paren_init(ty, &v, (l, r), loc);
                // A parenthesized aggregate initialization begins at
                // its `(` (spec/ast.md §21).
                self.keep_paren_list_begin(e, l)
            }
            Initializer::List(l) => {
                if direct_list && let Some(e) = self.fixed_enum_list_init(ty, &l) {
                    return e;
                }
                let style = if direct_list { InitStyle::DirectList } else { InitStyle::CopyList };
                let ctx = if direct_list {
                    ConvCtx::DirectInitialization
                } else {
                    ConvCtx::Initialization
                };
                if let Some(e) = self.class_element_list_init(ty, &l, ctx, loc, None) {
                    return e;
                }
                if self.ast.types.is_reference(ty) {
                    return self.reference_list_init(ty, &l, Some(loc), style);
                }
                let ctor_at = if direct_list { loc } else { l.lbrace };
                if let Some(e) = self.list_construct_at(ty, &l, style, loc, None, ctor_at) {
                    return e;
                }
                self.init_from_list_begun_at(ty, &l, loc, ctor_at)
            }
        }
    }

    /// [`Sema::perform_init`] of `ty` from the parenthesized `v` between
    /// `l` and `r` ([dcl.init.general]/16).
    fn perform_paren_init(
        &mut self,
        ty: QualType,
        v: &[ExprId],
        (l, r): (Loc, Loc),
        loc: Loc,
    ) -> ExprId {
        let settled =
            !v.iter().any(|&a| self.expr_is_type_dependent(a) || self.is_error_type(self.ety(a)));
        if self.paren_init_rejected(ty, v, settled, loc) {
            return self.recover(ty, v, l);
        }
        if settled
            && self.ast.types.is_array(ty)
            && !(v.len() == 1 && self.string_lit_of(v[0]).is_some())
        {
            // [dcl.init.general]/16.5: `T a[N](x, y)`, from C++20
            // (P0960; clang `FK_ArrayNeedsInitList` before).
            return self.paren_aggregate_init(ty, v, loc, r);
        }
        if settled
            && let [a] = v
            && self.is_braced_arg(*a)
            && (self.ast.types.is_reference(ty) || self.ast.types.as_record(ty).is_none())
        {
            // clang's FK_ParenthesizedListInitFor{Scalar,Reference}:
            // `int x({1})` is neither list- nor aggregate
            // initialization ([dcl.init.general]/16.1 applies only
            // to a non-parenthesized braced-init-list).
            let _ = self.take_braced_arg(*a);
            let msg = self.diag(DiagId::sema_list_init_in_parens, loc);
            let msg = msg.arg(u8::from(self.ast.types.is_reference(ty)));
            self.emit(msg.arg(self.ty_arg(ty)));
            return self.recover(ty, v, l);
        }
        if settled && self.ast.types.as_record(ty).is_some() {
            if v.len() == 1
                && let Some(x) = self.construct_from_class_in(
                    v[0],
                    ty,
                    ConvCtx::DirectInitialization,
                    loc,
                    DeletedAs::Call,
                    Some(r),
                )
            {
                return x;
            }
            let mut site = ConstructSite::at(loc);
            site.rparen = Some(r);
            if let Some(x) = self.construct_class(ty, v, InitStyle::Direct, site) {
                return x;
            }
        }
        if settled && v.is_empty() && !self.ast.types.is_reference(ty) {
            // [dcl.init.general]/16.4: `()` value-initializes; only
            // an empty pack expansion writes it (`T x(a...)`,
            // [temp.variadic]/7; clang `ImplicitValueInitExpr`).
            return self.paren_value_init(ty, l);
        }
        if v.len() == 1 {
            self.init_from_expr(ty, v[0], ConvCtx::DirectInitialization, loc)
        } else if settled
            && !self.is_aggregate(ty)
            && !self.ast.types.is_reference(ty)
            && self.ast.types.as_record(ty).is_none()
        {
            // [dcl.init.general]/16.9: a scalar takes one expression.
            let d = self.diag(DiagId::sema_excess_initializers, loc).arg("2");
            self.emit(d);
            self.recover(ty, v, l)
        } else if self.ast.types.is_reference(ty) && settled {
            self.reference_multiple_inits(v, loc);
            self.recover(ty, v, l)
        } else {
            // An aggregate or reference initialized from an
            // erroneous or type-dependent expression: nothing to
            // check now (a dependent one is checked when
            // instantiated, the erroneous one was diagnosed).
            self.recover(ty, v, l)
        }
    }

    /// C: an `_Atomic` structure initializes a structure by its value
    /// (other targets load it in `conv::c_assign`, which names the atomic
    /// type in its diagnostics).
    fn c_record_init_operand(&mut self, ty: QualType, e: ExprId) -> ExprId {
        if self.ast.types.as_record(ty).is_some() {
            conv::c_atomic_record_value(self, e)
        } else {
            e
        }
    }

    /// A failed conversion is reported at `at`, the entity's location
    /// (clang's `InitializationKind::getLocation`).
    fn init_from_expr(&mut self, ty: QualType, e: ExprId, ctx: ConvCtx, at: Loc) -> ExprId {
        let e = self.c_record_init_operand(ty, e);
        let ety = self.ast.exprs.get(e).ty();
        if self.is_error_type(ety) {
            return e;
        }
        if self.ast.types.is_array(ty) {
            let elem = self.ast.types.element(ty).unwrap_or(QualType::ERROR);
            // `T a[N] = "abc";` with a dependent `T`: whether the literal
            // initializes the array is known only at instantiation
            // ([temp.dep.type]/9; clang `AddInitializerToDecl`).
            if self.ast.types.is_dependent(elem) || self.expr_is_type_dependent(e) {
                return e;
            }
            if let Some(s) = self.string_lit_of(e) {
                let id = match self.string_init_compat(elem, s) {
                    StringInit::Ok => return self.check_string_init(ty, s, e),
                    StringInit::Other => None,
                    StringInit::Utf8IntoPlainChar => {
                        let cxx20 = u8::from(self.std >= kiln_lex::Std::Cxx20);
                        let msg =
                            self.diag(DiagId::sema_array_init_utf8_string_into_char, at).arg(cxx20);
                        self.emit(msg);
                        return self.recover(ty, &[e], at);
                    }
                    StringInit::PlainIntoChar8 => {
                        Some(DiagId::sema_array_init_plain_string_into_char8)
                    }
                    StringInit::NarrowIntoWide => {
                        Some(DiagId::sema_array_init_narrow_string_into_wchar)
                    }
                    StringInit::WideIntoChar => Some(DiagId::sema_array_init_wide_string_into_char),
                    StringInit::IncompatWide => Some(DiagId::sema_array_init_incompat_wide_string),
                };
                // clang reports these at the entity (`Kind.getLocation()`);
                // the `char8_t` one adds a note at the literal.
                if let Some(id) = id {
                    let mut msg = self.diag(id, at);
                    if id == DiagId::sema_array_init_plain_string_into_char8 {
                        let begin = self.begin_loc(e);
                        let n = self.diag(DiagId::note_array_init_plain_string_into_char8, begin);
                        msg = msg.with_note(n);
                    }
                    self.emit(msg);
                    return self.recover(ty, &[e], at);
                }
            }
            if self.is_c()
                && let Some(x) = self.c_array_init_from_compound_literal(ty, e, at)
            {
                return x;
            }
            // clang `isCharType` / `IsWideCharCompatible` (which
            // compares qualifiers too) pick the suggested literal; none
            // for `char8_t` or `const wchar_t`.
            let which = {
                use kiln_ast::types::BuiltinType as B;
                let c = self.ast.types.canonical(elem);
                match self.ast.types.builtin(c.without_quals()) {
                    Some(B::Char | B::SChar | B::UChar) => "1",
                    Some(B::WChar | B::Char16 | B::Char32) if c.quals_bits() == 0 => "2",
                    _ => "0",
                }
            };
            // clang reports it at the entity (`int a[2] = 1;` at `a`).
            let msg = self.diag(DiagId::sema_array_init_not_init_list, at).arg(which);
            self.emit(msg);
            return self.recover(ty, &[e], at);
        }
        if let Some(x) = self.atomic_class_init(ty, e, ctx, at) {
            return x;
        }
        // C: a structure or union is initialized by the simple-assignment
        // constraints (C23 6.7.11p13, 6.5.17.2), whose lvalue conversion
        // drops the operand's qualifiers, so a `volatile` source is fine
        // (it was a C++ copy construction, WP-1449).
        if !self.is_c()
            && let Some(x) = self.class_init_from_expr(ty, e, ctx, at)
        {
            return x;
        }
        // A type-dependent initializer whose type is known is initialized at
        // instantiation (clang `InitializationSequence::InitializeFrom`'s
        // `DependentSequence`): one of class type (`T x(U(a))`, `U(a)` a
        // `CXXUnresolvedConstructExpr` of class `U`, WP-787) whatever the
        // target, and any one when the target is a class (`S s(m)`, `m` a
        // member of a non-dependent base reached through a class with a
        // dependent base, WP-4785; a by-copy capture in a lambda with a
        // dependent object parameter, WP-1472). `class_init_from_expr` does
        // not construct from a type-dependent argument, and
        // `implicit_convert` below is copy-initialization ([over.match.copy])
        // even for `DirectInitialization`, which would drop the explicit
        // constructors a direct-initialization considers ([over.match.ctor]).
        if self.expr_is_type_dependent(e)
            && (self.ast.types.as_record(ety).is_some() || self.ast.types.as_record(ty).is_some())
        {
            return e;
        }
        let class_src = self.ast.types.as_record(ety).is_some()
            && !self.is_c()
            && !self.ast.types.is_reference(ty)
            && !self.expr_is_type_dependent(e)
            && !self.ast.types.is_dependent(ty);
        let r = if class_src {
            conv::user_conversion(self, e, ty, ctx, at)
        } else {
            conv::implicit_convert(self, e, ty, ctx)
        };
        match r {
            Ok(x) => x,
            Err(err) => {
                let d = self.init_failure_diag(&err, at, e);
                self.emit(d);
                if let Some(x) = err.recovered {
                    return x;
                }
                let loc = self.ast.exprs.get(e).loc();
                self.recover(ty, &[e], loc)
            }
        }
    }

    /// C++: the initialization of an object of class type `ty` from `e`
    /// by a constructor or a conversion function ([dcl.init.general]/16.6);
    /// `None` when neither applies.
    pub(crate) fn class_init_from_expr(
        &mut self,
        ty: QualType,
        e: ExprId,
        ctx: ConvCtx,
        at: Loc,
    ) -> Option<ExprId> {
        if let Some(x) = self.construct_from_class(e, ty, ctx, at, DeletedAs::Call) {
            return Some(x);
        }
        if self.ast.types.as_record(ty).is_none() || self.expr_is_type_dependent(e) {
            return None;
        }
        if ctx == ConvCtx::DirectInitialization {
            self.construct_class(ty, &[e], InitStyle::Direct, ConstructSite::at(at))
        } else {
            self.convert_to_class(e, ty, ctx, at, DeletedAs::Call)
        }
    }

    /// Initialization of `_Atomic(T)`, `T` a class, from `e` of class
    /// type `T` or derived from `T` (clang `InitializeFrom`
    /// `NeedAtomicConversion`): `T` is initialized from `e`, then
    /// converted by `NonAtomicToAtomic` (WP-165).
    pub(crate) fn atomic_class_init(
        &mut self,
        ty: QualType,
        e: ExprId,
        ctx: ConvCtx,
        at: Loc,
    ) -> Option<ExprId> {
        // C: simple-assignment constraints on the value type
        // (`conv::c_assign`), no class initialization.
        if self.is_c() {
            return None;
        }
        let v = self.ast.types.as_atomic(ty)?;
        let vr = self.ast.types.as_record(v)?;
        let er = self.ast.types.as_record(self.ety(e))?;
        // The source class is instantiated at its begin to decide
        // (clang's `IsDerivedFrom` there).
        if !conv::bases::same_class(self, er, vr)
            && !self.derived_from_at(self.ety(e), v, self.begin_loc(e))
        {
            return None;
        }
        let v = conv::strip_cv(self, v);
        let x = self.init_from_expr(v, e, ctx, at);
        let to = conv::strip_cv(self, ty);
        let ck = CastKind::NonAtomicToAtomic;
        Some(conv::cast_to(self, ck, x, to, None))
    }

    /// `char s[N] = "..."` ([dcl.init.string]).
    fn check_string_init(&mut self, ty: QualType, s: ExprId, e: ExprId) -> ExprId {
        let sty = self.ast.exprs.get(s).ty();
        let len = self.ast.types.array_size(sty).unwrap_or(0);
        if let Some(n) = self.ast.types.array_size(ty) {
            // `len` counts the terminating NUL, which must fit in C++
            // ([dcl.init.string]/2). C drops a NUL that does not fit, and
            // longer strings are truncated with a warning (C23 6.7.11p15,
            // clang `ext_initializer_string_for_char_array_too_long`).
            if self.is_c() {
                if len > n + 1 {
                    let d = self.diag(DiagId::sema_init_string_too_long_c, self.begin_loc(s));
                    let d = d.range(self.expr_range(s));
                    self.emit(d);
                }
            } else if len > n {
                let msg = self
                    .diag(DiagId::sema_init_string_too_long, self.ast.exprs.get(s).loc())
                    .arg(n.to_string())
                    .arg(len.to_string());
                self.emit(msg);
            }
        }
        // The literal takes the (completed) array type as a prvalue.
        let target = if self.ast.types.array_size(ty).is_some() {
            ty
        } else {
            let elem = self.ast.types.element(ty).unwrap_or(QualType::ERROR);
            self.ast.types.constant_array(elem, len, None)
        };
        self.ast.exprs.update_string_init_type(e, target);
        e
    }

    /// [dcl.init.list]/3.9 for a single class-type element of a non-class
    /// `ty` (or `nullptr` for `bool`): clang initializes from the element
    /// itself (`TryListInitialization`'s core-24034 rewrite), so a direct
    /// list may use an explicit conversion function, a failure is reported
    /// at the entity `at` (with the "passing argument" note `param`) and not
    /// as a braced scalar, and the user conversion's second standard
    /// conversion must not narrow. `None` if the rule does not apply.
    pub(crate) fn class_element_list_init(
        &mut self,
        ty: QualType,
        l: &InitList,
        ctx: ConvCtx,
        at: Loc,
        param: Option<Diag>,
    ) -> Option<ExprId> {
        self.in_init_list(|s| s.class_element_list_init_in(ty, l, ctx, at, param))
    }

    fn class_element_list_init_in(
        &mut self,
        ty: QualType,
        l: &InitList,
        ctx: ConvCtx,
        at: Loc,
        param: Option<Diag>,
    ) -> Option<ExprId> {
        use kiln_ast::types::BuiltinType;
        let [InitItem { value: InitValue::Expr(e), designator }] = l.items.as_slice() else {
            return None;
        };
        let e = *e;
        if !designator.is_empty()
            || self.ast.types.as_record(ty).is_some()
            // `_Atomic(T)` from a `T` of class type is `atomic_class_init`
            // (WP-165), not a conversion function call.
            || self.ast.types.as_atomic(ty).is_some()
            || self.ast.types.is_reference(ty)
            || self.ast.types.is_array(ty)
            || self.ast.types.is_dependent(ty)
            || self.is_error_type(ty)
            || self.expr_is_type_dependent(e)
        {
            return None;
        }
        let ety = self.ety(e);
        let nullptr_bool = self.ast.types.builtin(ety) == Some(BuiltinType::NullPtr)
            && self.ast.types.builtin(conv::strip_cv(self, ty)) == Some(BuiltinType::Bool);
        if self.ast.types.as_record(ety).is_none() && !nullptr_bool {
            return None;
        }
        let r = if nullptr_bool {
            conv::implicit_convert(self, e, ty, ctx)
        } else {
            conv::user_conversion(self, e, ty, ctx, at)
        };
        let x = match r {
            Ok(x) => {
                if !nullptr_bool {
                    let inner = self.ignore_paren_imp_casts(x);
                    self.check_narrowing(inner, ty, ty);
                }
                x
            }
            Err(err) => {
                let mut d = self.init_failure_diag(&err, at, e);
                if let Some(n) = param {
                    d = d.with_note(n);
                }
                self.emit(d);
                let loc = self.ast.exprs.get(e).loc();
                self.recover(ty, &[e], loc)
            }
        };
        Some(self.builder().init_list(ty, &[x], None, None, l.lbrace, l.rbrace))
    }

    /// A failed copy-initialization from `e` at `at`: clang's
    /// `FK_ConversionFailed` / `FK_ReferenceInitFailed` also underline
    /// the initializer (`Args[0]->getSourceRange()`).
    fn init_failure_diag(&self, err: &conv::ConvError, at: Loc, e: ExprId) -> Diag {
        let d = err.diag_at(self, at);
        if let Some(r) = err.range.filter(|_| conv::c_assign::is_c_assign_diag(err.id)) {
            d.range(r)
        } else if matches!(
            err.id,
            DiagId::sema_init_conversion_failed | DiagId::sema_reference_bind_failed
        ) {
            d.range(self.expr_range(e))
        } else {
            d
        }
    }

    /// List-initialization of a parameter (`f({1})`, `int x = {1}` as a
    /// default argument) or a return value (`return {1};`): a single
    /// braced scalar warns `-Wbraced-scalar-init` ([dcl.init.list]/3.9).
    /// `ctx` is the entity's conversion context and `param` the
    /// "passing argument" note of a failure.
    ///
    /// A by-value class parameter is a temporary destroyed by the caller
    /// at the end of the full-expression ([expr.call]/7, the Itanium ABI;
    /// clang `shouldBindAsTemporary` of a parameter entity), so its
    /// prvalue is bound like the non-list argument path
    /// (`convert_to_class`).
    pub(crate) fn init_list_entity(
        &mut self,
        ty: QualType,
        l: &InitList,
        entity: Loc,
        ctx: ConvCtx,
        param: Option<Diag>,
    ) -> ExprId {
        let e = self.init_list_entity_unbound(ty, l, entity, ctx, param);
        if self.is_err_expr(e) {
            return e;
        }
        match ctx {
            ConvCtx::Argument => {
                let e = self.maybe_bind_temporary(e);
                self.keep_argument_braces(e, l)
            }
            // The argument of a direct-initialization's copy or move
            // constructor ([over.match.ref]/1.1).
            ConvCtx::DirectInitialization => self.keep_argument_braces(e, l),
            _ => e,
        }
    }

    /// The braced argument or member initializer `l`, initialized as `e`, with its braces kept in
    /// a template pattern. A reference bound directly to the list's single
    /// element ([dcl.init.list]/3.9) and a prvalue element that initializes
    /// the parameter itself ([dcl.init.general]/16.6.1) leave the element
    /// alone, so `{{x}}` and `{x}` would be one tree. Instantiation starts
    /// again from the written list ([`Self::list_source`]): without the inner
    /// braces a reference binds to `x` instead of a copy of it, and overload
    /// resolution sees an expression. clang keeps a transparent
    /// `InitListExpr` around the element (spec/ast.md §21.2, WP-6441).
    fn keep_argument_braces(&mut self, e: ExprId, l: &InitList) -> ExprId {
        if !self.in_template() || self.list_source(e).is_some() {
            return e;
        }
        // Only a written list of one element leaves no node of its own: `{}`
        // and a longer list are an `InitListExpr` or a list construction, and
        // a type-dependent argument is not converted before instantiation.
        debug_assert!(
            l.items.len() == 1 && l.lbrace.is_valid() && !self.expr_is_type_dependent(e),
            "a braced argument without its list"
        );
        self.builder().braced_element(e, l.lbrace, l.rbrace)
    }

    /// Whether a member of type `ty` initialized from `sub` is a reference to
    /// the list's one element, of class type. Alone in the aggregate's own
    /// list, that element could be of the aggregate's class: `A x = {{a}};`
    /// initializes the member of `struct A { const A &r; };`, `{a}` copies
    /// `a` ([dcl.init.list]/3.2). A pattern keeps the inner braces.
    fn binds_class_element(&self, ty: QualType, sub: &InitList) -> bool {
        let [InitItem { value: InitValue::Expr(x), .. }] = sub.items.as_slice() else {
            return false;
        };
        self.ast.types.is_reference(ty) && self.ast.types.as_record(self.ety(*x)).is_some()
    }

    /// The node an analyzed operand `x` keeps the braced-init-list it was
    /// initialized from in ([dcl.init.list]/1), seen through the implicit
    /// nodes semantic analysis added: an `InitListExpr`, the backing array of
    /// a `std::initializer_list` (`CXXStdInitializerListExpr`,
    /// [dcl.init.list]/5), a list-initializing `CXXConstructExpr`, or the
    /// element of a braced argument or of a reference member's list
    /// ([`Self::keep_argument_braces`]).
    pub(crate) fn list_source(&self, mut x: ExprId) -> Option<ExprId> {
        let ex = &self.ast.exprs;
        loop {
            match ex.get(x).kind() {
                ExprKind::ImplicitCastExpr if ex.is_braced_element(x) => return Some(x),
                ExprKind::ExprWithCleanups
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ImplicitCastExpr => x = ex.operand(x),
                ExprKind::CXXStdInitializerListExpr => x = ex.operand(ex.operand(x)),
                ExprKind::InitListExpr => return Some(x),
                ExprKind::CXXConstructExpr if ex.construct_info(x).list => return Some(x),
                _ => return None,
            }
        }
    }

    fn init_list_entity_unbound(
        &mut self,
        ty: QualType,
        l: &InitList,
        entity: Loc,
        ctx: ConvCtx,
        param: Option<Diag>,
    ) -> ExprId {
        if self.is_error_type(ty) {
            return self.perform_init(ty, Initializer::List(l.clone()), entity, false);
        }
        if let Some(e) = self.class_element_list_init(ty, l, ctx, entity, param.clone()) {
            return e;
        }
        // Scalars only: a class (aggregate or not, complete or not yet
        // instantiated) takes its braces. Not in an instantiation, where
        // clang 19 and 22 are silent (checked: `return {a == b};` in a
        // function template).
        if self.inst.stack.is_empty()
            && !self.is_aggregate(ty)
            && self.ast.types.as_record(ty).is_none()
            && !self.ast.types.is_reference(ty)
            && let [InitItem { value: InitValue::Expr(_), designator }] = l.items.as_slice()
            && designator.is_empty()
        {
            let msg = self.diag(DiagId::sema_braces_around_init, l.lbrace);
            self.emit(msg);
        }
        // A non-aggregate class parameter is constructed from the list:
        // the explicit or deleted constructor error of that call carries
        // the parameter note (clang `PrintInitLocationNote`).
        let ctor_param = param.is_some()
            && self.ast.types.as_record(ty).is_some_and(|r| {
                self.instantiate_for_init(r, l.lbrace);
                !self.is_aggregate(ty)
            });
        if ctor_param {
            self.list_param_note = param;
        }
        let e = self.init_from_list_at(ty, l, Some(entity));
        self.list_param_note = None;
        e
    }

    /// A value-initialized member with no initializer: a nested list for a
    /// class or an array of classes, `ImplicitValueInitExpr` otherwise
    /// (clang's `InitListChecker` fillers). In C every filler is an
    /// `ImplicitValueInitExpr` (C has no list-initialization of a
    /// subaggregate without braces; clang's C `InitListChecker`), which
    /// codegen emits as the null of the named type.
    pub(crate) fn filler(&mut self, ty: QualType, at: Loc) -> ExprId {
        if self.is_c() {
            return self.builder().implicit_value_init(ty);
        }
        let mut base = ty;
        while self.ast.types.array_size(base).is_some()
            && let Some(e) = self.ast.types.element(base)
        {
            base = e;
        }
        if self.ast.types.as_record(base).is_some() {
            let empty = InitList { items: Vec::new(), lbrace: at, rbrace: at, kept: false };
            return self.init_from_list(ty, &empty);
        }
        self.builder().implicit_value_init(ty)
    }

    /// Whether member `d` is lexically inside a class still being defined
    /// (its default member initializers are not parsed yet).
    fn in_class_being_defined(&self, d: DeclId) -> bool {
        let mut c = self.ast.decls.get(d).ctx();
        for _ in 0..256 {
            let Some(r) = c else { return false };
            if self
                .ast
                .decls
                .record(r)
                .is_some_and(|x| x.defn.contains(DefinitionBits::BEING_DEFINED))
            {
                return true;
            }
            c = self.ast.decls.lexical_ctx(r);
        }
        false
    }

    /// A field with no initializer in an aggregate initialization: its
    /// default member initializer ([dcl.init.aggr]/5.1, a
    /// `CXXDefaultInitExpr`), else the value-initializing [`Sema::filler`].
    pub(crate) fn field_filler(&mut self, f: DeclId, at: Loc) -> ExprId {
        let fty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        // A field whose initializer failed (clang: `BuildCXXDefaultInitExpr`
        // fails, the list is invalid).
        if self.ast.decls.get(f).has(DeclFlags::INVALID) {
            // clang 22's aggregate initialization reports each use of a
            // default member initializer it has no expression for (not
            // parsed yet, or one that failed outside an instantiation),
            // even after the field was invalidated (spec/sema.md §1.1).
            let init = self.ast.decls.field(f).and_then(|x| x.init);
            let unparsed = init.is_none() && self.in_class_being_defined(f);
            let failed = init.is_none_or(|e| self.is_err_expr(e))
                && self
                    .ast
                    .decls
                    .get(f)
                    .ctx()
                    .is_none_or(|r| self.ast.instantiated_from(r).is_none());
            if self.clang_compat >= 22
                && self.field_has_nsdmi(f)
                && (unparsed || failed)
                && !self.inst.deferred_nsdmis.contains_key(&f)
            {
                self.default_member_init_not_yet_parsed(f, at);
            }
            return self.recover(fty, &[], at);
        }
        if self.field_has_nsdmi(f) {
            let ctx = self.context();
            let res = self.default_member_init(f, ctx, at);
            if let Some(e) = res {
                self.note_default_use(e, f, at);
                return e;
            }
            return self.recover(fty, &[], at);
        }
        // [dcl.init.aggr]/5.2-3: an element of reference type that is
        // neither explicitly initialized nor has a default member
        // initializer makes the program ill-formed (clang's
        // `err_init_reference_member_uninitialized`).
        if !self.is_c() && self.ast.types.is_reference(fty) {
            self.uninit_reference_member(f, fty, at);
            return self.recover(fty, &[], at);
        }
        self.with_omitted_init(OmittedInit::Field(f), |s| s.filler(fty, at))
    }

    /// Runs `f`, the value-initialization of the element `o` that has no
    /// initializer; each error it emits takes clang's
    /// `note_in_omitted_aggregate_initializer` (spec/sema.md §6).
    pub(crate) fn with_omitted_init<R>(
        &mut self,
        o: OmittedInit,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.omitted_inits.push(o);
        let r = f(self);
        self.omitted_inits.pop();
        r
    }

    /// The note for `o`: an array element and the trailing elements of an
    /// array new at the list's `}`, a field at the field.
    pub(crate) fn omitted_init_note(&self, o: OmittedInit) -> Diag {
        let id = DiagId::note_in_omitted_aggregate_initializer;
        match o {
            OmittedInit::Element(i, at) => self.diag(id, at).arg(0u8).arg(i.to_string()),
            OmittedInit::Field(f) => {
                self.diag(id, self.ast.decls.get(f).loc()).arg(2u8).arg(self.decl_arg(f))
            }
            OmittedInit::Trailing(at) => self.diag(id, at).arg(1u8).arg(String::new()),
        }
    }

    /// Parenthesized aggregate initialization ([dcl.init.general]/16.5,
    /// /16.6.2.2, P0960) of the array or class `ty` from `args`: each
    /// element is copy-initialized from its argument (no brace elision,
    /// narrowing allowed); the rest take their default member initializer
    /// or are value-initialized. `at` is the entity (where an excess
    /// argument is reported), `rparen` the `)`.
    pub(crate) fn paren_aggregate_init(
        &mut self,
        ty: QualType,
        args: &[ExprId],
        at: Loc,
        rparen: Loc,
    ) -> ExprId {
        if self.is_invalid_class(ty) {
            return self.recover(ty, args, at);
        }
        if self.ast.types.is_array(ty) {
            let elem = self.ast.types.element(ty).unwrap_or(QualType::ERROR);
            let bound = self.ast.types.array_size(ty);
            // Every argument initializes an element, past the bound too;
            // the first failure ends it, then the excess is reported
            // (clang `TryOrBuildParenListInitialization`).
            let mut inits = Vec::with_capacity(args.len());
            for &a in args {
                let e = self.paren_element_init(elem, a, entity::ELEMENT);
                if self.is_err_expr(e) {
                    return self.recover(ty, args, at);
                }
                inits.push(e);
            }
            if bound.is_some_and(|n| args.len() as u64 > n) {
                return self.paren_excess(ty, args, at, "0");
            }
            let n = bound.unwrap_or(args.len() as u64);
            let filler = if n > args.len() as u64 {
                // Value-initialized (arrays of) class elements: clang's
                // filler is the default construction (`zeroing` unless the
                // constructor is user-provided), one `CXXConstructExpr` of
                // the array type for a multidimensional array.
                Some(self.paren_value_init(elem, at))
            } else {
                None
            };
            let ty =
                if bound.is_none() { self.ast.types.constant_array(elem, n, None) } else { ty };
            return self.builder().paren_list_init(ty, &inits, filler, at, rparen);
        }
        let Some(r) = self.ast.types.as_record(ty) else {
            return self.recover(ty, args, at);
        };
        let def = self.ast.definition(r).unwrap_or(r);
        if self.ast.decls.record(def).is_some_and(|x| x.tag == TagKind::Union) {
            return self.paren_union_init(ty, def, args, at, rparen);
        }
        let bases = self.init_bases(def);
        let fields = self.init_fields(def);
        let nb = bases.len();
        // The subobjects in order, the first failure ending it; then the
        // excess arguments.
        let mut inits = Vec::with_capacity(nb + fields.len());
        for i in 0..nb + fields.len() {
            let ety = if i < nb {
                bases[i]
            } else {
                self.ast.decls.get(fields[i - nb]).ty().unwrap_or(QualType::ERROR)
            };
            let e = match args.get(i) {
                Some(&a) if i < nb => match self.take_braced_arg(a) {
                    Some(l) => self.init_base_list(ety, |s| {
                        s.init_list_entity(ety, &l, l.lbrace, ConvCtx::Initialization, None)
                    }),
                    None => self.init_base_element(ety, a),
                },
                Some(&a) => {
                    let e = self.paren_element_init(ety, a, entity::MEMBER);
                    let el = self.begin_loc(e);
                    self.check_bit_field_init(fields[i - nb], e, el);
                    e
                }
                None if i < nb => self.as_base_subobject(|s| s.paren_value_init(ety, at)),
                None => {
                    let f = fields[i - nb];
                    if self.field_has_nsdmi(f) {
                        self.field_filler(f, rparen)
                    } else if self.ast.types.is_reference(ety) {
                        self.uninit_reference_member(f, ety, rparen);
                        return self.recover(ty, args, at);
                    } else {
                        self.paren_value_init(ety, at)
                    }
                }
            };
            if self.is_err_expr(e) {
                return self.recover(ty, args, at);
            }
            inits.push(e);
        }
        if args.len() > nb + fields.len() {
            return self.paren_excess(ty, args, at, "4");
        }
        self.builder().paren_list_init(ty, &inits, None, at, rparen)
    }

    /// `e` with the first token of the parenthesized aggregate
    /// initialization it is or holds (under implicit wrappers and the
    /// cast that writes it) recorded as `begin`: the `(` of `T x(a, b)`,
    /// `T(a, b)` and `new T(a, b)`, the cast of `static_cast<T>(a)`
    /// (clang's `CXXParenListInitExpr::getBeginLoc`; spec/ast.md §21).
    pub fn keep_paren_list_begin(&mut self, e: ExprId, begin: Loc) -> ExprId {
        let mut x = e;
        let mut cast = false;
        for _ in 0..8 {
            let k = self.ast.exprs.get(x).kind();
            match k {
                ExprKind::ImplicitCastExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::ConstantExpr
                | ExprKind::CXXFunctionalCastExpr
                | ExprKind::CXXStaticCastExpr
                | ExprKind::CStyleCastExpr => {
                    // One written cast: an operand cast in its own right
                    // (`static_cast<A>(A(1))`) is not this list's.
                    let written = k != ExprKind::ImplicitCastExpr
                        && k != ExprKind::MaterializeTemporaryExpr
                        && k != ExprKind::CXXBindTemporaryExpr
                        && k != ExprKind::ExprWithCleanups
                        && k != ExprKind::ConstantExpr;
                    if written && std::mem::replace(&mut cast, true) {
                        break;
                    }
                    match self.ast.exprs.first_child(x, &self.ast.lists) {
                        Some(c) => x = c,
                        None => break,
                    }
                }
                ExprKind::CXXParenListInitExpr => {
                    if begin.is_valid() && self.ast.templates.expr_begin.get(x).is_none() {
                        let _ = self.ast.templates.expr_begin.insert(x, begin);
                    }
                    break;
                }
                _ => break,
            }
        }
        e
    }

    /// Verify-only parenthesized aggregate initialization (spec/sema.md
    /// "Verify-only initialization"; clang `TryOrBuildParenListInitialization`
    /// with `VerifyOnly`): whether [`Sema::paren_aggregate_init`] of `ty`
    /// from `args` would succeed, with no lasting effect. It is attempted
    /// with its diagnostics dropped, in an unevaluated context (nothing it
    /// names is odr-used, so no function is instantiated or implicit
    /// member defined, and its temporaries add no cleanups), and the
    /// braced-init-list arguments it consumes are put back. Class
    /// templates it needs complete are still instantiated, as in clang.
    /// The caller builds the initialization afresh when it succeeds.
    pub(crate) fn verify_paren_aggregate_init(
        &mut self,
        ty: QualType,
        args: &[ExprId],
        at: Loc,
        rparen: Loc,
    ) -> bool {
        let braced = self.braced_args.clone();
        let tl = self.token_less_rollback_mark();
        let (e, _) = self.discarding_pending_uses(|s| {
            s.in_aggregate_trial(|s| s.capturing(|s| s.paren_aggregate_init(ty, args, at, rparen)))
        });
        self.rollback_token_less(tl);
        self.braced_args = braced;
        !self.is_err_expr(e)
    }

    /// clang's `err_excess_initializers` of a parenthesized aggregate
    /// initialization, at the entity `at`, once the elements are
    /// initialized (`kind`: "0" array, "3" union, "4" struct).
    fn paren_excess(&mut self, ty: QualType, args: &[ExprId], at: Loc, kind: &str) -> ExprId {
        let msg = self.diag(DiagId::sema_excess_initializers, at).arg(kind);
        self.emit(msg);
        self.recover(ty, args, at)
    }

    /// An element (or member) of a parenthesized aggregate initialization
    /// copy-initialized from the argument `a` ([dcl.init.general]/16.6.2.2):
    /// a braced-init-list argument (`int a[2][2]({1, 2}, {3})`, the
    /// call-argument placeholder of [`Sema::act_on_braced_arg`]) is
    /// copy-list-initialization of the element.
    /// `entity` names it in a failed conversion ([`entity`]).
    fn paren_element_init(&mut self, ety: QualType, a: ExprId, entity: &'static str) -> ExprId {
        self.with_init_entity(entity, |s| {
            if let Some(l) = s.take_braced_arg(a) {
                return s.init_list_entity(ety, &l, l.lbrace, ConvCtx::Initialization, None);
            }
            let loc = s.begin_loc(a);
            s.init_from_expr(ety, a, ConvCtx::Initialization, loc)
        })
    }

    /// Runs `f` with `entity` as the entity a failed initialization
    /// names ([`Sema::init_entity`]), restoring the enclosing one.
    pub(crate) fn with_init_entity<T>(
        &mut self,
        entity: &'static str,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let saved = self.init_entity.replace(entity);
        let r = f(self);
        self.init_entity = saved;
        r
    }

    /// Parenthesized aggregate initialization of the union `ty` (definition
    /// `def`): the single argument copy-initializes the first member
    /// ([dcl.init.general]/16.6.2.2); a second argument is excess.
    fn paren_union_init(
        &mut self,
        ty: QualType,
        def: DeclId,
        args: &[ExprId],
        at: Loc,
        rparen: Loc,
    ) -> ExprId {
        let fields = self.init_fields(def);
        let Some(&a) = args.first() else {
            return self.recover(ty, args, at);
        };
        // A union without members takes no argument.
        let Some(&f) = fields.first() else {
            return self.paren_excess(ty, args, at, "3");
        };
        let fty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        let init = self.paren_element_init(fty, a, entity::MEMBER);
        if self.is_err_expr(init) {
            return self.recover(ty, args, at);
        }
        if args.len() > 1 {
            return self.paren_excess(ty, args, at, "3");
        }
        let el = self.begin_loc(init);
        self.check_bit_field_init(f, init, el);
        self.builder().paren_list_init_union(ty, init, f, at, rparen)
    }

    /// clang's `err_init_reference_member_uninitialized`: the reference
    /// member `f` of type `ty` takes no argument of a parenthesized
    /// aggregate initialization ([dcl.init.general]/16.6.2.3).
    fn uninit_reference_member(&mut self, f: DeclId, ty: QualType, at: Loc) {
        let t = self.ty_arg(ty);
        let floc = self.ast.decls.get(f).loc();
        let note = self.diag(DiagId::note_uninit_reference_member, floc);
        let msg =
            self.diag(DiagId::sema_init_reference_member_uninitialized, at).arg(t).with_note(note);
        self.emit(msg);
    }

    /// A value-initialized element of a parenthesized aggregate
    /// initialization ([dcl.init.general]/16.6.2.2, /9): a class by its
    /// default constructor (zero-initialized first unless that is
    /// user-provided), anything else as an `ImplicitValueInitExpr`.
    pub(crate) fn paren_value_init(&mut self, ty: QualType, at: Loc) -> ExprId {
        if self.ast.types.as_record(self.base_element(ty)).is_some()
            && let Some(e) = self.value_init_class(ty, at)
        {
            return e;
        }
        self.builder().implicit_value_init(ty)
    }

    /// Whether `e` is a prvalue of the class type `ty`.
    fn is_prvalue_of_class(&self, e: ExprId, ty: QualType) -> bool {
        self.ast.exprs.get(e).value_category() == ValueCategory::PRValue
            && self
                .ast
                .types
                .as_record(self.ety(e))
                .zip(self.ast.types.as_record(ty))
                .is_some_and(|(a, b)| self.ast.first(a) == self.ast.first(b))
    }

    /// Whether `e` has the class type `ty` or a class derived from it.
    fn is_class_or_derived(&self, e: ExprId, ty: QualType) -> bool {
        self.ast.types.as_record(self.ety(e)).zip(self.ast.types.as_record(ty)).is_some_and(
            |(a, b)| self.ast.first(a) == self.ast.first(b) || conv::is_derived_from(self, a, b),
        )
    }

    /// As [`Self::is_class_or_derived`], instantiating `e`'s class at
    /// `loc` to decide ([`Sema::derived_from_at`]).
    fn is_class_or_derived_at(&mut self, e: ExprId, ty: QualType, loc: Loc) -> bool {
        let ety = self.ety(e);
        match (self.ast.types.as_record(ety), self.ast.types.as_record(ty)) {
            (Some(a), Some(b)) => {
                conv::bases::same_class(self, a, b) || self.derived_from_at(ety, ty, loc)
            }
            _ => false,
        }
    }

    /// Runs `f` with the outermost constructor call built for a base
    /// subobject (clang `EK_Base`): the base-object variant is called
    /// (Itanium C2; spec/sema-class.md §5.6). `f` must reach a
    /// constructor of the base itself.
    fn as_base_subobject<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.ctor_entity = Some((
            crate::class::InitEntity::Base { inherited_virtual: false },
            kiln_ast::expr::ConstructionKind::NonVirtualBase,
        ));
        let r = f(self);
        self.ctor_entity = None;
        r
    }

    /// Whether a braced or value-initialization of the base `bty` is by a
    /// constructor of `bty` itself (not an aggregate initialization,
    /// whose elements are complete objects).
    fn base_inits_by_ctor(&self, bty: QualType) -> bool {
        self.ast.types.as_record(bty).is_some() && !self.is_aggregate(bty)
    }

    /// A value-initialized or braced base element: a constructor call
    /// builds the base subobject.
    fn init_base_list(&mut self, bty: QualType, f: impl FnOnce(&mut Self) -> ExprId) -> ExprId {
        if self.base_inits_by_ctor(bty) { self.as_base_subobject(f) } else { f(self) }
    }

    /// A base element initialized from the expression `e`. A source of
    /// the base class or a class derived from it is copied or moved by
    /// the base-object constructor; a prvalue of the base class is
    /// materialized first (clang does not elide into a base subobject,
    /// which may overlap other members). Anything else converts as a
    /// complete object (a converting constructor's temporary).
    fn init_base_element(&mut self, bty: QualType, e: ExprId) -> ExprId {
        let ety = self.ety(e);
        let loc = self.begin_loc(e);
        if self.is_class_or_derived(e, bty) {
            let m = if self.is_prvalue_of_class(e, bty) {
                self.materialize_temporary(e, ety, false)
            } else {
                e
            };
            let x = self.as_base_subobject(|s| {
                s.construct_from_class(m, bty, ConvCtx::Initialization, loc, DeletedAs::Call)
            });
            if let Some(x) = x {
                return x;
            }
        }
        self.init_from_expr(bty, e, ConvCtx::Initialization, loc)
    }

    /// The direct base classes of the aggregate `def`, as the types of
    /// its first elements ([dcl.init.aggr]/2).
    pub(crate) fn init_bases(&self, def: DeclId) -> Vec<QualType> {
        self.ast.decls.bases(def, &self.ast.lists).map(|b| b.ty).collect()
    }

    /// The members of a class that take part in aggregate initialization:
    /// fields, without unnamed bit-fields ([dcl.init.aggr]/2).
    pub(crate) fn init_fields(&self, r: DeclId) -> Vec<DeclId> {
        let def = self.ast.definition(r).unwrap_or(r);
        self.ast
            .decls
            .members(def)
            .filter(|&f| {
                let n = self.ast.decls.get(f);
                n.kind() == DeclKind::Field
                    && !(n.name().is_empty()
                        && self
                            .ast
                            .decls
                            .field(f)
                            .is_some_and(|x: &FieldData| x.bit_width.is_some()))
            })
            .collect()
    }

    /// Whether aggregate `ty` has no elements ([dcl.init.aggr]/2): an
    /// array of bound 0, or a class without direct bases and without
    /// members other than unnamed bit-fields. Brace elision never enters
    /// such an aggregate ([dcl.init.aggr]/16 takes no clause for it; clang
    /// and GCC reject the clause instead, `initializer for aggregate with
    /// no elements requires explicit braces`). The one rule for both
    /// initialization (`init_element`) and the overload viability walk
    /// (`aggregate_list_walk`).
    pub(crate) fn aggregate_has_no_elements(&self, ty: QualType) -> bool {
        if self.ast.types.is_array(ty) {
            return self.ast.types.array_size(ty) == Some(0);
        }
        let Some(r) = self.ast.types.as_record(ty) else {
            return false;
        };
        let def = self.ast.definition(r).unwrap_or(r);
        self.init_bases(def).is_empty() && self.init_fields(def).is_empty()
    }

    /// `char s[] = {"..."}`, `char s[N]{"..."}`: a character array
    /// initialized by a braced list whose first element is a string
    /// literal is initialized from the literal ([dcl.init.string]/1, "an
    /// appropriately-typed string-literal enclosed in braces";
    /// [dcl.init.list]/3.3). A further element is clang's "excess
    /// elements in char array initializer". `None` if the rule does not
    /// apply.
    fn braced_string_init(
        &mut self,
        ty: QualType,
        l: &InitList,
        entity: Option<Loc>,
    ) -> Option<ExprId> {
        if !self.ast.types.is_array(ty) {
            return None;
        }
        let Some(InitItem { value: InitValue::Expr(x), designator }) = l.items.first() else {
            return None;
        };
        let x = *x;
        let elem = self.ast.types.element(ty)?;
        if !designator.is_empty()
            || self
                .string_lit_of(x)
                .is_none_or(|s| self.string_init_compat(elem, s) != StringInit::Ok)
        {
            return None;
        }
        let extra = l.items.get(1).map(|extra| match extra.value {
            InitValue::Expr(e) => self.begin_loc(e),
            InitValue::List(_) => extra.value.loc(self),
        });
        if self.is_c() {
            // C: a warning after the string's own, the excess clauses
            // ignored (clang
            // `ext_excess_initializers_in_char_array_initializer`).
            let e = self.init_from_expr(ty, x, ConvCtx::Initialization, entity.unwrap_or(l.lbrace));
            if let Some(at) = extra {
                let msg = self.diag(DiagId::sema_excess_initializers_in_char_array_c, at);
                self.emit(msg);
            }
            return Some(e);
        }
        if let Some(at) = extra {
            self.agg_excess.set(true);
            let msg = self.diag(DiagId::sema_excess_initializers_in_char_array, at);
            self.emit(msg);
        }
        Some(self.init_from_expr(ty, x, ConvCtx::Initialization, entity.unwrap_or(l.lbrace)))
    }

    /// List-initialization ([dcl.init.list]/3).
    pub fn init_from_list(&mut self, ty: QualType, l: &InitList) -> ExprId {
        self.init_from_list_at(ty, l, None)
    }

    /// List-initialization of an entity at `entity` (its name, or the
    /// start of the expression for temporaries, return values and
    /// assignments): too many elements for a scalar are reported there
    /// (clang's `FK_TooManyInitsForScalar`; a scalar member's nested list
    /// passes its `{`); nested aggregate lists report at the excess
    /// element.
    pub(crate) fn init_from_list_at(
        &mut self,
        ty: QualType,
        l: &InitList,
        entity: Option<Loc>,
    ) -> ExprId {
        // A list nested in the one being checked at the same instantiation
        // depth (a sub-aggregate's or an element's braces) shares its
        // state, as it shares clang's `InitListChecker`. A list checked at
        // another depth, by an instantiation one of its elements needed
        // (the partial match a constructor template's default template
        // argument instantiates), is a separate initialization with its own
        // `hadError`: it gets its own mark and excess flag, and the outer
        // list's are restored afterwards, so a failure inside the inner
        // list, trapped in a SFINAE context or not, fails the inner list
        // (WP-5119). An error the inner list diagnoses still raises the
        // count past the outer mark, as it did before.
        let outer = self.agg_error_mark;
        let depth = self.inst.stack.len();
        if outer.is_some_and(|(_, d)| d == depth) {
            return self.init_from_list_in(ty, l, entity);
        }
        let outer_excess = self.agg_excess.replace(false);
        let mark = self.diags.unrecoverable_error_count();
        self.agg_error_mark = Some((mark, depth));
        let e = self.init_from_list_in(ty, l, entity);
        self.agg_error_mark = outer;
        if self.agg_excess.replace(outer_excess) || self.diags.unrecoverable_error_count() > mark {
            // clang's failed `InitListChecker` (`hadError`): the
            // initialization is an `ExprError`, so no full-expression
            // warning looks into it and the variable is not usable in
            // constant expressions.
            let r = self.recover(ty, &[e], l.lbrace);
            return self.mark_expr_error(r);
        }
        e
    }

    /// The elements of `int x = {{1}};` ([dcl.init.list]/3.9 with a nested
    /// list `inner`): clang warns and initializes from the inner list. An
    /// instantiation warns again, for it starts from the written list; for
    /// braces the pattern kept, with an id that is no substitution failure.
    fn nested_scalar_list(
        &mut self,
        ty: QualType,
        inner: &InitList,
        entity: Option<Loc>,
    ) -> Vec<ExprId> {
        let id = if inner.kept {
            DiagId::sema_many_braces_around_scalar_kept
        } else {
            DiagId::sema_many_braces_around_scalar
        };
        self.emit(self.diag(id, inner.lbrace).per_instantiation());
        let e = self.init_from_list_at(ty, inner, entity);
        let list = self.ast.exprs.init_list_inits(e);
        let mut elements: Vec<ExprId> = self.ast.lists.iter(list).collect();
        if self.in_template() {
            // A pattern keeps the inner braces too: `const int &r = {{i}};`
            // binds to a copy, `{i}` to `i` ([dcl.init.list]/3.9, /3.10).
            for x in &mut elements {
                *x = self.builder().braced_element(*x, inner.lbrace, inner.rbrace);
            }
        }
        elements
    }

    fn init_from_list_in(&mut self, ty: QualType, l: &InitList, entity: Option<Loc>) -> ExprId {
        // `__mfp8` is neither scalar nor aggregate: no braces, even around
        // one `__mfp8` (clang `InitListChecker::CheckListElementTypes`,
        // WP-1791).
        if self.ast.types.builtin(ty) == Some(kiln_ast::types::BuiltinType::MFloat8) {
            let msg =
                self.diag(DiagId::sema_illegal_initializer_type, l.lbrace).arg(self.ty_arg(ty));
            self.emit(msg);
            return self.recover(ty, &[], l.lbrace);
        }
        // `_Atomic(T)` takes no braces (clang `InitListChecker`), but a
        // single element of class type initializes it (WP-165).
        if self.ast.types.as_atomic(ty).is_some() {
            if let [InitItem { value: InitValue::Expr(x), designator }] = l.items.as_slice()
                && designator.is_empty()
                && self.ast.types.as_record(self.ety(*x)).is_some()
            {
                let at = entity.unwrap_or(l.lbrace);
                return self.init_from_expr(ty, *x, ConvCtx::Initialization, at);
            }
            let msg =
                self.diag(DiagId::sema_illegal_initializer_type, l.lbrace).arg(self.ty_arg(ty));
            self.emit(msg);
            return self.recover(ty, &[], l.lbrace);
        }
        if let Some(r) = self.ast.types.as_record(ty) {
            // Whether it is an aggregate needs its definition.
            self.instantiate_for_init(r, l.lbrace);
        }
        if self.is_invalid_class(ty) {
            return self.recover(ty, &[], l.lbrace);
        }
        if let Some(e) = self.braced_string_init(ty, l, entity) {
            return e;
        }
        if self.is_list_aggregate(ty) {
            // [dcl.init.list]/3.2: an aggregate class initialized from a
            // single element of the same or a derived class type is
            // initialized from that element. A C++11 rule (DR1467; clang
            // `TryListInitialization`): in C++03 the element initializes
            // the first member, `Meta m = {d};` is an error.
            if let Some(r) = self.ast.types.as_record(ty)
                && let [InitItem { value: InitValue::Expr(x), designator }] = l.items.as_slice()
                && designator.is_empty()
                && self.std >= kiln_lex::Std::Cxx11
                && let Some(u) = self.ast.types.as_record(self.ety(*x))
                && (conv::bases::same_class(self, u, r)
                    || self.derived_from_at(self.ety(*x), ty, l.lbrace))
            {
                let e = self.init_from_expr(ty, *x, ConvCtx::Initialization, l.lbrace);
                let begin = self.list_copy_begin(l);
                // `T{x}` of an aggregate has its type in the functional
                // cast around this copy (`Sema::act_on_list_cast`).
                return self.keep_list_copy_braces(e, *x, begin, l.rbrace, false);
            }
            if self.ast.types.as_record(ty).is_some() && !self.require_complete(ty, l.lbrace) {
                // clang reports it at the variable (WP-1312).
                let msg = self
                    .diag(DiagId::sema_typecheck_decl_incomplete_type, entity.unwrap_or(l.lbrace))
                    .arg(self.ty_arg(ty));
                self.emit(self.incomplete_note(msg, ty));
                return self.recover(ty, &[], l.lbrace);
            }
            return self.in_init_list(|s| s.aggregate_list_init(ty, l));
        }
        if self.is_vector_type(ty) {
            let at = entity.unwrap_or(l.lbrace);
            return self.in_init_list(|s| s.vector_list_init(ty, l, at));
        }
        if let Some(e) = self.in_init_list(|s| s.complex_list_init(ty, l)) {
            return e;
        }
        if let Some(e) =
            self.list_construct(ty, l, InitStyle::CopyList, entity.unwrap_or(l.lbrace), None)
        {
            return e;
        }
        let designated = l.items.iter().any(|i| !i.designator.is_empty());
        if self.ast.types.is_reference(ty) {
            return self.reference_list_init(ty, l, entity, InitStyle::CopyList);
        }
        // Scalar ([dcl.init.list]/3.9-10).
        let at = entity.unwrap_or(l.lbrace);
        if designated && !self.is_error_type(ty) {
            return self.designated_non_aggregate(ty, l, at);
        }
        if let Some(e) = self.class_element_list_init(ty, l, ConvCtx::Initialization, at, None) {
            return e;
        }
        self.in_init_list(|s| s.scalar_list_init(ty, l, entity))
    }

    /// Runs `f`, the check of a list whose elements initialize the
    /// elements of an aggregate, a vector or a scalar, in the evaluation
    /// context of the list ([`Sema::enter_init_list`]): what the element
    /// conversions and the fillers call is needed for constant evaluation
    /// there. A constructor called with the elements is not (clang's
    /// `InitListChecker` against `PerformConstructorInitialization`).
    pub(crate) fn in_init_list<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let mark = self.enter_init_list();
        let r = f(self);
        self.exit_init_list(mark);
        r
    }

    /// List-initialization of the scalar `ty` ([dcl.init.list]/3.9-10)
    /// from a list with no designator.
    fn scalar_list_init(&mut self, ty: QualType, l: &InitList, entity: Option<Loc>) -> ExprId {
        let mut inits = Vec::new();
        match l.items.first() {
            Some(InitItem { value: InitValue::Expr(e), designator }) if designator.is_empty() => {
                inits.push(self.scalar_list_element(*e, ty));
            }
            Some(InitItem { value: InitValue::List(inner), designator })
                if designator.is_empty() =>
            {
                inits = self.nested_scalar_list(ty, inner, entity);
            }
            _ => {}
        }
        if let Some(extra) = l.items.get(1) {
            if self.is_c() {
                self.excess_c(extra, "2");
            } else {
                let at = entity.unwrap_or_else(|| extra.value.loc(self));
                let msg = self.diag(DiagId::sema_excess_initializers, at).arg("2");
                self.emit(self.ref_temp_noted(msg));
            }
        }
        self.builder().init_list(ty, &inits, None, None, l.lbrace, l.rbrace)
    }

    /// The element `e` of a scalar's braced list, converted to `ty`
    /// ([dcl.init.list]/3.9).
    fn scalar_list_element(&mut self, e: ExprId, ty: QualType) -> ExprId {
        self.check_narrowing(e, ty, ty);
        // clang's verifying pass checks the element first
        // (`InitListChecker` `CheckScalarType`, VerifyOnly): a function
        // template-id is resolved for it too.
        self.rerun_template_id_resolution(e, ty);
        let x = self.convert_for_init(e, ty, ConvCtx::Initialization);
        // An element that fails to convert in a SFINAE context (a scoped
        // enumeration to an integer or another enumeration) fails the
        // list, as an aggregate's element does (`init_element`, WP-5119).
        if self.failed_in_sfinae(x) {
            self.agg_excess.set(true);
        }
        x
    }

    /// List-initialization of an aggregate from `l`'s elements
    /// ([dcl.init.aggr]), an element left over being an excess one.
    fn aggregate_list_init(&mut self, ty: QualType, l: &InitList) -> ExprId {
        let mut pos = 0;
        let designated = self.in_template() && l.items.iter().any(|i| !i.designator.is_empty());
        let outer = if designated { self.designator_pending.replace(Vec::new()) } else { None };
        let outer_end = self.agg_list_end.replace(l.rbrace);
        self.designated_depth += u32::from(designated);
        let e = self.check_aggregate(ty, &l.items, &mut pos, true, l.lbrace, l.rbrace);
        self.agg_list_end = outer_end;
        if designated {
            let held = std::mem::replace(&mut self.designator_pending, outer);
            if let Some(held) = held.filter(|h| !h.is_empty()) {
                self.designator_rewarn.insert(e, held);
            }
        }
        if pos < l.items.len() {
            self.excess(ty, &l.items[pos]);
        }
        if designated {
            // Instantiation rebuilds a designated list as written.
            self.note_syntactic_list(e, l);
            self.designated_depth -= 1;
            if self.designated_depth == 0 {
                self.written_lists.clear();
            }
        }
        e
    }

    /// List-initialization of a vector (clang `InitListChecker::
    /// CheckVectorType`, C++ rules): a leading non-list vector element
    /// copy-initializes the whole vector; otherwise each element
    /// initializes one vector element, the rest are zero (no filler in
    /// the list, as clang), and an element past the last is "excess
    /// elements in vector initializer". A vector is not an aggregate
    /// ([dcl.init.list]/3.1; clang `FK_DesignatedInitForNonAggregate`),
    /// so a designated list is an error at `at`.
    fn vector_list_init(&mut self, ty: QualType, l: &InitList, at: Loc) -> ExprId {
        if l.items.iter().any(|i| !i.designator.is_empty()) && !self.is_error_type(ty) {
            return self.designated_non_aggregate(ty, l, at);
        }
        let top = self.ast.types.desugar_top(ty);
        let (elem, count) = match self.ast.types.view(top.ty()) {
            kiln_ast::types::TypeView::Vector { elem, count, .. } => (elem, count as usize),
            _ => return self.recover(ty, &[], l.lbrace),
        };
        let mut inits = Vec::new();
        let mut pos = 0;
        if let Some(InitItem { value: InitValue::Expr(e), designator }) = l.items.first()
            && designator.is_empty()
            && self.is_vector_type(self.ety(*e))
        {
            let at = self.begin_loc(*e);
            // clang copy-initializes from the element as an element of the
            // list: an `int` to `bool` vector conversion narrows.
            self.check_narrowing(*e, ty, ty);
            let x = self.init_from_expr(ty, *e, ConvCtx::Initialization, at);
            if self.is_err_expr(x) {
                return self.recover(ty, &[x], l.lbrace);
            }
            inits.push(x);
            pos = 1;
        } else {
            inits = self.vector_elements(elem, count, &l.items, &mut pos, true);
        }
        if let Some(extra) = l.items.get(pos) {
            if self.is_c() {
                self.excess_c(extra, "1");
            } else {
                let at = extra.value.loc(self);
                let msg = self.diag(DiagId::sema_excess_initializers, at).arg("1");
                self.emit(self.ref_temp_noted(msg));
            }
        }
        self.builder().init_list(ty, &inits, None, None, l.lbrace, l.rbrace)
    }

    /// Up to `count` vector elements of type `elem` from `items[*pos..]`
    /// (clang `CheckVectorType`), one item each. A designator ends a
    /// brace-elided list after its first item (a braced vector list with
    /// a designator was rejected as a non-aggregate).
    fn vector_elements(
        &mut self,
        elem: QualType,
        count: usize,
        items: &[InitItem],
        pos: &mut usize,
        braced: bool,
    ) -> Vec<ExprId> {
        let mut inits = Vec::new();
        while inits.len() < count && *pos < items.len() {
            let item = &items[*pos];
            // The designator of the item that started a brace-elided
            // list names this vector, not one of its elements.
            if !item.designator.is_empty() && (braced || !inits.is_empty()) {
                break;
            }
            let x = match &item.value {
                InitValue::Expr(e) => self.vector_element(*e, elem),
                InitValue::List(inner) => self.init_from_list(elem, inner),
            };
            inits.push(x);
            *pos += 1;
        }
        inits
    }

    /// One vector element of type `elem` from `e` (clang
    /// `CheckScalarType` with a vector-element entity): a vector operand
    /// is "cannot initialize a vector element".
    fn vector_element(&mut self, e: ExprId, elem: QualType) -> ExprId {
        let et = self.ety(e);
        if self.is_vector_type(et) && !self.expr_is_type_dependent(e) {
            let lv = self.ast.exprs.get(e).value_category() == ValueCategory::LValue;
            let at = self.begin_loc(e);
            let msg = self
                .diag(DiagId::sema_init_vector_element_failed, at)
                .arg(self.ty_arg(elem))
                .arg(if lv { "1" } else { "0" })
                .arg(self.ty_arg(et));
            self.emit(msg);
            return self.recover(elem, &[e], at);
        }
        self.check_narrowing(e, elem, elem);
        self.convert_for_init(e, elem, ConvCtx::Initialization)
    }

    /// A brace-elided GNU vector member ([dcl.init.aggr]/16; clang
    /// `CheckImplicitInitList` of a vector): up to N scalar items.
    fn elided_vector_init(
        &mut self,
        ty: QualType,
        items: &[InitItem],
        pos: &mut usize,
        at: Loc,
    ) -> ExprId {
        let top = self.ast.types.desugar_top(ty);
        let (elem, count) = match self.ast.types.view(top.ty()) {
            kiln_ast::types::TypeView::Vector { elem, count, .. } => (elem, count as usize),
            _ => return self.recover(ty, &[], at),
        };
        let inits = self.vector_elements(elem, count, items, pos, false);
        self.builder().init_list(ty, &inits, None, None, at, at)
    }

    /// List-initialization of reference `ty` ([dcl.init.list]/3.9-10):
    /// a single element the referee is reference-related to initializes
    /// the reference directly; otherwise a prvalue of the referenced type
    /// is copy-list-initialized and the reference binds to it (a
    /// non-const lvalue reference cannot).
    pub(crate) fn reference_list_init(
        &mut self,
        ty: QualType,
        l: &InitList,
        entity: Option<Loc>,
        style: InitStyle,
    ) -> ExprId {
        let r = self.pointee_sugared(ty).unwrap_or(QualType::ERROR);
        let ur = conv::strip_cv(self, r);
        let cr = self.ast.types.canonical(ur);
        let at = entity.unwrap_or(l.lbrace);
        // A reference to an aggregate takes a designated list (as clang
        // and GCC); otherwise the reference type is named.
        if l.items.iter().any(|i| !i.designator.is_empty())
            && !self.is_aggregate(ur)
            && !self.is_error_type(ur)
        {
            return self.designated_non_aggregate(ty, l, at);
        }
        let lref =
            matches!(self.ast.types.canonical_view(ty), kiln_ast::types::TypeView::LValueRef(_));
        let q = self.ast.types.effective_quals(r);
        // A non-const (or volatile) lvalue reference binds no temporary.
        let no_temp = lref && (!q.is_const() || q.is_volatile());
        if let [InitItem { value: InitValue::Expr(e), designator }] = l.items.as_slice()
            && designator.is_empty()
        {
            let e = *e;
            let ety = self.ety(e);
            let lvalue = self.ast.exprs.get(e).value_category() == ValueCategory::LValue;
            // An overload set (a function template-id, even one resolved
            // early) initializing a reference to function is resolved for
            // the binding first and then binds directly (clang
            // `ResolveOverloadedFunctionForReferenceBinding`).
            // Similar types are reference-related too (CWG2352): `const int
            // *const &r = {p};` binds to the `int *` lvalue `p`.
            if self.expr_is_type_dependent(e)
                || (self.ref_relation(r, ety, self.begin_loc(e)).related && (lvalue || !no_temp))
                || (self.ast.types.is_function(cr)
                    && (self.overload_operand(e).is_some() || self.template_id_arg(e).is_some()))
                || (!no_temp
                    && self.ast.types.is_function(self.address_target(cr).0)
                    && self.overload_operand(e).is_some())
            {
                return self.init_from_expr(ty, e, ConvCtx::Initialization, at);
            }
        }
        if no_temp {
            // clang's `FK_NonConstLValueReferenceBindingToTemporary` with
            // an initializer list argument.
            let msg = self
                .diag(DiagId::sema_lvalue_ref_bind_to_initlist, at)
                .arg(u8::from(q.is_const()))
                .arg(self.ty_arg(r));
            self.emit(msg);
            let flat = Self::list_exprs(l);
            return self.recover(ty, &flat, l.lbrace);
        }
        // The temporary is list-initialized as the reference is
        // ([dcl.init.list]/3.10: copy- or direct-), and a failed
        // constructor call names the reference type.
        self.ctor_diag_ty = Some(ty);
        let ctor_at = if style == InitStyle::CopyList { l.lbrace } else { at };
        let tmp = self.list_construct_at(r, l, style, at, None, ctor_at);
        self.ctor_diag_ty = None;
        let tmp = if let Some(t) = tmp {
            t
        } else {
            // An aggregate temporary with too many elements gets
            // clang's `diagnoseListInit` reference note.
            let agg = self.ast.types.is_array(r) || self.ast.types.as_record(r).is_some();
            let saved = self.ref_temp_note.replace(agg.then_some((r, at)));
            let t = self.init_from_list_at(r, l, entity);
            self.ref_temp_note.set(saved);
            t
        };
        // [class.abstract]/3: the temporary would be an object of an
        // abstract class (clang's `checkAbstractType` when performing a
        // valid sequence, at the initialization's location).
        // Either way nothing is bound, and no lifetime is judged.
        if self.abstract_class(r).is_some()
            && (self.is_err_expr(tmp) || self.require_non_abstract_alloc(at, r))
        {
            let flat = Self::list_exprs(l);
            return self.recover(ty, &flat, l.lbrace);
        }
        // The temporary is bound (clang `shouldBindAsTemporary` of
        // `EK_Temporary`): an aggregate or array of a class with a
        // non-trivial destructor is destroyed with its full-expression.
        let tmp = if self.is_err_expr(tmp) { tmp } else { self.maybe_bind_temporary(tmp) };
        self.init_from_expr(ty, tmp, ConvCtx::Initialization, at)
    }

    /// `E e{v};` for an enumeration `E` with a fixed underlying type `U`
    /// and `v` implicitly convertible to `U` ([dcl.init.list]/3.8): `v`
    /// is converted to `U` (narrowing rejected), then to `E`.
    pub(crate) fn fixed_enum_list_init(&mut self, ty: QualType, l: &InitList) -> Option<ExprId> {
        let [InitItem { value: InitValue::Expr(e), designator }] = l.items.as_slice() else {
            return None;
        };
        let e = *e;
        if !designator.is_empty() {
            return None;
        }
        let t = conv::strip_cv(self, ty);
        let d = self.ast.types.as_enum(t)?;
        let def = self.ast.definition(d).unwrap_or(d);
        let data = self.ast.decls.enumeration(def)?;
        if data.flags & kiln_ast::decl::EnumData::FIXED == 0 {
            return None;
        }
        let u = data.int_type?;
        let from = conv::strip_cv(self, self.ast.exprs.get(e).ty());
        let unscoped_enum = self.ast.types.as_enum(from).is_some_and(|fd| {
            let fd = self.ast.definition(fd).unwrap_or(fd);
            self.ast.first(fd) != self.ast.first(def)
                && self
                    .ast
                    .decls
                    .enumeration(fd)
                    .is_some_and(|x| x.flags & kiln_ast::decl::EnumData::SCOPED == 0)
        });
        if !self.ast.types.is_integral(from) && !unscoped_enum {
            return None;
        }
        self.note_enum_fact_read(t);
        self.check_narrowing(e, u, ty);
        let r = conv::lvalue_to_rvalue(self, e);
        let c = conv::cast_to(self, CastKind::IntegralCast, r, t, None);
        Some(self.builder().init_list(ty, &[c], None, None, l.lbrace, l.rbrace))
    }

    /// Rejects a narrowing conversion of the list element `e` to `to`
    /// ([dcl.init.list]/7, clang's `-Wc++11-narrowing` errors).
    /// `entity` is the initialized type as diagnosed (`to` itself, or
    /// the enumeration for [dcl.init.list]/3.8).
    pub(crate) fn check_narrowing(&mut self, e: ExprId, to: QualType, entity: QualType) {
        self.check_narrowing_impl(e, to, entity);
    }

    /// [`Sema::check_narrowing`] of a constructor argument from a list.
    pub(crate) fn check_list_narrowing(&mut self, e: ExprId, to: QualType) {
        self.check_narrowing_impl(e, to, to);
    }

    fn check_narrowing_impl(&mut self, e: ExprId, to: QualType, entity: QualType) {
        // C has no narrowing rule: a brace initializer converts each value
        // as if by assignment (C23 6.7.11p11, p13; WP-1286).
        if self.is_c() {
            return;
        }
        let from = self.ast.exprs.get(e).ty();
        if self.is_error_type(from) || self.is_error_type(to) {
            return;
        }
        // A reference element bound to a temporary of an arithmetic type
        // (`struct S { const int &r; } s{1.5};`): the temporary's
        // initialization narrows ([dcl.init.list]/3.10, [dcl.init.ref]/5.4;
        // clang's `-Wc++11-narrowing-const-reference`).
        let (to, entity) = match self.ast.types.pointee(to) {
            Some(p) if self.ast.types.is_reference(to) => {
                let lvalue =
                    self.ast.types.canonical_kind(to) == kiln_ast::types::TypeKind::LValueRef;
                let q = self.ast.types.canonical(p).quals();
                let binds_temp = !lvalue
                    || (q.contains(kiln_ast::types::Quals::CONST)
                        && !q.contains(kiln_ast::types::Quals::VOLATILE));
                let tc = self.ast.types.canonical(p).without_quals();
                if !binds_temp || tc == self.ast.types.canonical(from).without_quals() {
                    return;
                }
                (p, entity)
            }
            _ => (to, entity),
        };
        let t = conv::strip_cv(self, to);
        // A vector target narrows only through clang 20+'s integer to
        // `bool` ext vector conversion (a type narrowing, as from a
        // pointer to `bool`); the others are `NotNarrowing`.
        if !self.ast.types.is_arithmetic(t)
            && self.ast.types.as_enum(t).is_none()
            && !self.is_vector_type(t)
        {
            return;
        }
        let Some(scs) = conv::standard_conversion(self, e, to, ConvCtx::Initialization) else {
            return;
        };
        if !self.ast.types.same_unqualified(from, t) {
            self.note_enum_fact_read(from);
        }
        let value = self.try_fold(e);
        if value.is_none() && self.bmi.reforming_spec && self.inst.sfinae.borrow().is_empty() {
            // The imported unit formed this specialization with the value
            // and found that it fits; the body of the constexpr function
            // that gives it is not read yet (spec/modules.md §11.11).
            return;
        }
        let n = conv::narrowing_kind(self, &scs, e, value);
        if let Some(d) = conv::narrowing_diag(self, &n, e, entity) {
            self.emit(d);
        }
    }

    /// "excess elements in ... initializer" at the first excess clause
    /// (clang `IList->getInit(Index)->getBeginLoc()`), unless an error
    /// was already reported for this initializer (clang's `hadError`: a
    /// failed element, or an excess list nested in it;
    /// [`Sema::agg_error_mark`]). Narrowing, an error by default but of
    /// warning class, does not count.
    fn excess(&self, ty: QualType, item: &InitItem) {
        if !self.is_c() {
            self.agg_excess.set(true);
        }
        if self.agg_error_mark.is_some_and(|(m, _)| self.diags.unrecoverable_error_count() > m) {
            return;
        }
        let which = if self.ast.types.is_array(ty) {
            "0"
        } else if self.ast.types.as_record(ty).is_some_and(|r| {
            self.ast
                .decls
                .record(self.ast.definition(r).unwrap_or(r))
                .is_some_and(|x| x.tag == TagKind::Union)
        }) {
            "3"
        } else {
            "4"
        };
        if self.is_c() {
            self.excess_c(item, which);
            return;
        }
        let at = match item.value {
            InitValue::Expr(e) => self.begin_loc(e),
            InitValue::List(_) => item.value.loc(self),
        };
        let msg = self.diag(DiagId::sema_excess_initializers, at).arg(which);
        self.emit(self.ref_temp_noted(msg));
    }

    /// C's "excess elements in ... initializer" (C23 6.7.11p2 is a
    /// constraint, but clang `ext_excess_initializers` only warns, on by
    /// default, an error under `-pedantic-errors`), at the first excess
    /// clause `item` (`which`: "0" array, "1" vector, "2" scalar, "3"
    /// union, "4" struct). The excess clauses were checked as they were
    /// parsed; they are left out of the initialization, so the
    /// initialization does not fail and nothing evaluates them.
    pub(crate) fn excess_c(&self, item: &InitItem, which: &str) {
        let at = match item.value {
            InitValue::Expr(e) => self.begin_loc(e),
            InitValue::List(_) => item.value.loc(self),
        };
        let msg = self.diag(DiagId::sema_excess_initializers_c, at).arg(which);
        self.emit(msg);
    }

    /// Adds the `in initialization of temporary ... created to
    /// list-initialize this reference` note while a reference's
    /// aggregate temporary is list-initialized (once).
    fn ref_temp_noted(&self, d: Diag) -> Diag {
        match self.ref_temp_note.take() {
            Some((t, at)) => {
                let n =
                    self.diag(DiagId::note_reference_temporary_list_init, at).arg(self.ty_arg(t));
                d.with_note(n)
            }
            None => d,
        }
    }

    /// One element of an aggregate: a nested list, a brace-elided
    /// sub-aggregate ([dcl.init.aggr]/16) or an expression. Inside an
    /// instantiation the element's position salts the deduplication
    /// context, so each element of an expanded pack reports.
    fn init_element(
        &mut self,
        ty: QualType,
        items: &[InitItem],
        pos: &mut usize,
        at: Loc,
    ) -> ExprId {
        let r = if self.inst.stack.is_empty() {
            self.init_element_at(ty, items, pos, at)
        } else {
            let saved = self.inst.stack.element_salt;
            let mut h = kiln_source::fx::FxHasher::default();
            std::hash::Hash::hash(&(saved, *pos), &mut h);
            self.inst.stack.element_salt = std::hash::Hasher::finish(&h).max(1);
            let r = self.init_element_at(ty, items, pos, at);
            self.inst.stack.element_salt = saved;
            r
        };
        // [temp.deduct.general]/8: an element whose initialization failed
        // in a SFINAE context (a scoped enumeration no converting
        // constructor of the element's class accepts) fails the whole
        // list, as clang's `hadError` does, though its trapped error is
        // not counted: the list is an error expression, so no expression
        // is built over the recovered element for a partial match's root
        // to hold (WP-5119, as a call argument's). The flag is the list
        // being checked at this instantiation depth: a list an element's
        // instantiation checks has its own (`init_from_list_at`).
        if self.agg_error_mark.is_some_and(|(_, depth)| depth == self.inst.stack.len())
            && self.failed_in_sfinae(r)
        {
            self.agg_excess.set(true);
        }
        r
    }

    fn init_element_at(
        &mut self,
        ty: QualType,
        items: &[InitItem],
        pos: &mut usize,
        at: Loc,
    ) -> ExprId {
        match &items[*pos].value {
            InitValue::List(sub) => {
                // `.m{...}` (no `=`) is located at the designator, as
                // clang; `.m = {...}` and `{...}` at the brace.
                let entity = match items[*pos].designator.first() {
                    Some(Designator::Field(_, d, _)) if !self.preceded_by_equal(sub.lbrace) => {
                        Some(self.period_before(*d))
                    }
                    _ => None,
                };
                *pos += 1;
                // A scalar member's nested list reports too many
                // elements at its `{` (clang's `FK_TooManyInitsForScalar`
                // for the member entity, whose location is the list),
                // unless a `.m{...}` designator located it.
                let scalar = self.is_scalar(ty);
                let at = entity.or(scalar.then_some(sub.lbrace));
                let e = self.init_from_list_at(ty, sub, at);
                if items.len() == 1 && self.binds_class_element(ty, sub) {
                    return self.keep_argument_braces(e, sub);
                }
                e
            }
            InitValue::Expr(e) => {
                let e = *e;
                let mut ety = self.ast.exprs.get(e).ty();
                // C: an `_Atomic` structure initializes the member by its
                // value (clang `CheckSubElementType`'s lvalue conversion).
                if self.is_c()
                    && let Some(v) = self.ast.types.as_atomic(ety)
                    && self.ast.types.as_record(v).is_some()
                {
                    ety = v;
                }
                let elide = if self.ast.types.is_array(ty) {
                    let elem = self.ast.types.element(ty).unwrap_or(QualType::ERROR);
                    self.string_lit_of(e)
                        .is_none_or(|s| self.string_init_compat(elem, s) != StringInit::Ok)
                } else if let Some(r) = self.ast.types.as_record(ty) {
                    // Only an aggregate takes brace elision; a class with
                    // a user constructor is copy-initialized from the
                    // element ([dcl.init.aggr]/16).
                    // An element of another class type initializes the
                    // member when an implicit conversion sequence exists
                    // ([dcl.init.aggr]/4.2, clang `CheckSubElementType`'s
                    // `InitializationSequence` probe): `D{c}` with
                    // `C::operator B()` initializes `D::b` from `c`.
                    self.is_aggregate(ty)
                        && self.ast.types.as_record(ety).is_none_or(|x| {
                            self.ast.first(x) != self.ast.first(r)
                                && !conv::is_derived_from(self, x, r)
                                && {
                                    let collecting = self.push_attempt_collector();
                                    let a = self.arg_info(e);
                                    let opts = crate::overload::IcsOptions::NONE;
                                    let bad = self.try_implicit_conversion(&a, ty, opts).is_bad();
                                    if collecting {
                                        let attempts = self.pop_attempt_collector();
                                        self.propagate_selection_attempts(attempts);
                                    }
                                    bad
                                }
                        })
                        && !self.is_error_type(ety)
                } else if let Some(p) = self.vector_parts(ty) {
                    // A GNU vector is not initialized from a scalar (no
                    // implicit splat), so brace elision is assumed; an
                    // ext vector splats the scalar (clang
                    // `CheckSubElementType`).
                    !p.is_ext()
                        && !self.is_vector_type(ety)
                        && self.ast.types.as_record(ety).is_none()
                        && !self.is_error_type(ety)
                        && !self.expr_is_type_dependent(e)
                } else {
                    false
                };
                if elide && self.is_vector_type(ty) {
                    self.elided_vector_init(ty, items, pos, at)
                } else if elide && self.aggregate_has_no_elements(ty) {
                    // clang `CheckImplicitInitList` with no elements:
                    // the clause is consumed and the element recovers.
                    *pos += 1;
                    let msg = self
                        .diag(DiagId::sema_implicit_empty_initializer, self.begin_loc(e))
                        .range(self.expr_range(e));
                    self.emit(msg);
                    self.recover(ty, &[e], self.begin_loc(e))
                } else if elide {
                    // A designated clause whose designator names the
                    // aggregate itself (`.m = 1`) starts a brace-elided
                    // list without its designator (clang
                    // `CheckSubElementType` with `DirectlyDesignated`,
                    // `ext_designated_init_brace_elision`).
                    let direct = !items[*pos].designator.is_empty();
                    if direct && !self.is_c() {
                        let r = self.expr_range(e);
                        let msg = self
                            .diag(DiagId::sema_designated_init_brace_elision, self.begin_loc(e))
                            .range(r);
                        self.emit_designator_warning(msg);
                    }
                    let sub =
                        Sub { braced: false, entry: None, prior: None, update: false, direct };
                    self.check_aggregate_in(ty, items, pos, sub, at, at)
                } else {
                    *pos += 1;
                    // An implicit element (no location of its own) is
                    // diagnosed at its list's brace.
                    let at = Some(self.begin_loc(e)).filter(|l| l.is_valid()).unwrap_or(at);
                    self.check_narrowing(e, ty, ty);
                    // clang's verifying pass checks the element first
                    // (`CheckSubElementType`, VerifyOnly): a function
                    // template-id is resolved for it too.
                    self.rerun_template_id_resolution(e, ty);
                    let x = self.init_from_expr(ty, e, ConvCtx::Initialization, at);
                    // A class element converted by a conversion function:
                    // the second standard conversion narrows too
                    // ([dcl.init.list]/7, `bool a[1] = {X()}` with
                    // `X::operator void*`), as for a scalar list.
                    if self.ast.types.as_record(ety).is_some() && self.is_scalar(ty) {
                        let inner = self.ignore_paren_imp_casts(x);
                        if inner != x {
                            self.check_narrowing(inner, ty, ty);
                        }
                    }
                    x
                }
            }
        }
    }

    /// Initializes an aggregate of type `ty` from `items[*pos..]`.
    /// `braced` is false under brace elision, where designators end the
    /// sub-aggregate.
    fn check_aggregate(
        &mut self,
        ty: QualType,
        items: &[InitItem],
        pos: &mut usize,
        braced: bool,
        lbrace: Loc,
        rbrace: Loc,
    ) -> ExprId {
        let sub = Sub { braced, entry: None, prior: None, update: false, direct: false };
        self.check_aggregate_in(ty, items, pos, sub, lbrace, rbrace)
    }

    /// [`Sema::check_aggregate`] entering the (sub)aggregate as `sub`
    /// says: a designator path descends into a subobject, where the
    /// following non-designated clauses continue (clang
    /// `CheckDesignatedInitializer`).
    #[allow(clippy::too_many_lines)]
    fn check_aggregate_in(
        &mut self,
        ty: QualType,
        items: &[InitItem],
        pos: &mut usize,
        sub: Sub,
        lbrace: Loc,
        rbrace: Loc,
    ) -> ExprId {
        // No constructor makes the aggregate, and its elements are complete
        // objects ([`Sema::ctor_entity`]).
        self.ctor_entity = None;
        if self.ast.types.is_array(ty) {
            return self.check_array(ty, items, pos, sub, lbrace, rbrace);
        }
        let record = self.ast.types.as_record(ty);
        if let Some(k) = sub.entry
            && record.is_none_or(|_| !self.is_aggregate(ty))
        {
            match (record, items[*pos].designator[k]) {
                // A nested field designator (`.n.x`, the C99 extension)
                // into a member of non-aggregate class type: as `.n =
                // {.x = ...}`, ill-formed by [dcl.init.list]/3.1, the
                // designator underlined. clang accepts it and initializes
                // the class's fields without a constructor
                // (docs/status/deviations.md); GCC has no nested
                // designators.
                (Some(_), Designator::Field(_, l, _)) => {
                    if self.records_written_refs() && !self.inst.stack.is_empty() {
                        self.note_written_spec_designators_failed(&items[*pos].designator[k..]);
                        if let InitValue::List(nested) = &items[*pos].value {
                            self.note_written_spec_init_list_designators_failed(nested);
                        }
                    }
                    let at = self.period_before(l);
                    let end = self.token_end(l).unwrap_or(l);
                    let msg = self
                        .diag(DiagId::sema_designated_init_non_aggregate, at)
                        .arg(self.ty_arg(ty))
                        .range(Span::new(at, end));
                    self.emit(msg);
                }
                (_, d) => {
                    if self.records_written_refs() && !self.inst.stack.is_empty() {
                        self.note_written_spec_designators_failed(&items[*pos].designator[k..]);
                        if let InitValue::List(nested) = &items[*pos].value {
                            self.note_written_spec_init_list_designators_failed(nested);
                        }
                    }
                    self.designator_mismatch(ty, &d);
                }
            }
            *pos += 1;
            return self.recover(ty, &[], lbrace);
        }
        let Some(r) = record else {
            return self.recover(ty, &[], lbrace);
        };
        // clang `CheckStructUnionTypes`: an invalid class (one whose
        // instantiation failed, [temp.inst]/2) is not checked; it is
        // taken to consume one initializer, quietly.
        if self.is_invalid_class(ty) {
            if self.records_written_refs() && !self.inst.stack.is_empty() && *pos < items.len() {
                self.note_written_spec_designators_failed(&items[*pos].designator);
                if let InitValue::List(nested) = &items[*pos].value {
                    self.note_written_spec_init_list_designators_failed(nested);
                }
            }
            *pos = (*pos + 1).min(items.len());
            return self.recover(ty, &[], lbrace);
        }
        let fields = self.init_fields(r);
        let def = self.ast.definition(r).unwrap_or(r);
        let union = self.ast.decls.record(def).is_some_and(|x| x.tag == TagKind::Union);
        // [dcl.init.aggr]/2: the direct bases, in declaration order, then
        // the fields (a union has no bases).
        let bases = self.init_bases(def);
        let nb = bases.len();
        let total = nb + fields.len();
        let mut slots: Vec<Option<ExprId>> = vec![None; total];
        // Whether a slot was initialized by a clause (not a filler).
        let mut explicit = vec![false; total];
        let mut union_field = None;
        if let Some(p) = self.prior_list(sub.prior) {
            let inits: Vec<ExprId> =
                self.ast.lists.iter(self.ast.exprs.init_list_inits(p)).collect();
            let uf = self.ast.exprs.init_list(p).union_field;
            if union {
                if let (Some(f), Some(&e)) = (uf, inits.first())
                    && let Some(i) = fields.iter().position(|&x| x == f)
                {
                    slots[i] = Some(e);
                    explicit[i] = !self.is_filler_expr(e);
                    union_field = Some(f);
                }
            } else if inits.len() == total {
                for (i, &e) in inits.iter().enumerate() {
                    slots[i] = Some(e);
                    explicit[i] = !self.is_filler_expr(e);
                }
            }
        }
        // [dcl.init.aggr]/8: element destructor checks (`init_dtor.rs`);
        // not within a designator path's subobject.
        let dtors = sub.entry.is_none();
        let dtor_end = self.agg_dtor_end(sub.braced, rbrace);
        let mut designated = false;
        if dtors && union && sub.braced && items.is_empty() {
            for &f in &fields {
                let fty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
                if self.check_member_dtor(fty, dtor_end) {
                    return self.recover(ty, &[], lbrace);
                }
            }
        }
        let mut entry = sub.entry;
        let mut direct = sub.direct;
        let mut cur = 0usize;
        while *pos < items.len() {
            let item = &items[*pos];
            let k = match entry.take() {
                _ if std::mem::take(&mut direct) => None,
                Some(k) => Some(k),
                None if item.designator.is_empty() => None,
                None if !sub.braced => break,
                None => Some(0),
            };
            let mut descend = None;
            if let Some(k) = k {
                let (name, dloc) = match item.designator[k] {
                    Designator::Field(n, l, _) => (n, l),
                    ref d @ (Designator::Index(..) | Designator::Range(..)) => {
                        self.designator_mismatch(ty, d);
                        *pos += 1;
                        continue;
                    }
                };
                let Some((idx, direct)) = self.designated_field(&fields, name) else {
                    if self.records_written_refs() && !self.inst.stack.is_empty() {
                        self.note_written_spec_designators_failed(&item.designator[k..]);
                        if let InitValue::List(nested) = &item.value {
                            self.note_written_spec_init_list_designators_failed(nested);
                        }
                    }
                    let msg = self
                        .diag(DiagId::sema_field_designator_unknown, dloc)
                        .arg(self.ast.symbols().as_str(name).to_string())
                        .arg(self.ty_arg(ty));
                    self.emit(msg);
                    *pos += 1;
                    continue;
                };
                if self.records_written_refs() {
                    self.resolve_written_designator(dloc, fields[idx], direct, r);
                }
                // A member of an anonymous struct or union is designated
                // through it (clang's implicit designator for an
                // `IndirectFieldDecl`).
                if !direct {
                    descend = Some(k);
                } else if k + 1 < item.designator.len() {
                    descend = Some(k + 1);
                }
                // [dcl.init.aggr]/3.1: designators in declaration order
                // (clang `ext_designated_init_reordered`, checked for the
                // designators of the list itself; C has no such rule).
                if !self.is_c() && sub.braced && cur > nb && cur - nb - 1 > idx {
                    let prev = fields[cur - nb - 1];
                    let msg = self
                        .diag(DiagId::sema_designated_init_reordered, self.value_begin(item))
                        .range(Span::new(self.item_begin(item), self.value_end(item)))
                        .arg(self.field_arg(fields[idx]))
                        .arg(self.field_arg(prev));
                    let msg = match slots[cur - 1].filter(|_| explicit[cur - 1]) {
                        Some(p) => msg.with_note(
                            self.diag(DiagId::note_previous_field_init, self.begin_loc(p))
                                .arg(self.field_arg(prev)),
                        ),
                        None => msg,
                    };
                    self.emit_designator_warning(msg);
                }
                cur = nb + idx;
            }
            if cur >= total || (union && union_field.is_some() && item.designator.is_empty()) {
                if sub.braced {
                    self.excess(ty, item);
                    *pos = items.len();
                }
                break;
            }
            if union
                && let Some(g) = union_field
                && g != fields[cur]
            {
                // Another member of the union was initialized.
                if let Some(old) = slots.iter().zip(&explicit).find_map(|(s, &x)| s.filter(|_| x)) {
                    let msg = self
                        .diag(DiagId::sema_initializer_union_overrides, self.item_begin(item))
                        .arg("0");
                    let note = self.diag(DiagId::note_init_previous, self.begin_loc(old));
                    self.emit_designator_warning(msg.with_note(note));
                }
                slots = vec![None; total];
                explicit = vec![false; total];
                union_field = None;
            }
            let ety = if cur < nb {
                bases[cur]
            } else {
                self.ast.decls.get(fields[cur - nb]).ty().unwrap_or(QualType::ERROR)
            };
            // §5.8: a flexible array member's initializer (clang
            // `CheckFlexibleArrayInit`).
            if cur >= nb && self.is_flexible_array_type(ety) {
                match self.check_flexible_array_init(fields[cur - nb], item) {
                    None => {
                        *pos = items.len();
                        return self.recover(ty, &[], lbrace);
                    }
                    Some(false) => {
                        *pos += 1;
                        cur += 1;
                        continue;
                    }
                    // Initialized below as an array of unknown bound.
                    Some(true) => {}
                }
            }
            let dtor_at = self.item_begin(item);
            let top_designated = dtors && k.is_some();
            designated |= top_designated;
            if dtors && !top_designated && cur >= nb && self.check_member_dtor(ety, dtor_at) {
                *pos = items.len();
                return self.recover(ty, &[], lbrace);
            }
            let e = if let Some(k2) = descend {
                self.descend(ety, slots[cur], explicit[cur], sub.update, items, pos, k2)
            } else {
                if explicit[cur]
                    && let Some(old) = slots[cur]
                {
                    self.override_warning(item, old);
                }
                match items[*pos].value {
                    InitValue::Expr(x) if cur < nb && self.is_class_or_derived(x, ety) => {
                        *pos += 1;
                        self.init_base_element(ety, x)
                    }
                    InitValue::List(_) if cur < nb => self.with_init_entity(entity::BASE, |s| {
                        s.init_base_list(ety, |s| s.init_element(ety, items, pos, lbrace))
                    }),
                    _ => {
                        let k = if cur < nb { entity::BASE } else { entity::MEMBER };
                        if cur >= nb && self.ast.types.as_record(ety).is_some() {
                            self.ctor_entity = Some((
                                crate::class::InitEntity::Field(fields[cur - nb]),
                                kiln_ast::expr::ConstructionKind::Complete,
                            ));
                        }
                        let e =
                            self.with_init_entity(k, |s| s.init_element(ety, items, pos, lbrace));
                        self.ctor_entity = None;
                        if cur >= nb {
                            let at = self.begin_loc(e);
                            self.check_bit_field_init(fields[cur - nb], e, at);
                        }
                        e
                    }
                }
            };
            slots[cur] = Some(e);
            explicit[cur] = true;
            if union {
                union_field = Some(fields[cur]);
            }
            if ((top_designated && !self.is_err_expr(e)) || (dtors && cur < nb))
                && self.check_member_dtor(ety, dtor_at)
            {
                *pos = items.len();
                return self.recover(ty, &[], lbrace);
            }
            cur += 1;
        }
        let mut inits = Vec::new();
        if sub.update {
            // An updater keeps the base's value wherever no clause
            // re-initializes it (clang's `NoInitExpr`).
            if union {
                if let Some(f) = union_field
                    && let Some(i) = fields.iter().position(|&x| x == f)
                {
                    inits.extend(slots[i]);
                }
            } else {
                for (i, slot) in slots.into_iter().enumerate() {
                    let e = if let Some(e) = slot {
                        e
                    } else {
                        let t = if i < nb {
                            bases[i]
                        } else {
                            self.ast.decls.get(fields[i - nb]).ty().unwrap_or(QualType::ERROR)
                        };
                        self.builder().no_init(t)
                    };
                    inits.push(e);
                }
            }
            return self.builder().init_list(ty, &inits, None, union_field, lbrace, rbrace);
        }
        if union {
            if let Some(f) = union_field {
                let i = fields.iter().position(|&x| x == f).unwrap_or(0);
                inits.extend(slots[i]);
                let next = cur.saturating_sub(nb);
                if self.check_remaining_dtors(&fields, dtors, designated, next, dtor_end) {
                    return self.recover(ty, &inits, lbrace);
                }
            } else if let Some(f) = self.union_default_member(&fields) {
                // [dcl.init.aggr]/5 (C++20): an empty list initializes the
                // variant member with a default member initializer (clang
                // `CheckStructUnionTypes`, then a `CXXDefaultInitExpr`).
                inits.push(self.field_filler(f, rbrace));
                union_field = Some(f);
            } else if let Some(&f) = fields.first() {
                let fty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
                inits.push(self.filler(fty, rbrace));
                union_field = Some(f);
            }
        } else {
            let mut invalid = false;
            for (i, slot) in slots.into_iter().enumerate() {
                let e = match slot {
                    Some(e) => e,
                    None if i < nb => {
                        let b = bases[i];
                        let e = self.init_base_list(b, |s| s.filler(b, rbrace));
                        if dtors && self.check_element_dtor(b, dtor_end) {
                            return self.recover(ty, &[], lbrace);
                        }
                        e
                    }
                    None => {
                        let f = fields[i - nb];
                        invalid |= self.ast.decls.get(f).has(DeclFlags::INVALID);
                        self.field_filler(f, rbrace)
                    }
                };
                inits.push(e);
            }
            if self.check_remaining_dtors(
                &fields,
                dtors,
                designated,
                cur.saturating_sub(nb),
                dtor_end,
            ) {
                return self.recover(ty, &inits, lbrace);
            }
            // A field whose initializer failed makes the list invalid
            // (clang: no `-Wunused-value`, no constant evaluation).
            if invalid {
                return self.recover(ty, &inits, lbrace);
            }
        }
        self.builder().init_list(ty, &inits, None, union_field, lbrace, rbrace)
    }

    #[allow(clippy::too_many_lines)]
    fn check_array(
        &mut self,
        ty: QualType,
        items: &[InitItem],
        pos: &mut usize,
        sub: Sub,
        lbrace: Loc,
        rbrace: Loc,
    ) -> ExprId {
        let elem = self.ast.types.element(ty).unwrap_or(QualType::ERROR);
        let bound = self.ast.types.array_size(ty);
        let mut slots: Vec<Option<ExprId>> = Vec::new();
        let mut explicit: Vec<bool> = Vec::new();
        if let Some(p) = self.prior_list(sub.prior) {
            for e in
                self.ast.lists.iter::<ExprId>(self.ast.exprs.init_list_inits(p)).collect::<Vec<_>>()
            {
                slots.push(Some(e));
                explicit.push(!self.is_filler_expr(e));
            }
        }
        // [dcl.init.aggr]/8: the element destructor, at the list's `}`
        // (`init_dtor.rs`); not within a designator path's subobject.
        if sub.entry.is_none()
            && self.check_element_dtor(elem, self.agg_dtor_end(sub.braced, rbrace))
        {
            *pos = items.len();
            return self.recover(ty, &[], lbrace);
        }
        let mut entry = sub.entry;
        let mut direct = sub.direct;
        let mut cur: u64 = 0;
        while *pos < items.len() {
            let item = &items[*pos];
            let k = match entry.take() {
                _ if std::mem::take(&mut direct) => None,
                Some(k) => Some(k),
                None if item.designator.is_empty() => None,
                None if !sub.braced => break,
                None => Some(0),
            };
            let mut descend = None;
            // The last index a range designator `[cur ... last]` names.
            let mut last = None;
            if let Some(k) = k {
                // The index expression the bound is checked against: the
                // index, or a range's end (clang
                // `CheckDesignatedInitializer`).
                let (first, end) = match item.designator[k] {
                    Designator::Index(ie, _) => (ie, None),
                    Designator::Range(a, b, _, _) => (a, Some(b)),
                    ref d @ Designator::Field(..) => {
                        if self.records_written_refs() && !self.inst.stack.is_empty() {
                            self.note_written_spec_designators_failed(&item.designator[k..]);
                            if let InitValue::List(nested) = &item.value {
                                self.note_written_spec_init_list_designators_failed(nested);
                            }
                        }
                        self.designator_mismatch(ty, d);
                        *pos += 1;
                        continue;
                    }
                };
                if k + 1 < item.designator.len() {
                    descend = Some(k + 1);
                }
                let Some(v) = self.designator_index(first) else {
                    *pos += 1;
                    continue;
                };
                cur = v;
                if let Some(b) = end {
                    let Some(w) = self.designator_index(b) else {
                        *pos += 1;
                        continue;
                    };
                    if w < v {
                        let ellipsis = match item.designator[k] {
                            Designator::Range(_, _, _, e) => e,
                            _ => item.designator[k].loc(),
                        };
                        self.empty_range(first, b, ellipsis, v, w);
                        *pos += 1;
                        continue;
                    }
                    last = Some(w);
                }
                // An index past a known bound is clang's
                // `err_array_designator_too_large`, at the (end) index.
                if let Some(n) = bound
                    && last.unwrap_or(v) >= n
                {
                    let at_e = end.unwrap_or(first);
                    let msg = self
                        .diag(DiagId::sema_array_designator_too_large, self.begin_loc(at_e))
                        .arg(last.unwrap_or(v).to_string())
                        .arg(n.to_string())
                        .range(self.expr_range(at_e));
                    self.emit(msg);
                    *pos += 1;
                    continue;
                }
            }
            if bound.is_some_and(|b| cur >= b) {
                if sub.braced {
                    self.excess(ty, item);
                    *pos = items.len();
                }
                break;
            }
            let i = usize::try_from(cur).unwrap_or(usize::MAX);
            let j = last.map_or(i, |w| usize::try_from(w).unwrap_or(usize::MAX));
            if slots.len() <= j {
                slots.resize(j + 1, None);
                explicit.resize(j + 1, false);
            }
            let start = *pos;
            for x in i..=j {
                // Each element of a range is initialized from the same
                // clause (clang re-checks it per element).
                *pos = start;
                let e = if let Some(k2) = descend {
                    self.descend(elem, slots[x], explicit[x], sub.update, items, pos, k2)
                } else {
                    if explicit[x]
                        && let Some(old) = slots[x]
                    {
                        self.override_warning(item, old);
                    }
                    self.with_init_entity(entity::ELEMENT, |s| {
                        s.init_element(elem, items, pos, lbrace)
                    })
                };
                slots[x] = Some(e);
                explicit[x] = true;
            }
            cur = j as u64 + 1;
        }
        let n = bound.unwrap_or(slots.len() as u64);
        let mut inits = Vec::with_capacity(slots.len());
        // A hole left by array designators also gives the list a filler
        // (clang `FillInEmptyInitializations`).
        let hole = slots.iter().any(Option::is_none);
        // An updater's holes and filler keep the base's value.
        let fill = |s: &mut Self, index: usize| {
            if sub.update {
                return s.builder().no_init(elem);
            }
            s.with_omitted_init(OmittedInit::Element(index, rbrace), |s| s.filler(elem, rbrace))
        };
        for slot in slots {
            let e = match slot {
                Some(e) => e,
                None => fill(self, inits.len()),
            };
            inits.push(e);
        }
        let filler =
            if hole || (inits.len() as u64) < n { Some(fill(self, inits.len())) } else { None };
        let lty = if bound.is_none() {
            let complete = self.ast.types.constant_array(elem, n, None);
            let q = self.ast.types.effective_quals(ty);
            if q.is_empty() { complete } else { self.ast.types.qualify(complete, q) }
        } else {
            ty
        };
        self.builder().init_list(lty, &inits, filler, None, lbrace, rbrace)
    }

    /// The variant member of a union (one of `fields`) that has a
    /// default member initializer, directly or in an anonymous member.
    fn union_default_member(&self, fields: &[DeclId]) -> Option<DeclId> {
        fields.iter().copied().find(|&f| self.field_or_anonymous_has_nsdmi(f))
    }

    /// Whether field `f` has a default member initializer, or is an
    /// anonymous member one of whose members (recursively) has one.
    fn field_or_anonymous_has_nsdmi(&self, f: DeclId) -> bool {
        if self.field_has_nsdmi(f) {
            return true;
        }
        if !self.is_anonymous_member(f) {
            return false;
        }
        let Some(r) = self.ast.decls.get(f).ty().and_then(|t| self.ast.types.as_record(t)) else {
            return false;
        };
        self.init_fields(r).into_iter().any(|g| self.field_or_anonymous_has_nsdmi(g))
    }

    /// "field designator cannot initialize a non-class type" /
    /// "array designator cannot initialize non-array type" for the
    /// designator `d` applied to `ty`.
    fn designator_mismatch(&mut self, ty: QualType, d: &Designator) {
        if self.is_error_type(ty) {
            return;
        }
        let (id, at) = match *d {
            Designator::Field(_, l, _) => {
                (DiagId::sema_field_designator_non_record, self.period_before(l))
            }
            Designator::Index(_, l) | Designator::Range(_, _, l, _) => {
                (DiagId::sema_array_designator_non_array, l)
            }
        };
        let msg = self.diag(id, at).arg(self.ty_arg(ty));
        self.emit(msg);
    }

    /// The field of `fields` the designator `.name` designates: its index
    /// and whether it is the field itself (false: an anonymous struct or
    /// union member containing it).
    fn designated_field(&self, fields: &[DeclId], name: Symbol) -> Option<(usize, bool)> {
        if let Some(i) =
            fields.iter().position(|&f| self.ast.decls.get(f).name().as_ident() == Some(name))
        {
            return Some((i, true));
        }
        fields
            .iter()
            .position(|&f| self.is_anonymous_member(f) && self.anonymous_contains(f, name))
            .map(|i| (i, false))
    }

    /// Whether the designated clauses of `l`, for aggregate `ty`,
    /// initialize a subobject twice: in overload resolution clang
    /// rejects any override (`InOverloadResolution` in
    /// `diagnoseInitOverride`), so `void f(U), f(S); f({.a = 1, .b = 2})`
    /// with a union `U` calls `f(S)` ([over.ics.list]/8,
    /// [dcl.init.aggr]/3.1). Reordering is not a failure there. Only
    /// what the designators name is compared: a field (through anonymous
    /// members), a literal index; any other designator differs from
    /// everything. As in clang, a braced value's own designators are not
    /// checked here.
    pub(crate) fn designators_override(&self, ty: QualType, l: &InitList) -> bool {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Key {
            Field(DeclId),
            Index(u64),
            Unknown,
        }
        // Each clause's path, with each step's union-ness.
        let mut paths: Vec<Vec<(Key, bool)>> = Vec::new();
        for item in l.items.iter().filter(|i| !i.designator.is_empty()) {
            let mut path = Vec::new();
            let mut cur = Some(ty);
            for d in &item.designator {
                let t = cur.take();
                match *d {
                    Designator::Field(name, ..) => {
                        let mut r = t.and_then(|t| self.ast.types.as_record(t));
                        while let Some(rec) = r.take() {
                            let def = self.ast.definition(rec).unwrap_or(rec);
                            let union =
                                self.ast.decls.record(def).is_some_and(|x| x.tag == TagKind::Union);
                            let fields = self.init_fields(def);
                            let Some((i, direct)) = self.designated_field(&fields, name) else {
                                break;
                            };
                            path.push((Key::Field(fields[i]), union));
                            let fty = self.ast.decls.get(fields[i]).ty();
                            if direct {
                                cur = fty;
                            } else {
                                r = fty.and_then(|t| self.ast.types.as_record(t));
                            }
                        }
                        if cur.is_none() {
                            path.push((Key::Unknown, false));
                        }
                    }
                    Designator::Index(e, _) => {
                        let e = self.ignore_paren_imp_casts(e);
                        let v = (self.ast.exprs.get(e).kind() == ExprKind::IntegerLiteral)
                            .then(|| self.ast.exprs.int_value(e))
                            .flatten();
                        path.push((v.map_or(Key::Unknown, Key::Index), false));
                        cur = t.and_then(|t| self.ast.types.element(t));
                    }
                    Designator::Range(..) => path.push((Key::Unknown, false)),
                }
                if path.last().is_some_and(|k| k.0 == Key::Unknown) {
                    break;
                }
            }
            for prev in &paths {
                let mut i = 0;
                let conflict = loop {
                    match (prev.get(i), path.get(i)) {
                        (Some(&(a, union)), Some(&(b, _))) => {
                            if a == Key::Unknown || b == Key::Unknown {
                                break false;
                            }
                            if a != b {
                                // Another member of the same union.
                                break union && matches!((a, b), (Key::Field(_), Key::Field(_)));
                            }
                        }
                        // The same subobject, a later clause naming a
                        // whole object an earlier one initialized part
                        // of, or part of an object an earlier clause
                        // initialized (a braced value too).
                        _ => break true,
                    }
                    i += 1;
                };
                if conflict {
                    return true;
                }
            }
            paths.push(path);
        }
        false
    }

    /// Whether anonymous member `f` has a member `name` (directly or in
    /// a nested anonymous member).
    fn anonymous_contains(&self, f: DeclId, name: Symbol) -> bool {
        let Some(r) = self.ast.decls.get(f).ty().and_then(|t| self.ast.types.as_record(t)) else {
            return false;
        };
        self.init_fields(r).into_iter().any(|g| {
            self.ast.decls.get(g).name().as_ident() == Some(name)
                || (self.is_anonymous_member(g) && self.anonymous_contains(g, name))
        })
    }

    /// A field as a diagnostic argument (an anonymous member by type).
    fn field_arg(&self, f: DeclId) -> String {
        if self.ast.decls.get(f).name().is_empty() {
            // clang names an anonymous member by its type, without `aka`.
            let names = crate::names::sema_names(self);
            let t = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
            let s = kiln_ast::types::print_type(
                &self.ast.types,
                &names,
                t,
                kiln_ast::types::PrintOptions::SUGARED,
            );
            format!("'{s}'")
        } else {
            self.decl_arg(f)
        }
    }

    /// Where the initializer of a clause begins (after its designators).
    fn value_begin(&self, item: &InitItem) -> Loc {
        match &item.value {
            InitValue::List(l) => l.lbrace,
            InitValue::Expr(e) => self.begin_loc(*e),
        }
    }

    /// The end of the last token of a clause's initializer.
    fn value_end(&self, item: &InitItem) -> Loc {
        match &item.value {
            InitValue::List(l) => self.token_end(l.rbrace).unwrap_or(l.rbrace),
            InitValue::Expr(e) => self.expr_range(*e).hi,
        }
    }

    /// A filler a later designator may replace silently.
    fn is_filler_expr(&self, e: ExprId) -> bool {
        matches!(
            self.ast.exprs.get(e).kind(),
            ExprKind::ImplicitValueInitExpr | ExprKind::CXXDefaultInitExpr | ExprKind::NoInitExpr
        )
    }

    /// `prior` if it is an initializer list (a subaggregate to merge into).
    fn prior_list(&self, prior: Option<ExprId>) -> Option<ExprId> {
        prior.filter(|&p| self.ast.exprs.get(p).kind() == ExprKind::InitListExpr)
    }

    /// A designator path descending into the subobject of type `ty`
    /// held by `slot` (clang `getStructuredSubobjectInit`), continuing
    /// at designator `k2` of `items[*pos]`. A subobject initialized by a
    /// list is merged into; one initialized by an expression is kept as
    /// the base of a `DesignatedInitUpdateExpr` whose updater list
    /// re-initializes only what the designators name ([dcl.init.aggr]/4
    /// with C99 designators). `update`: the enclosing list is itself
    /// (part of) an updater.
    #[allow(clippy::too_many_arguments)]
    fn descend(
        &mut self,
        ty: QualType,
        slot: Option<ExprId>,
        explicit: bool,
        update: bool,
        items: &[InitItem],
        pos: &mut usize,
        k2: usize,
    ) -> ExprId {
        let item = &items[*pos];
        let at = self.designator_begin(&item.designator[0]);
        let (prior, base) = match slot {
            Some(old) => match self.ast.exprs.get(old).kind() {
                ExprKind::InitListExpr => (Some(old), None),
                ExprKind::DesignatedInitUpdateExpr => {
                    let [b, u] = self.ast.exprs.designated_init_update(old);
                    self.partial_override(item, k2, b);
                    (Some(u), Some(b))
                }
                _ if explicit => {
                    self.partial_override(item, k2, old);
                    (None, Some(old))
                }
                _ => (None, None),
            },
            None => (None, None),
        };
        // Inside an updater, a designated subobject's untouched parts keep
        // the prior value too (clang `FillInEmptyInitializations` with
        // `FillWithNoInit`); a list merged into keeps how it was filled.
        let update = base.is_some()
            || match prior {
                None => update,
                Some(l) => self.is_update_list(l),
            };
        let s = Sub { braced: false, entry: Some(k2), prior, update, direct: false };
        let e = self.check_aggregate_in(ty, items, pos, s, at, at);
        if self.ast.exprs.get(e).kind() == ExprKind::InitListExpr {
            self.ast.exprs.set_init_list_designated(e);
        }
        match base {
            Some(b) => self.builder().designated_init_update(ty, b, e),
            None => e,
        }
    }

    /// Whether list `l` was filled as (part of) an updater: its holes or
    /// filler are `NoInitExpr` (a list with neither has no holes left).
    fn is_update_list(&self, l: ExprId) -> bool {
        let x = &self.ast.exprs;
        let no_init = |e: ExprId| x.get(e).kind() == ExprKind::NoInitExpr;
        x.init_list(l).array_filler.is_some_and(no_init)
            || self.ast.lists.iter(x.init_list_inits(l)).any(no_init)
    }

    /// "initializer partially overrides prior initialization of this
    /// subobject" at designator `k` of `item`, which descends into the
    /// subobject `old` initialized (clang `diagnoseInitOverride` with
    /// `FullyOverwritten` false). Keeping the old object while changing
    /// part of it is an error when its type has non-trivial destruction.
    fn partial_override(&mut self, item: &InitItem, k: usize, old: ExprId) {
        let at = self.designator_begin(&item.designator[k]);
        let oty = self.ast.exprs.get(old).ty();
        let msg = if self.is_destructed_type(oty) {
            self.diag(DiagId::sema_initializer_overrides_destructed, at).arg(self.ty_arg(oty))
        } else {
            self.diag(DiagId::sema_initializer_overrides, at).arg("0")
        };
        let msg = msg.range(Span::new(at, self.value_end(item)));
        let note =
            self.diag(DiagId::note_init_previous, self.begin_loc(old)).range(self.expr_range(old));
        self.emit_designator_warning(msg.with_note(note));
    }

    /// clang `QualType::isDestructedType` for a class: a class, or an
    /// array of them, with a non-trivial destructor.
    pub(crate) fn is_destructed_type(&self, ty: QualType) -> bool {
        let mut t = ty;
        while let Some(e) = self.ast.types.element(t) {
            t = e;
        }
        self.ast
            .types
            .as_record(t)
            .and_then(|r| self.ast.definition(r))
            .is_some_and(|def| !self.defn_bits(def).contains(DefinitionBits::TRIVIAL_DTOR))
    }

    /// "initializer overrides prior initialization of this subobject"
    /// ([dcl.init.aggr]/3.1 forbids it; clang `ext_initializer_overrides`).
    fn override_warning(&mut self, item: &InitItem, old: ExprId) {
        let at = self.value_begin(item);
        let msg = self
            .diag(DiagId::sema_initializer_overrides, at)
            .arg("1")
            .range(Span::new(at, self.value_end(item)));
        // clang `note_previous_initializer`: the side effects of the
        // overridden initializer are dropped.
        let id = if self.has_possible_side_effects(old) {
            DiagId::note_init_previous_side_effects
        } else {
            DiagId::note_init_previous
        };
        let note = self.diag(id, self.begin_loc(old)).range(self.expr_range(old));
        self.emit_designator_warning(msg.with_note(note));
    }

    /// Emits a reorder or override diagnostic of a designated list,
    /// keeping a copy when the list is checked in a template definition
    /// (`designator_rewarn`): clang re-checks the list at each
    /// instantiation and so issues these again, but not the
    /// `-Wc99-designator` ones, which the parser issues.
    fn emit_designator_warning(&mut self, d: Diag) {
        if let Some(p) = self.designator_pending.as_mut() {
            p.push(d.clone());
        }
        // A list rebuilt by an instantiation warns again there, as the
        // definition's check did (no deduplication against it).
        let d = if self.inst.stack.is_empty() { d } else { d.allow_duplicate() };
        self.emit(d);
    }

    /// Issues again, at an instantiation sharing the non-dependent `e`,
    /// the designator warnings of the lists in it that were checked in
    /// the template definition (clang's rebuilt lists).
    pub(crate) fn reissue_designator_warnings(&mut self, e: ExprId) {
        if self.designator_rewarn.is_empty() || self.in_template() {
            return;
        }
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            let kind = self.ast.exprs.get(x).kind();
            if kind == ExprKind::LambdaExpr {
                continue;
            }
            if kind == ExprKind::InitListExpr
                && let Some(ds) = self.designator_rewarn.get(&x)
            {
                for d in ds.clone() {
                    self.emit(d.allow_duplicate());
                }
            }
            let kids = self.ast.exprs.children(x, &self.ast.lists);
            stack.extend(kids.into_iter().rev());
        }
    }
}

/// How [`Sema::check_aggregate_in`] enters a (sub)aggregate.
#[derive(Clone, Copy)]
struct Sub {
    /// Whether the subaggregate has its own braces; under brace elision
    /// or a designator path a designated clause ends it.
    braced: bool,
    /// The designator of the current clause that applies within this
    /// subaggregate (a designator path entering it).
    entry: Option<usize>,
    /// The subaggregate's initializer so far, when a designator path
    /// re-enters it: its elements are kept.
    prior: Option<ExprId>,
    /// The list is the updater of a `DesignatedInitUpdateExpr`: what no
    /// clause initializes is a `NoInitExpr`, not a filler.
    update: bool,
    /// The first clause's designator named this subaggregate itself
    /// (`.m = 1` under brace elision): the clause is not designated
    /// within it.
    direct: bool,
}

/// An element initialized without an initializer, for clang's
/// `note_in_omitted_aggregate_initializer` ([`Sema::with_omitted_init`]).
#[derive(Clone, Copy, Debug)]
pub(crate) enum OmittedInit {
    /// Array element `.0` of the list closed at `.1`.
    Element(usize, Loc),
    /// A field with no initializer and no default member initializer.
    Field(DeclId),
    /// The trailing elements of a runtime-sized array new (list end).
    Trailing(Loc),
}
