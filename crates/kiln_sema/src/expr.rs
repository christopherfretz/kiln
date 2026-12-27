//! Expressions ([expr], spec/sema.md §5): names, literals, operators,
//! calls, member access, `sizeof`/`alignof`, casts, and the end of a
//! full-expression (the odr-use pass, [basic.def.odr]).
//!
//! Each `act_on_*` builds the typed node clang builds, with the implicit
//! conversions of [`crate::conv`] spelled out as `ImplicitCastExpr`s.

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::consts::{IntBits, Scalar};
use kiln_ast::decl::{DeclFlags, DeclKind, InitStyle};
use kiln_ast::expr::{
    BinaryOp, CastKind, CharKind, ExprFlags, ExprKind, NonOdrUse, ObjectKind, Radix, StringKind,
    TraitKind, UnaryOp, ValueCategory,
};
use kiln_ast::ids::RawId;
use kiln_ast::lambda::CaptureKind;
use kiln_ast::names::DeclName;
use kiln_ast::strings::StringEncoding;
use kiln_ast::types::{BuiltinType, TypeView};
use kiln_ast::{Ast, AttrId, ConstValueId, DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_lex::Encoding;
use kiln_lex::literal::{CharLiteral, CodeUnits, FloatLiteral, IntegerLiteral, StringLiteral};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::constfold::int_info;
use crate::conv::{self, ArithConvKind, ConvCtx, ConvError};
use crate::init::InitList;
use crate::literal;
use crate::lookup::{Found, LookupKind, WalkProvenance};
use crate::overload::oper::{OperForm, OperResult};
use crate::type_diff::DiffArgs as _;
use crate::vector_ops::VecParts;

mod c_ops;
mod ref_cast;

/// The spelling of an explicit type conversion ([expr.cast],
/// [expr.type.conv], [expr.static.cast], ...): selects the node kind and
/// the conversions tried.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CastStyle {
    /// `const_cast<T>(e)`.
    Const,
    /// `static_cast<T>(e)`.
    Static,
    /// `reinterpret_cast<T>(e)`.
    Reinterpret,
    /// `dynamic_cast<T>(e)` (not supported in M2).
    Dynamic,
    /// `(T)e`.
    CStyle,
    /// `T(e)`.
    Functional,
}

impl CastStyle {
    /// clang's `%select` index in the bad-cast diagnostics.
    fn select(self) -> &'static str {
        match self {
            CastStyle::Const => "0",
            CastStyle::Static => "1",
            CastStyle::Reinterpret => "2",
            CastStyle::Dynamic => "3",
            CastStyle::CStyle => "4",
            CastStyle::Functional => "5",
        }
    }

    pub(crate) fn kind(self) -> ExprKind {
        match self {
            CastStyle::Const => ExprKind::CXXConstCastExpr,
            CastStyle::Static => ExprKind::CXXStaticCastExpr,
            CastStyle::Reinterpret => ExprKind::CXXReinterpretCastExpr,
            CastStyle::Dynamic => ExprKind::CXXDynamicCastExpr,
            CastStyle::CStyle => ExprKind::CStyleCastExpr,
            CastStyle::Functional => ExprKind::CXXFunctionalCastExpr,
        }
    }

    /// Whether the `static_cast` rules apply ([expr.cast]/4).
    fn allows_static(self) -> bool {
        matches!(self, CastStyle::Static | CastStyle::CStyle | CastStyle::Functional)
    }

    /// Whether the `reinterpret_cast` rules apply.
    fn allows_reinterpret(self) -> bool {
        matches!(self, CastStyle::Reinterpret | CastStyle::CStyle | CastStyle::Functional)
    }

    /// Whether qualifiers may be cast away.
    fn allows_const(self) -> bool {
        matches!(self, CastStyle::Const | CastStyle::CStyle | CastStyle::Functional)
    }

    /// Whether a conversion between a derived class and its base is
    /// valid even if the base is inaccessible ([expr.cast]/4).
    fn ignores_base_access(self) -> bool {
        matches!(self, CastStyle::CStyle | CastStyle::Functional)
    }
}

impl Sema<'_, '_> {
    // -- small helpers ---------------------------------------------------------

    pub(crate) fn ety(&self, e: ExprId) -> QualType {
        self.ast.exprs.get(e).ty()
    }

    pub(crate) fn eloc(&self, e: ExprId) -> Loc {
        self.ast.exprs.get(e).loc()
    }

    pub(crate) fn is_err_expr(&self, e: ExprId) -> bool {
        let n = self.ast.exprs.get(e);
        n.kind() == ExprKind::RecoveryExpr || self.is_error_type(n.ty())
    }

    /// Whether `x`, the result of a copy-initialization, failed in a
    /// SFINAE context ([temp.deduct.general]/8): an error expression built
    /// while the innermost trap is a SFINAE context, so the enclosing
    /// expression fails the substitution in the immediate context instead
    /// of being built over the recovery (WP-5119).
    pub(crate) fn failed_in_sfinae(&self, x: ExprId) -> bool {
        self.is_err_expr(x) && self.trap_now() == Some(crate::subst_failed::Trap::Sfinae)
    }

    fn is_bitfield(&self, e: ExprId) -> bool {
        self.ast.exprs.get(e).object_kind() == ObjectKind::BitField
    }

    /// The type a pointer or reference type points to, keeping sugar
    /// (clang's `getPointeeType` on the written type).
    pub(crate) fn pointee_sugared(&self, q: QualType) -> Option<QualType> {
        let mut cur = q;
        for _ in 0..256 {
            match self.ast.types.view(cur.ty()) {
                TypeView::Pointer(p) | TypeView::LValueRef(p) | TypeView::RValueRef(p) => {
                    return Some(p);
                }
                _ => {
                    let next = self.ast.types.desugar_once(cur);
                    if next == cur {
                        break;
                    }
                    cur = next;
                }
            }
        }
        self.ast.types.pointee(q)
    }

    /// The type of a name or member of declared type `t`: references
    /// designate their referent ([expr.type]/1).
    pub(crate) fn non_reference(&self, t: QualType) -> QualType {
        if self.ast.types.is_reference(t) {
            self.pointee_sugared(t).unwrap_or(QualType::ERROR)
        } else {
            t
        }
    }

    /// The type of `e` as an operand reads it: `T` for an `_Atomic(T)`
    /// (clang `DefaultLvalueConversion`).
    pub(crate) fn value_ty(&self, e: ExprId) -> QualType {
        let t = self.ety(e);
        self.ast.types.as_atomic(t).unwrap_or(t)
    }

    pub(crate) fn is_integral_or_enum(&self, t: QualType) -> bool {
        self.ast.types.is_integral(t) || self.ast.types.as_enum(t).is_some()
    }

    /// An integral or unscoped enumeration type that is complete: the
    /// index of a subscript or of pointer arithmetic (clang's
    /// `isIntegralOrUnscopedEnumerationType`; [`Sema::is_open_enum_instance`]).
    pub(crate) fn is_index_operand(&self, t: QualType) -> bool {
        conv::is_integral_or_unscoped_enum(self, t) && !self.is_open_enum_instance(t)
    }

    /// A scalar type ([basic.types.general]/9): arithmetic, enumeration,
    /// pointer, pointer-to-member, `std::nullptr_t` and `std::meta::info`
    /// (P2996 [basic.fundamental]), plus GNU complex (clang `isScalarType`).
    pub(crate) fn is_scalar(&self, t: QualType) -> bool {
        self.ast.types.is_arithmetic(t)
            || self.is_meta_info(t)
            || self.ast.types.as_complex(t).is_some()
            || self.ast.types.as_enum(t).is_some()
            || self.ast.types.is_pointer(t)
            || self.is_member_pointer(t)
            || self.is_nullptr_type(t)
    }

    /// An arithmetic, unscoped enumeration or GNU complex type: the
    /// operand types of the arithmetic operators (clang's
    /// `isArithmeticType`, which includes complex types).
    pub(crate) fn is_arith_operand(&self, t: QualType) -> bool {
        self.ast.types.is_arithmetic(t)
            || conv::is_unscoped_enum(self, t)
            || self.ast.types.as_complex(t).is_some()
    }

    pub(crate) fn is_nullptr_type(&self, t: QualType) -> bool {
        self.ast.types.builtin(t) == Some(BuiltinType::NullPtr)
    }

    /// `size_t` ([support.types.layout]): the type of `sizeof`/`alignof`
    /// and of the allocation functions' size parameter. Under
    /// `-fclang-compat=22` it carries clang 22's `__size_t` sugar
    /// (`'__size_t':'unsigned long'` in the AST dump, `'__size_t' (aka
    /// 'unsigned long')` in diagnostics); the canonical type is the
    /// target's.
    pub(crate) fn size_type(&self) -> QualType {
        if self.clang_compat >= 22 {
            self.size_t_sugar
        } else {
            QualType::unqual(self.target.size_t)
        }
    }

    /// The signed integer type corresponding to `size_t`: the type of a
    /// `z` literal ([lex.icon] table 8), `'__signed_size_t':'long'` under
    /// `-fclang-compat=22` (see [`Sema::size_type`]).
    pub(crate) fn signed_size_type(&self) -> QualType {
        if self.clang_compat >= 22 {
            self.signed_size_t_sugar
        } else {
            self.ast.types.canonical(self.signed_size_t_sugar)
        }
    }

    /// `ptrdiff_t` ([expr.add]/5): the type of a pointer difference,
    /// `'__ptrdiff_t':'long'` under `-fclang-compat=22` (see
    /// [`Sema::size_type`]).
    pub(crate) fn ptrdiff_type(&self) -> QualType {
        if self.clang_compat >= 22 {
            self.ptrdiff_t_sugar
        } else {
            QualType::unqual(self.target.ptrdiff_t)
        }
    }

    /// A `RecoveryExpr` of type `ty` over `kids`.
    pub(crate) fn recover(&mut self, ty: QualType, kids: &[ExprId], loc: Loc) -> ExprId {
        // clang `CreateRecoveryExpr`: a reference type is the referenced
        // type, an lvalue (`T&`, a function) or an xvalue (`T&&`).
        if ty != QualType::ERROR && self.ast.types.is_reference(ty) {
            let lref = matches!(self.ast.types.canonical_view(ty), TypeView::LValueRef(_));
            let r = self.non_reference(ty);
            let vk = if lref || self.ast.types.is_function(r) {
                ValueCategory::LValue
            } else {
                ValueCategory::XValue
            };
            let e = self.builder().recovery(Some(r), vk, kids, loc);
            self.note_spec_recovery(e);
            return e;
        }
        let e = self.builder().recovery(Some(ty), ValueCategory::PRValue, kids, loc);
        self.note_spec_recovery(e);
        e
    }

    /// Records that a failed call is one clang recovers with a
    /// `RecoveryExpr` (`FinishOverloadedCallExpr`,
    /// `BuildCallToMemberFunction`): never under SFINAE, where clang
    /// builds none (spec/sema.md §1.2).
    /// `ty`: the recovery's type, `None` when it is type-dependent.
    pub(crate) fn note_call_recovery(&mut self, ty: Option<QualType>) {
        if !self.inst.stack.is_sfinae() {
            self.call_recovery = Some((self.inst.stack.len(), ty));
        }
    }

    /// A `RecoveryExpr` of error type over `kids`.
    pub(crate) fn recover_err(&mut self, kids: &[ExprId], loc: Loc) -> ExprId {
        self.recover(QualType::ERROR, kids, loc)
    }

    /// An erroneous expression at `loc` over `kids` (a `RecoveryExpr` of
    /// the error type), for the parser's recovery after a syntax error
    /// that was already reported.
    pub fn act_on_error_expr(&mut self, kids: &[ExprId], loc: Loc) -> ExprId {
        self.recover_err(kids, loc)
    }

    /// True if `e` is erroneous (a `RecoveryExpr` or of the error type).
    pub fn is_error_expr(&self, e: ExprId) -> bool {
        self.is_err_expr(e)
    }

    /// Whether `e`, an attribute argument, is invalid in clang's sense
    /// (its `ExprResult` an `ExprError`, so clang drops the attribute,
    /// WP-1880): erroneous in itself, as opposed to a `RecoveryExpr` over
    /// error-free operands (a failed call, a missing member), which clang
    /// keeps.
    pub fn is_invalid_attr_arg(&self, e: ExprId) -> bool {
        self.ast.exprs.is_erroneous_operand(e, &self.ast.lists)
    }

    /// clang's `Expr::containsErrors`: `e` or an expression under it is
    /// erroneous (a `RecoveryExpr` or of the error type). The walk is
    /// bounded: it serves parser recovery only (WP-391).
    pub fn contains_errors(&self, e: ExprId) -> bool {
        let mut stack = vec![e];
        let mut budget = 1usize << 16;
        while let Some(x) = stack.pop() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            if self.is_err_expr(x) {
                return true;
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        false
    }

    /// True if an integer type `t` is narrower than `int`: arithmetic on
    /// it is done in `int` and cannot overflow (clang's
    /// `UnaryOperator::canOverflow` rule).
    fn narrower_than_int(&self, t: QualType) -> bool {
        // A `_BitInt` is never promoted, so its arithmetic can overflow
        // at any width (clang: `nsw` on `-`/`++` of `_BitInt(7)`).
        if !self.is_integral_or_enum(t)
            || matches!(self.ast.types.canonical_view(t), TypeView::BitInt { .. })
        {
            return false;
        }
        let int_w = conv::int_width(self, QualType::INT).unwrap_or(32);
        conv::int_width(self, t).is_some_and(|w| w < int_w)
    }

    // -- constants ---------------------------------------------------------------

    /// Emits a conversion error at `loc`.
    pub(crate) fn emit_conv_error(&self, err: ConvError, loc: Loc) {
        let loc = err.at.unwrap_or(loc);
        let d = err.args.into_iter().fold(self.diag(err.id, loc), Diag::arg);
        self.emit(err.notes.into_iter().fold(d, Diag::with_note));
    }

    /// Interns the integer (or `bool`) constant `v` of type `ty`.
    ///
    /// # Panics
    /// If the constant store is exhausted.
    /// [`Self::int_const`] for a non-negative value read as `u128`: zero
    /// above bit 127 in a type wider than 128 bits (a `_BitInt(129)`
    /// literal), where `int_const` would sign-extend.
    pub(crate) fn uint_const(&mut self, ty: QualType, v: u128) -> ConstValueId {
        let t = conv::strip_cv(self, ty);
        if let Some((w, signed)) = int_info(&self.ast, t)
            && w > 128
        {
            let mut words = vec![0u64; IntBits::words_for(w)];
            #[allow(clippy::cast_possible_truncation, reason = "the low and high words")]
            {
                words[0] = v as u64;
                words[1] = (v >> 64) as u64;
            }
            if let Some(bits) = IntBits::from_words(w, &words) {
                let scalar = Scalar::Int { ty: t, signed, bits };
                return self.ast.consts.push_scalar(scalar).expect("integer constants intern");
            }
        }
        #[allow(clippy::cast_possible_wrap, reason = "bit pattern")]
        self.int_const(ty, v as i128)
    }

    pub(crate) fn int_const(&mut self, ty: QualType, v: i128) -> ConstValueId {
        let t = conv::strip_cv(self, ty);
        let scalar = if self.ast.types.builtin(t) == Some(BuiltinType::Bool) {
            Scalar::Bool { ty: t, value: v != 0 }
        } else {
            let (w, signed) = int_info(&self.ast, t).unwrap_or((64, true));
            if w > 128 {
                // A wide `_BitInt`: `v` extended over its words.
                let n = IntBits::words_for(w);
                let fill = if v < 0 { u64::MAX } else { 0 };
                let mut words: Vec<u64> = (0..n)
                    .map(|i| match i {
                        0 => v as u64,
                        1 => (v >> 64) as u64,
                        _ => fill,
                    })
                    .collect();
                if w % 64 != 0 {
                    words[n - 1] &= (1u64 << (w % 64)) - 1;
                }
                if let Some(bits) = IntBits::from_words(w, &words) {
                    let scalar = Scalar::Int { ty: t, signed, bits };
                    return self.ast.consts.push_scalar(scalar).expect("integer constants intern");
                }
            }
            Scalar::Int { ty: t, signed, bits: IntBits::from_i128(w.clamp(1, 128), v) }
        };
        self.ast.consts.push_scalar(scalar).expect("integer constants intern")
    }

    /// clang's `UsefulToPrintExpr` negated: literals (and simple
    /// operators over them) are not worth an "evaluates to" note.
    pub(crate) fn is_literal_expr(ast: &Ast, e: ExprId) -> bool {
        let mut e = e;
        for _ in 0..256 {
            let n = ast.exprs.get(e);
            match n.kind() {
                ExprKind::ParenExpr | ExprKind::ImplicitCastExpr | ExprKind::ConstantExpr => {
                    e = ast.exprs.operand(e);
                }
                ExprKind::SubstNonTypeTemplateParmExpr => e = ast.exprs.subst_replacement(e),
                // clang `IgnoreParens` looks through a resolved selection.
                ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr => {
                    match ast.exprs.selected_operand(e) {
                        Some(s) => e = s,
                        None => return false,
                    }
                }
                ExprKind::IntegerLiteral
                | ExprKind::FloatingLiteral
                | ExprKind::CharacterLiteral
                | ExprKind::CXXBoolLiteralExpr
                | ExprKind::CXXNullPtrLiteralExpr
                | ExprKind::GNUNullExpr
                | ExprKind::StringLiteral => return true,
                ExprKind::UnaryOperator => e = ast.exprs.operand(e),
                ExprKind::BinaryOperator => {
                    use BinaryOp as B;
                    return !matches!(
                        ast.exprs.binary_op(e),
                        B::Shl
                            | B::Shr
                            | B::Add
                            | B::Sub
                            | B::Mul
                            | B::Div
                            | B::Rem
                            | B::And
                            | B::Or
                            | B::Xor
                    );
                }
                _ => return false,
            }
        }
        false
    }

    pub(crate) fn ignore_paren_imp_casts(&self, e: ExprId) -> ExprId {
        let mut e = e;
        for _ in 0..256 {
            match self.ast.exprs.get(e).kind() {
                ExprKind::ParenExpr | ExprKind::ImplicitCastExpr | ExprKind::ConstantExpr => {
                    e = self.ast.exprs.operand(e);
                }
                // GNU `__extension__` (clang `IgnoreParensSingleStep`).
                ExprKind::UnaryOperator if self.ast.exprs.unary_op(e) == UnaryOp::Extension => {
                    e = self.ast.exprs.operand(e);
                }
                ExprKind::SubstNonTypeTemplateParmExpr => e = self.ast.exprs.subst_replacement(e),
                _ => break,
            }
        }
        e
    }

    /// As [`Self::ignore_paren_imp_casts`], also through an
    /// `ExprWithCleanups` (clang's `IgnoreParenImpCasts` steps through
    /// every `FullExpr`): a condition that materializes a temporary, as
    /// `__builtin_bit_cast` does, is still a comparison.
    pub(crate) fn ignore_paren_full_imp_casts(&self, e: ExprId) -> ExprId {
        let mut e = e;
        for _ in 0..256 {
            let x = self.ignore_paren_imp_casts(e);
            if self.ast.exprs.get(x).kind() != ExprKind::ExprWithCleanups {
                return x;
            }
            e = self.ast.exprs.operand(x);
        }
        e
    }

    pub(crate) fn ignore_parens(&self, e: ExprId) -> ExprId {
        let mut e = e;
        for _ in 0..256 {
            // clang `IgnoreParensSingleStep` also looks through a
            // `__builtin_choose_expr` or `_Generic` to its chosen operand
            // and through GNU `__extension__`.
            match self.ast.exprs.get(e).kind() {
                ExprKind::ParenExpr => e = self.ast.exprs.operand(e),
                ExprKind::UnaryOperator if self.ast.exprs.unary_op(e) == UnaryOp::Extension => {
                    e = self.ast.exprs.operand(e);
                }
                ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr => {
                    match self.ast.exprs.selected_operand(e) {
                        Some(c) => e = c,
                        None => break,
                    }
                }
                _ => break,
            }
        }
        e
    }

    /// The operator and operands of a failed `static_assert` condition
    /// worth explaining (clang's `DiagnoseStaticAssertDetails`).
    /// clang `getTypeSizeInChars(q).isZero()` for an object type `q` of
    /// a pointer subtraction: an array with a zero or runtime bound
    /// (`int[0]`, `int[n]`, `int[2][n]`: a variable length array has no
    /// static size), or a complete type of size zero (a C empty struct).
    fn zero_size_pointee(&self, q: QualType) -> bool {
        let t = &self.ast.types;
        let mut c = t.canonical(q);
        for _ in 0..256 {
            match t.view(c.ty()) {
                TypeView::VariableArray { .. } => return true,
                TypeView::ConstantArray(a) if a.size == 0 => return true,
                TypeView::ConstantArray(a) => c = t.canonical(a.elem),
                TypeView::QualifiedArray { base, .. } => {
                    c = t.canonical(QualType::unqual(base));
                }
                _ => break,
            }
        }
        if t.is_void(c) || t.is_function(c) {
            return false;
        }
        self.query_type_size_align_ref(q).is_some_and(|(s, _)| s == 0)
    }

    pub(crate) fn comparison_parts(&self, e: ExprId) -> Option<(&'static str, ExprId, ExprId)> {
        let e = self.ignore_paren_full_imp_casts(e);
        if self.ast.exprs.get(e).kind() != ExprKind::BinaryOperator {
            return None;
        }
        let op = self.ast.exprs.binary_op(e);
        if matches!(op, BinaryOp::LOr | BinaryOp::LAnd | BinaryOp::Comma) || op.is_assignment() {
            return None;
        }
        let [l, r] = self.ast.exprs.operands(e);
        let (l, r) = (self.ignore_paren_imp_casts(l), self.ignore_paren_imp_casts(r));
        let is_bool = |x: ExprId| self.ast.types.builtin(self.ety(x)) == Some(BuiltinType::Bool);
        let is_bool_lit = |x: ExprId| self.ast.exprs.get(x).kind() == ExprKind::CXXBoolLiteralExpr;
        if (is_bool_lit(l) && is_bool(r)) || (is_bool_lit(r) && is_bool(l)) {
            return None;
        }
        Some((op.spelling(), l, r))
    }

    /// The location of the first token of `e` (clang's `getBeginLoc`;
    /// [`kiln_ast::Ast::begin_loc`]).
    pub(crate) fn begin_loc(&self, e: ExprId) -> Loc {
        // The last answers, while no expression has been given its own
        // begin since ([`Sema::begin_memo`]).
        let stamp = self.ast.templates.expr_begin.len();
        let mut memo = self.begin_memo.get();
        if memo.stamp != stamp {
            memo = BeginMemo { stamp, ..BeginMemo::default() };
        }
        let loc = self.ast.begin_loc_known(e, &memo.known[..memo.len]);
        if !memo.known[..memo.len].iter().any(|k| k.0 == e) {
            memo.known[memo.next] = (e, loc);
            memo.next = (memo.next + 1) % BEGIN_MEMO;
            memo.len = (memo.len + 1).min(BEGIN_MEMO);
        }
        self.begin_memo.set(memo);
        loc
    }

    /// The source range of `e` (clang `getSourceRange`) for a diagnostic:
    /// from its first token to the end of its last (to the last token's
    /// start when `token_end` cannot measure it).
    pub(crate) fn expr_range(&self, e: ExprId) -> kiln_source::Span {
        let end = self.expr_end_loc(e);
        kiln_source::Span::new(self.begin_loc(e), self.token_end(end).unwrap_or(end))
    }

    /// The location of the last token of `e` (clang's `getEndLoc`; see
    /// [`kiln_ast::Ast::end_loc`]).
    pub(crate) fn expr_end_loc(&self, e: ExprId) -> Loc {
        // A compound literal ends at its `}` (clang
        // `CompoundLiteralExpr::getEndLoc`). Kept to diagnostics here:
        // `Ast::end_loc` also feeds coverage regions. A class literal has
        // its `}` recorded: its initializer can be the element alone
        // (`(C){C(2)}`, `(C){conv}`). An array literal with elements to
        // destroy is under its `CXXBindTemporaryExpr`.
        let lit = match self.ast.exprs.get(e).kind() {
            ExprKind::CXXBindTemporaryExpr => self.ast.exprs.operand(e),
            _ => e,
        };
        if self.ast.exprs.get(lit).kind() == ExprKind::CompoundLiteralExpr {
            return self
                .ast
                .exprs
                .end_loc(lit)
                .unwrap_or_else(|| self.ast.end_loc(self.ast.exprs.compound_literal_init(lit)));
        }
        self.ast.end_loc(e)
    }

    /// Records `r`, the `>` closing the template-id `e` names (clang's
    /// `RAngleLoc`, where a template-id's `getEndLoc` is), unless `e`
    /// already ends at a stored token.
    pub fn set_template_id_end(&mut self, e: ExprId, r: Loc) {
        if r != Loc::INVALID && self.ast.exprs.end_loc(e).is_none() {
            let _ = self.ast.exprs.cold.end_loc.insert(e, r);
        }
    }

    /// Records the written extent of the name `e` an id-expression or a
    /// member designator formed (spec/ast.md §21, WP-2350, WP-2351):
    /// `last`, its last token, when that is not its own location (an
    /// operator- or conversion-function-id, a template-id, a destroyed
    /// type), and `begin`, where an id-expression's qualifier begins,
    /// for a member access through an implicit `this` (`B::f` in a
    /// member function). Nothing is recorded for a one-token name.
    pub fn keep_name_extent(&mut self, e: ExprId, begin: Option<Loc>, last: Loc) {
        let n = *self.ast.exprs.get(e);
        match n.kind() {
            ExprKind::DeclRefExpr
            | ExprKind::UnresolvedLookupExpr
            | ExprKind::DependentScopeDeclRefExpr => {}
            ExprKind::MemberExpr | ExprKind::CXXDependentScopeMemberExpr => {
                // An id-expression naming a member has an implicit object.
                if let Some(b) = begin
                    && b != n.loc()
                    && b.is_valid()
                    && self.ast.templates.expr_begin.get(e).is_none()
                {
                    let _ = self.ast.templates.expr_begin.insert(e, b);
                }
            }
            // `p->~T`, `x.~decltype(x)`: its destroyed type's last token,
            // which may be its own location.
            ExprKind::CXXPseudoDestructorExpr => {
                self.set_template_id_end(e, last);
                return;
            }
            _ => return,
        }
        if last != n.loc() {
            self.set_template_id_end(e, last);
        }
    }

    // -- full-expressions --------------------------------------------------------

    /// The end of a full-expression ([intro.execution]/5): resolves the
    /// potential odr-uses it contains ([basic.def.odr]/5, spec/sema.md
    /// §5.2). A variable usable in constant expressions whose name is the
    /// operand of an lvalue-to-rvalue conversion is not odr-used
    /// (`non_odr_use_constant`); every other named variable is `used`.
    pub fn act_on_full_expr(&mut self, e: ExprId) -> ExprId {
        self.finish_expression(e, true)
    }

    fn finish_expression(&mut self, e: ExprId, check_pack: bool) -> ExprId {
        let cc = match self.ast.exprs.get(e).kind() {
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr => self.begin_loc(e),
            _ => self.eloc(e),
        };
        self.finish_expression_in(e, cc, false, check_pack)
    }

    /// [`Sema::act_on_full_expr`] of a constant-expression
    /// ([expr.const]/22: a `static_assert` condition, an array bound, a
    /// bit-field width, an enumerator value, a `case` value, an alignment,
    /// a template argument).
    /// The immediate invocations of an enclosing full-expression (a
    /// default template argument substituted by its overload resolution)
    /// stay pending ([expr.const]/16).
    ///
    /// Likewise a constant-expression without temporaries of its own (a
    /// template argument converted while an enclosing full-expression is
    /// being built: `use(D(3)) + C<1>::v`, `f<1>(D(3))`, an
    /// `enable_if_t<..., int> = 0` default substituted by overload
    /// resolution) leaves that full-expression's pending cleanups in
    /// place, so its temporaries are still destroyed at its end
    /// ([intro.execution]/5, [class.temporary]/4; clang's
    /// `ConstantEvaluated` context restores `ParentCleanup`).
    ///
    /// A constant-expression with temporaries of its own gets its own
    /// `ExprWithCleanups`; the enclosing full-expression's state from
    /// before it began (recorded by [`Sema::exit_constant_evaluated`] or
    /// the substituter) is then restored, so `use(D(3)) + C<D(1).v>::v`
    /// still destroys `D(3)` at its end. A default template argument is
    /// substituted and converted in a context of its own
    /// ([`Sema::default_template_arg`]).
    ///
    /// A non-static member named without an object makes it erroneous
    /// (clang's `ExprError` from `DiagnoseInstanceReference`): no "not a
    /// constant expression" follows the error.
    pub(crate) fn act_on_constant_full_expr(&mut self, e: ExprId) -> ExprId {
        self.act_on_constant_full_expr_inner(e, true, true)
    }

    /// [`Sema::act_on_constant_full_expr`] for a template argument, array bound or choose condition.
    /// Below clang compat 22 an unexpanded pack in it is left to what the
    /// argument is part of, also in a lambda body: an expansion there may
    /// expand the pack (`[] { return (H<A<sizeof(void_t<T> *) == 8>>::s + ...);
    /// }`). clang completes no full-expression for a template argument
    /// (WP-6382).
    pub(crate) fn act_on_nested_constant_expr(&mut self, e: ExprId) -> ExprId {
        self.act_on_constant_full_expr_inner(e, true, self.clang_compat >= 22)
    }

    /// Like [`Sema::act_on_constant_full_expr`], for `VerifyIntegerConstantExpression`
    /// sites (bit-field widths, unfixed enumerator initializers) where clang wraps
    /// the expression in `ConstantExpr` without an `ExprWithCleanups` when no
    /// non-trivial temporary destructors are bound.
    pub(crate) fn act_on_ice_full_expr(&mut self, e: ExprId) -> ExprId {
        self.act_on_constant_full_expr_inner(e, false, true)
    }

    fn act_on_constant_full_expr_inner(
        &mut self,
        e: ExprId,
        wrap_cleanups: bool,
        check_pack: bool,
    ) -> ExprId {
        if self.flush_member_refs() {
            let loc = self.ast.exprs.get(e).loc();
            return self.recover_err(&[e], loc);
        }
        let outer = self.set_aside_outer_immediates(e);
        let ended = self.take_constant_outer_cleanups(e).is_some();
        let pending = if !self.has_own_temporaries(e) {
            Some(std::mem::take(&mut self.cleanup))
        } else if ended {
            // Its parse ended with the enclosing state restored
            // ([`Sema::end_constant_operand`]): what is pending now
            // belongs to the enclosing full-expression (and to the
            // operands built since), and `e` is completed with the
            // temporaries it holds.
            let outer = std::mem::take(&mut self.cleanup);
            self.note_own_temporaries(e);
            Some(outer)
        } else {
            None
        };
        if !wrap_cleanups && !self.cleanup.side_effects {
            self.cleanup.needs = false;
        }
        // Only the names this constant expression uses are decided here
        // (clang keeps the potential odr-uses per expression evaluation
        // context): the later arguments of `f<0, k>()`, or the rest of an
        // enclosing expression, are still pending, and a constant `k` from
        // an enclosing function named in a lambda is not captured because
        // an earlier argument completed first.
        let names = self.decl_refs_in(e);
        let (mine, others): (Vec<ExprId>, Vec<ExprId>) =
            std::mem::take(&mut self.pending_odr).into_iter().partition(|r| names.contains(r));
        self.pending_odr = mine;
        // Likewise the deleted functions and template-id warnings waiting
        // for their use: those the enclosing expression named (the callee
        // of `del(X<f<1>()>::v)`) are still decided by its call or its end
        // (WP-1170).
        self.constant_full_expr += 1;
        let r = self.setting_aside_outer_uses(e, |s| s.finish_expression(e, check_pack));
        self.constant_full_expr -= 1;
        let rest = std::mem::replace(&mut self.pending_odr, others);
        self.pending_odr.extend(rest);
        if let Some(p) = pending {
            self.cleanup = p;
        }
        self.restore_outer_immediates(outer);
        r
    }

    /// The reused walk stack ([`Sema::walk_stack`]), holding just `root`.
    /// Give it back with [`Sema::put_walk_stack`].
    pub(crate) fn take_walk_stack(&self, root: ExprId) -> Vec<ExprId> {
        let mut stack = self.walk_stack.take();
        stack.clear();
        stack.push(root);
        stack
    }

    /// Returns the stack of [`Sema::take_walk_stack`] for the next walk.
    pub(crate) fn put_walk_stack(&self, stack: Vec<ExprId>) {
        self.walk_stack.replace(stack);
    }

    /// `f` with the pending uses waiting for their context
    /// ([`Sema::special`]'s deleted functions and template-id warnings)
    /// that are not part of the constant expression `e` set aside, so
    /// that completing `e` decides only its own.
    fn setting_aside_outer_uses<R>(&mut self, e: ExprId, f: impl FnOnce(&mut Self) -> R) -> R {
        self.setting_aside_uses_outside(&[e], f)
    }

    /// Before the constant evaluation of `roots`: the pending uses
    /// ([`Sema::flush_pending_deleted`]) they name are reported; those of
    /// an enclosing expression still wait for its call or its end (the
    /// `del` of `del(X<f<1>()>::v)` while `f<1>`'s explicit argument is
    /// evaluated; WP-1170).
    pub(crate) fn flush_pending_deleted_in(&mut self, roots: &[ExprId]) {
        if self.special.has_pending() {
            self.setting_aside_uses_outside(roots, Sema::flush_pending_deleted);
        }
    }

    /// [`Sema::setting_aside_outer_uses`] for the expressions `roots`
    /// (none: every pending use is set aside).
    pub(crate) fn setting_aside_uses_outside<R>(
        &mut self,
        roots: &[ExprId],
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if !self.special.has_pending() {
            return f(self);
        }
        let mut within = kiln_source::fx::FxHashSet::default();
        let mut stack = self.walk_stack.take();
        stack.clear();
        stack.extend_from_slice(roots);
        while let Some(x) = stack.pop() {
            if within.len() > 1_000_000 {
                break;
            }
            if within.insert(x) {
                self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
            }
        }
        self.put_walk_stack(stack);
        let (mine, deleted): (Vec<_>, Vec<_>) = std::mem::take(&mut self.special.pending_deleted)
            .into_iter()
            .partition(|p| within.contains(&p.expr));
        self.special.pending_deleted = mine;
        let (mine, warnings): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.special.pending_tid_warnings)
                .into_iter()
                .partition(|w| within.contains(&w.0));
        self.special.pending_tid_warnings = mine;
        let (mine, uses): (Vec<_>, Vec<_>) = std::mem::take(&mut self.special.pending_tid_uses)
            .into_iter()
            .partition(|u| within.contains(&u.at));
        self.special.pending_tid_uses = mine;
        let r = f(self);
        let inner = std::mem::replace(&mut self.special.pending_deleted, deleted);
        self.special.pending_deleted.extend(inner);
        let inner = std::mem::replace(&mut self.special.pending_tid_warnings, warnings);
        self.special.pending_tid_warnings.extend(inner);
        let inner = std::mem::replace(&mut self.special.pending_tid_uses, uses);
        self.special.pending_tid_uses.extend(inner);
        r
    }

    /// The `DeclRefExpr`s in `e`.
    fn decl_refs_in(&self, e: ExprId) -> Vec<ExprId> {
        let mut out = Vec::new();
        let mut stack = self.take_walk_stack(e);
        while let Some(x) = stack.pop() {
            if out.len() > 1_000_000 {
                break;
            }
            if self.ast.exprs.get(x).kind() == ExprKind::DeclRefExpr {
                out.push(x);
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        self.put_walk_stack(stack);
        out
    }

    /// Whether `e` materializes or binds a temporary, or uses a default
    /// argument or member initializer (whose temporaries it then owns),
    /// outside a nested `ExprWithCleanups`: its own cleanups, as opposed
    /// to those of a full-expression it is nested in.
    fn has_own_temporaries(&self, e: ExprId) -> bool {
        let mut stack = self.take_walk_stack(e);
        let mut found = false;
        while let Some(x) = stack.pop() {
            match self.ast.exprs.get(x).kind() {
                ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::CXXDefaultArgExpr
                | ExprKind::CXXDefaultInitExpr => {
                    found = true;
                    break;
                }
                ExprKind::ExprWithCleanups | ExprKind::LambdaExpr => {}
                _ => self.ast.exprs.children_into(x, &self.ast.lists, &mut stack),
            }
        }
        self.put_walk_stack(stack);
        found
    }

    /// [`Sema::act_on_full_expr`] with conversion context `cc` for the
    /// implicit-conversion warnings (clang's `CheckCompletedExpr`
    /// location: the declared variable, `return`).
    pub(crate) fn act_on_full_expr_at(&mut self, e: ExprId, cc: Loc) -> ExprId {
        self.act_on_full_expr_in(e, cc, false)
    }

    /// The checks of full-expression `e` once its cleanups are attached:
    /// misaligned member references, and the pattern variables whose
    /// odr-use the full-expression decides (spec/sema.md §5.2).
    fn check_finished_full_expr(&mut self, e: ExprId) {
        if !self.misaligned.is_empty() {
            self.diagnose_misaligned_members(e);
        }
        if !self.odr_pattern_vars.is_empty() {
            self.decide_odr_pattern_vars(e);
        }
    }

    /// [`Sema::act_on_full_expr_at`]; when `deferred_ret_l2r` is true, `e`
    /// is the operand of a `return` whose dependent non-reference return
    /// type deferred return-value conversion, so potential results of `e`
    /// that can undergo lvalue-to-rvalue conversion at instantiation are
    /// deferred rather than diagnosed as odr-uses in the template pattern
    /// (WP-4011).
    pub(crate) fn act_on_full_expr_in(
        &mut self,
        e: ExprId,
        cc: Loc,
        deferred_ret_l2r: bool,
    ) -> ExprId {
        self.finish_expression_in(e, cc, deferred_ret_l2r, true)
    }

    fn finish_expression_in(
        &mut self,
        e: ExprId,
        cc: Loc,
        deferred_ret_l2r: bool,
        check_pack: bool,
    ) -> ExprId {
        if !self.special.pending_tid_uses.is_empty() {
            self.commit_pending_template_id_uses();
        }
        let orig_e = e;
        // The names a call reads through ([`Sema::closure_copy_reads_variable`]),
        // walked for once a name of a by-copy capture is met.
        let mut by_call = CallOperands::new(self.pending_var_init());
        if check_pack && let Some(r) = self.diagnose_unexpanded_full_expr(e) {
            return r;
        }
        // clang never completes an `ExprError` (a failed list
        // initialization, [`Sema::is_expr_error`]).
        if !self.is_expr_error(e) {
            // [expr.const]/16: each immediate invocation is evaluated
            // once, before the checks below fold `e` (WP-1129).
            self.evaluate_immediates_early(e);
            self.check_implicit_conversions(e, cc);
            // clang `CheckCompletedExpr`: not for a `constexpr`
            // variable's initializer (its evaluation reports it).
            let v = self.pending_var_init();
            self.check_for_int_overflow(e, v);
        }
        self.flush_member_refs();
        if self.special.has_pending() {
            self.flush_pending_deleted();
        }
        // [expr.const]/16: the immediate invocations are evaluated.
        self.finish_immediate_invocations(e);
        // [intro.execution]/5: the temporaries of the full-expression are
        // destroyed at its end (spec/sema-class.md §5.3).
        let e = self.finish_cleanups(e);
        self.check_finished_full_expr(e);
        if self.pending_odr.is_empty() && self.potential_caps.is_empty() {
            return e;
        }
        let mut constant = Vec::new();
        let mut stack = vec![e];
        let mut seen = 0usize;
        while let Some(x) = stack.pop() {
            seen += 1;
            if seen > 1_000_000 {
                break;
            }
            let n = *self.ast.exprs.get(x);
            if n.kind() == ExprKind::ImplicitCastExpr
                && self.ast.exprs.cast_kind(x) == CastKind::LValueToRValue
            {
                self.l2r_potential_results(self.ast.exprs.operand(x), &mut constant);
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        let constant = ConstantCandidates::new(constant);
        if !self.potential_caps.is_empty() && self.in_template() {
            let deferred_l2r = if deferred_ret_l2r {
                let mut v = Vec::new();
                let n = *self.ast.exprs.get(orig_e);
                let ct = n.ty();
                if n.value_category().is_glvalue()
                    && !self.ast.types.is_array(ct)
                    && !self.ast.types.is_function(ct)
                {
                    self.l2r_potential_results(orig_e, &mut v);
                }
                Some(ConstantCandidates::new(v))
            } else {
                None
            };
            self.resolve_potential_captures(e, &constant, deferred_l2r.as_ref(), &mut by_call);
        }
        let pending = std::mem::take(&mut self.pending_odr);
        for r in pending {
            let d = self.ast.exprs.decl(r);
            let kind = self.pending_odr_kind(r);
            // A structured binding named through a by-copy capture
            // (pushed by `build_decl_ref`; already odr-used).
            if self.ast.decls.get(d).kind() == DeclKind::Binding {
                if !self.closure_copy_reads_variable(e, r, &constant, &mut by_call) {
                    self.ast.exprs.mark_names_closure_copy(r);
                }
                continue;
            }
            let is_ref =
                self.ast.types.is_reference(self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR));
            if (is_ref || constant.contains(r))
                && !self.ref_odr_at_build.remove(&r)
                && self.usable_in_constant_expressions(d)
            {
                let _ = self.ast.exprs.set_non_odr_use(r, NonOdrUse::Constant);
                continue;
            }
            let at = self.eloc(r);
            if !self.in_discarded_statement() {
                if !self.defer_default_use(d, at) {
                    self.mark_used_as(d, Some(at), kind);
                } else if self.ast.odr_uses.is_on() && self.odr_dmi_field().is_some() {
                    self.note_odr_use(self.ast.first(d), Some(at), kind);
                }
                self.module_note_odr_use(d, at);
                self.note_undefined_use(d, at);
            }
            self.capture_odr_use(d, at);
            if self.ast.exprs.get(r).has(ExprFlags::REFERS_TO_ENCLOSING)
                && !self.capture_reads_variable
                && self.odr_use_names_closure_copy(d)
                && !self.closure_copy_reads_variable(e, r, &constant, &mut by_call)
            {
                self.ast.exprs.mark_names_closure_copy(r);
            }
        }
        e
    }

    /// Whether `r`, an odr-use of a by-copy capture in full-expression
    /// `full` (spec/sema.md, "A by-copy capture odr-used in a constant
    /// expression"), denotes the captured variable when it is evaluated
    /// outside a call of the closure, where clang 22 and GCC 16.1 both
    /// evaluate it so (WP-1655, docs/status/deviations.md): the innermost
    /// lambda captures it by reference (a capture of an enclosing lambda's
    /// copy), or it names a structured binding read by an
    /// lvalue-to-rvalue conversion (among `constant`), or a call receives
    /// it ([`Sema::call_operand_names`]) and the innermost lambda is not
    /// generic (GCC reads the closure member there, as the text does).
    /// `cache` holds the walk of `full`, made once, the first time a name
    /// of a by-copy capture is met; a full-expression without one costs
    /// nothing.
    pub(crate) fn closure_copy_reads_variable(
        &self,
        full: ExprId,
        r: ExprId,
        constant: &ConstantCandidates,
        cache: &mut CallOperands,
    ) -> bool {
        let d = self.ast.exprs.decl(r);
        if self.innermost_capture_by_ref(d)
            || (self.ast.decls.get(d).kind() == DeclKind::Binding && constant.contains(r))
        {
            return true;
        }
        let c = self.ctx;
        let op = self.ast.instantiated_from(c).unwrap_or(c);
        if self.lambda_of_call_op(op).is_some() && self.ast.described_template(op).is_some() {
            return false;
        }
        let var_init = cache.var_init;
        cache
            .names
            .get_or_insert_with(|| {
                let mut v = self.call_operand_names(full, var_init);
                v.sort_unstable();
                v
            })
            .binary_search(&r)
            .is_ok()
    }

    /// The `DeclRefExpr`s whose object a call in `full` receives: an
    /// argument of a function or operator call or of a constructor (a
    /// trivial copy in a variable's parenthesized initializer excepted,
    /// which GCC 16.1 evaluates as a read in place), the implied object
    /// argument of a member function call (also through `.*`), the
    /// initializer of a by-reference capture of a lambda the full
    /// expression creates; through [`Sema::call_operand_name`]. Lambda
    /// bodies are their own full-expressions and are not entered.
    fn call_operand_names(&self, full: ExprId, var_init: Option<DeclId>) -> Vec<ExprId> {
        let x = &self.ast.exprs;
        let mut out = Vec::new();
        let mut stack = self.take_walk_stack(full);
        let direct_trivial_copy = var_init.is_some_and(|v| {
            self.ast.decls.var(v).is_some_and(|vd| vd.spec.init_style() == InitStyle::Call)
        });
        let root = self.ignore_implicit(full);
        let mut seen = 0usize;
        while let Some(e) = stack.pop() {
            seen += 1;
            if seen > 1_000_000 {
                break;
            }
            match x.get(e).kind() {
                ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr => {
                    for a in self.ast.lists.iter::<ExprId>(x.call_args(e)) {
                        self.call_operand_name(a, &mut out);
                    }
                }
                ExprKind::CXXMemberCallExpr => {
                    self.call_operand_name(x.member_call_object(e), &mut out);
                    for a in self.ast.lists.iter::<ExprId>(x.call_args(e)) {
                        self.call_operand_name(a, &mut out);
                    }
                }
                ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                    let trivial = self
                        .ast
                        .decls
                        .function(x.constructor(e))
                        .is_some_and(|f| f.spec.is_trivial());
                    if !(direct_trivial_copy && e == root && trivial && !x.construct_info(e).list) {
                        for a in self.ast.lists.iter::<ExprId>(x.construct_args(e)) {
                            self.call_operand_name(a, &mut out);
                        }
                    }
                }
                ExprKind::LambdaExpr => {
                    let data = x.lambda(e);
                    if let Some(inits) = data.inits {
                        for (c, a) in data.captures.iter().zip(self.ast.lists.iter::<ExprId>(inits))
                        {
                            if c.kind == CaptureKind::ByRef {
                                self.call_operand_name(a, &mut out);
                            }
                        }
                    }
                }
                _ => {}
            }
            x.children_into(e, &self.ast.lists, &mut stack);
        }
        self.put_walk_stack(stack);
        out
    }

    /// The names whose object operand `e` of a call designates: through
    /// parentheses, conversions that keep the object or name a base
    /// subobject or decay an array, `&` and `*`, the object expression of
    /// a `.` naming a non-static data member, the array operand of a
    /// subscript, both arms of a conditional and the right operand of a
    /// comma. A name read by an lvalue-to-rvalue conversion is not one
    /// (it is no odr-use when constant).
    fn call_operand_name(&self, e: ExprId, out: &mut Vec<ExprId>) {
        let x = &self.ast.exprs;
        let mut e = e;
        // Bounded: each step descends one node.
        for _ in 0..4096 {
            let n = x.get(e);
            e = match n.kind() {
                ExprKind::DeclRefExpr => {
                    out.push(e);
                    return;
                }
                ExprKind::ParenExpr
                | ExprKind::ConstantExpr
                | ExprKind::MaterializeTemporaryExpr => x.operand(e),
                ExprKind::ImplicitCastExpr
                | ExprKind::CStyleCastExpr
                | ExprKind::CXXFunctionalCastExpr
                | ExprKind::CXXStaticCastExpr
                | ExprKind::CXXConstCastExpr
                    if matches!(
                        x.cast_kind(e),
                        CastKind::NoOp
                            | CastKind::DerivedToBase
                            | CastKind::UncheckedDerivedToBase
                            | CastKind::ArrayToPointerDecay
                    ) =>
                {
                    x.operand(e)
                }
                ExprKind::UnaryOperator
                    if matches!(x.unary_op(e), UnaryOp::AddrOf | UnaryOp::Deref) =>
                {
                    x.operand(e)
                }
                ExprKind::ConditionalOperator => {
                    let [t, f] = x.cond_arms(e);
                    self.call_operand_name(t, out);
                    f
                }
                ExprKind::BinaryOperator if x.binary_op(e) == BinaryOp::Comma => x.operands(e)[1],
                ExprKind::MemberExpr
                    if !n.has(ExprFlags::ARROW)
                        && self.ast.decls.get(x.decl(e)).kind() == DeclKind::Field =>
                {
                    x.operand(e)
                }
                ExprKind::ArraySubscriptExpr => {
                    let Some(a) = x
                        .operands(e)
                        .into_iter()
                        .find(|&o| self.ast.types.is_array(x.get(self.ignore_implicit(o)).ty()))
                    else {
                        return;
                    };
                    self.ignore_implicit(a)
                }
                _ => return,
            };
        }
    }

    /// The `DeclRefExpr`s among the potential results of the operand `e`
    /// of an lvalue-to-rvalue conversion that can make them non-odr-uses
    /// ([basic.def.odr]/5.2): none when `e` has a volatile-qualified or
    /// class type (clang `CheckLValueToRValueConversionOperand`), and only
    /// those naming a variable whose type is not a class with a mutable
    /// member (clang `rebuildPotentialResultsAsNonOdrUsed`,
    /// `NOUR_Constant`, which looks at the variable's own type only, not
    /// an array's elements). Whether the variable is usable in constant
    /// expressions is the caller's check.
    pub(crate) fn l2r_potential_results(&self, e: ExprId, out: &mut Vec<ExprId>) {
        let ty = self.ast.exprs.get(e).ty();
        if self.ast.types.effective_quals(ty).is_volatile()
            || self.ast.types.as_record(ty).is_some()
        {
            return;
        }
        let from = out.len();
        self.potential_results(e, out);
        let mut i = from;
        while i < out.len() {
            let d = self.ast.exprs.decl(out[i]);
            let mutable =
                self.ast.decls.get(d).ty().and_then(|t| self.ast.types.as_record(t)).is_some_and(
                    |r| {
                        self.defn_bits(r)
                            .contains(kiln_ast::decl::DefinitionBits::HAS_MUTABLE_FIELDS)
                    },
                );
            if mutable {
                out.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// The declaration and static member references among the potential results of `e`
    /// ([basic.def.odr]/3; clang `rebuildPotentialResultsAsNonOdrUsed`):
    /// an id-expression; through the array operand of a subscript, the
    /// object expression of a `.` naming a non-static data member (`->`
    /// has a prvalue pointer operand, so it has none), the left operand
    /// of `.*`, parentheses, both arms of a conditional, the right
    /// operand of a comma; and, as clang extensions, `__extension__`, the
    /// associations of `_Generic` and the first operand of
    /// `__builtin_choose_expr` (below).
    pub(crate) fn potential_results(&self, e: ExprId, out: &mut Vec<ExprId>) {
        let x = &self.ast.exprs;
        let n = x.get(e);
        match n.kind() {
            ExprKind::DeclRefExpr => out.push(e),
            ExprKind::ParenExpr | ExprKind::ConstantExpr => {
                self.potential_results(x.operand(e), out);
            }
            ExprKind::UnaryOperator if x.unary_op(e) == UnaryOp::Extension => {
                self.potential_results(x.operand(e), out);
            }
            ExprKind::ConditionalOperator => {
                let [t, f] = x.cond_arms(e);
                self.potential_results(t, out);
                self.potential_results(f, out);
            }
            ExprKind::BinaryOperator => match x.binary_op(e) {
                BinaryOp::Comma => self.potential_results(x.operands(e)[1], out),
                BinaryOp::PtrMemD => self.potential_results(x.operands(e)[0], out),
                _ => {}
            },
            ExprKind::MemberExpr if self.kind_of(x.decl(e)) == DeclKind::Var => out.push(e),
            ExprKind::MemberExpr
                if !n.has(ExprFlags::ARROW)
                    && self.ast.decls.get(x.decl(e)).kind() == DeclKind::Field =>
            {
                self.potential_results(x.operand(e), out);
            }
            ExprKind::ArraySubscriptExpr => {
                for o in x.operands(e) {
                    let o = self.ignore_implicit(o);
                    if self.ast.types.is_array(x.get(o).ty()) {
                        self.potential_results(o, out);
                    }
                }
            }
            ExprKind::GenericSelectionExpr => {
                for a in x.generic_assocs(e, &self.ast.lists) {
                    self.potential_results(a.expr, out);
                }
            }
            // clang means both operands, but rebuilds the first one twice
            // (`Rebuild(CE->getLHS())` for each, 19 and 22), so a variable
            // named in the second stays an odr-use; kept for the closure
            // layout.
            ExprKind::ChooseExpr => self.potential_results(x.choose_operands(e)[1], out),
            _ => {}
        }
    }

    /// clang `Expr::IgnoreImplicit`: `e` without its implicit casts and
    /// full-expression, materialization and binding wrappers.
    pub(crate) fn ignore_implicit(&self, mut e: ExprId) -> ExprId {
        loop {
            match self.ast.exprs.get(e).kind() {
                ExprKind::ImplicitCastExpr
                | ExprKind::ConstantExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr => e = self.ast.exprs.operand(e),
                _ => return e,
            }
        }
    }

    /// Whether variable `d` or one of its redeclarations has an
    /// initializer (the one [`Sema::usable_in_constant_expressions`]
    /// reads).
    pub(crate) fn var_has_init(&self, d: DeclId) -> bool {
        self.ast.redecls_of(d).any(|x| self.ast.decls.var(x).is_some_and(|y| y.init.is_some()))
    }

    /// [expr.const]/4: a `constexpr` variable, or a `const`, non-volatile
    /// integral or enumeration variable, or a reference, with a constant
    /// initializer. (A reference's initializer is constant in M2 when it
    /// names a function or a variable with static storage duration.)
    pub(crate) fn usable_in_constant_expressions(&mut self, d: DeclId) -> bool {
        let n = self.ast.decls.get(d);
        if n.kind() != DeclKind::Var {
            return false;
        }
        let Some(v) = self.ast.decls.var(d) else { return false };
        // The initializer may be on another declaration (an out-of-line
        // definition of a static data member, [class.static.data]/3).
        let spec = v.spec;
        let holder = if v.init.is_some() {
            d
        } else {
            let Some(x) = self
                .ast
                .redecls_of(d)
                .find(|&x| self.ast.decls.var(x).is_some_and(|y| y.init.is_some()))
            else {
                return false;
            };
            x
        };
        let Some(init) = self.ast.decls.var(holder).and_then(|y| y.init) else { return false };
        let ty = n.ty().unwrap_or(QualType::ERROR);
        if self.ast.types.is_reference(ty) {
            // A reference is usable in constant expressions when its
            // initializer is a constant expression ([expr.const]/4): a
            // static lvalue (the common case, decided syntactically), or
            // anything else the Oven evaluates to an lvalue constant
            // (`const int& r = 5;`, `const P& r = P{1};`, `int& r = a[1];`
            // at namespace scope; clang marks these `non_odr_use_constant`
            // too, and codegen then reads through them, WP-231).
            if self.is_static_lvalue(init) {
                return true;
            }
            if let Some(&u) = self.ref_usable.get(&holder) {
                return u && self.representable_here(holder);
            }
            if self.has_errors_in(init)
                || self.expr_is_value_dependent(init)
                || self.is_dependent_type(ty)
            {
                return false;
            }
            let u = self.is_constant_initialized(holder);
            self.ref_usable.insert(holder, u);
            return u && self.representable_here(holder);
        }
        let q = self.ast.types.effective_quals(ty);
        let ok = spec.is_constexpr()
            || (q.is_const()
                && !q.is_volatile()
                && self.is_integral_or_enum(ty)
                && !self.ast.types.is_reference(ty));
        ok && self.is_constant_initialized(holder) && self.representable_here(holder)
    }

    /// P2686R5 [expr.const]/8-9: a variable whose value refers to an
    /// automatic object (`constexpr int& r = local;`) is usable in
    /// constant expressions only where that object is
    /// constexpr-referenceable: in its own function, not in a lambda
    /// nested in it, where naming the variable odr-uses (captures) it.
    fn representable_here(&mut self, d: DeclId) -> bool {
        let x = if let Some(&x) = self.auto_referent.get(&d) {
            x
        } else {
            let Some(kiln_ast::decl::VarEvalState::Value(c)) =
                self.ast.decls.var(d).map(|v| v.eval.state())
            else {
                return true;
            };
            let x = kiln_oven::automatic_referent(&self.ast, c);
            self.auto_referent.insert(d, x);
            x
        };
        x.is_none_or(|x| self.ast.decls.get(x).ctx() == self.enclosing_function(self.ctx))
    }

    /// True if the glvalue `e` designates a function or a variable with
    /// static storage duration (through parentheses and no-op casts).
    fn is_static_lvalue(&self, mut e: ExprId) -> bool {
        loop {
            let n = self.ast.exprs.get(e);
            match n.kind() {
                ExprKind::ParenExpr => e = self.ast.exprs.operand(e),
                ExprKind::ImplicitCastExpr
                    if matches!(
                        self.ast.exprs.cast_kind(e),
                        CastKind::NoOp | CastKind::DerivedToBase | CastKind::UncheckedDerivedToBase
                    ) =>
                {
                    e = self.ast.exprs.operand(e);
                }
                ExprKind::DeclRefExpr => {
                    let d = self.ast.exprs.decl(e);
                    return match self.ast.decls.get(d).kind() {
                        DeclKind::Function => true,
                        DeclKind::Var => self.has_static_storage(d),
                        _ => false,
                    };
                }
                _ => return false,
            }
        }
    }

    /// True if variable `d` has static storage duration ([basic.stc.static]):
    /// a namespace-scope variable or a `static`/`extern` local, not
    /// `thread_local`.
    pub(crate) fn has_static_storage(&self, d: DeclId) -> bool {
        let Some(v) = self.ast.decls.var(d) else { return false };
        if v.spec.tls() != kiln_ast::decl::TlsKind::None {
            return false;
        }
        let local =
            self.ast.decls.get(d).ctx().is_some_and(|c| self.ast.decls.get(c).kind().is_function());
        !local
            || matches!(
                v.spec.storage(),
                kiln_ast::decl::VarStorage::Static | kiln_ast::decl::VarStorage::Extern
            )
    }

    /// Whether function `d` has an invalid parameter (a `void`
    /// parameter, an erroneous default argument), which made it invalid
    /// at its declaration.
    pub(crate) fn invalid_by_param(&self, d: DeclId) -> bool {
        self.param_decls(d).iter().any(|&p| self.ast.decls.get(p).has(DeclFlags::INVALID))
    }

    /// [`Sema::mark_used`] for a use at `loc`: a member function of a
    /// class template specialization is instantiated ([temp.inst]/5).
    pub(crate) fn mark_used_at(
        &mut self,
        d: DeclId,
        loc: Loc,
        kind: kiln_ast::odr_uses::OdrUseKind,
    ) {
        if self.unevaluated > 0 || self.in_discarded_statement() {
            return;
        }
        let in_template = self.in_template();
        if !in_template {
            if !self.defer_default_use(d, loc) {
                self.mark_used_as(d, Some(loc), kind);
            } else if self.ast.odr_uses.is_on() && self.odr_dmi_field().is_some() {
                self.note_odr_use(self.ast.first(d), Some(loc), kind);
            }
        }
        if in_template && self.ast.odr_uses.is_on() {
            // The pattern witness of a mark a template definition holds
            // back (spec/sema.md §5.2).
            self.note_odr_pattern(d, loc, kind);
        }
        // An evaluated reflection can need a concrete function's definition
        // while the enclosing template pattern is being parsed.
        self.note_used_for_instantiation(d, loc);
        if !in_template {
            self.note_undefined_use(d, loc);
        }
    }

    /// Converts `e` to `ty` as in `ctx`, diagnosing failure (the result
    /// is then a `RecoveryExpr`).
    pub(crate) fn convert_for_init(&mut self, e: ExprId, ty: QualType, ctx: ConvCtx) -> ExprId {
        // A braced-init-list argument (`T x({1, 2})`) list-initializes
        // the parameter ([dcl.init.list]).
        if let Some(l) = self.take_braced_arg(e) {
            let to = if self.ast.types.is_reference(ty) { ty } else { conv::strip_cv(self, ty) };
            return self.init_list_entity(to, &l, l.lbrace, ctx, None);
        }
        // `_Atomic(T)` from a `T` of class type: `T` is initialized, then
        // made atomic (a `return` or argument; WP-183).
        if self.ast.types.as_atomic(ty).is_some()
            && let Some(x) = self.atomic_class_init(ty, e, ctx, self.begin_loc(e))
        {
            return x;
        }
        match conv::implicit_convert(self, e, ty, ctx) {
            Ok(x) => x,
            Err(err) => {
                // clang's `InitializationKind::CreateCopy` of a return
                // operand or argument is at the expression's start.
                let d = if matches!(ctx, ConvCtx::Return | ConvCtx::Argument) {
                    err.diag_at(self, self.begin_loc(e))
                } else {
                    err.diag(self, e)
                };
                self.emit(d);
                if let Some(x) = err.recovered {
                    return x;
                }
                let loc = self.eloc(e);
                self.recover(ty, &[e], loc)
            }
        }
    }

    /// clang's `DiagnoseUnusedExprResult` for an expression statement.
    pub(crate) fn diagnose_unused(&mut self, e: ExprId) {
        // A type-dependent expression is checked at instantiation (clang
        // does not warn in the template definition). Nothing is unused in
        // an unevaluated operand (clang `DiagnoseUnusedExprResult`'s
        // `isUnevaluatedContext()`: a statement expression in `decltype`).
        if self.unevaluated > 0
            || self.is_err_expr(e)
            || self.expr_is_type_dependent(e)
            || self.holds_typo_expr(e)
        {
            return;
        }
        if let Some(w) = self.unused_warning(e) {
            self.emit_unused(e, w, false);
        }
    }

    /// clang `CheckCommaOperands` → `DiagnoseUnusedExprResult(LHS,
    /// warn_unused_comma_left_operand)`: the left operand of a built-in
    /// comma whose value is unused. Not in an unevaluated operand, and the
    /// generic warning not in a SFINAE context.
    pub(crate) fn diagnose_comma_lhs(&mut self, l: ExprId) {
        if self.unevaluated > 0
            || self.is_err_expr(l)
            || self.expr_is_type_dependent(l)
            || self.holds_typo_expr(l)
        {
            return;
        }
        if let Some(w) = self.unused_warning(l) {
            self.emit_unused(l, w, true);
        }
    }

    /// Emits `unused_warning(e)` as clang's `DiagnoseUnusedExprResult`
    /// does: a comparison is `-Wunused-comparison` only when it is the
    /// unused expression itself (clang `DiagnoseUnusedComparison` sees the
    /// top expression, so `(x == 1);` and `y, x == 1;` are the generic
    /// warning), with the `=` / `|=` fix-it note; the generic warning is
    /// the comma form for a comma's left operand (`comma`); nothing but
    /// `nodiscard` is diagnosed for an expression spelled in a macro body
    /// (clang `ShouldSuppress` / `isMacroBodyExpansion`).
    fn emit_unused(&mut self, e: ExprId, w: (DiagId, Loc, Vec<String>), comma: bool) {
        let (mut id, loc, mut args) = w;
        let mut note = None;
        if id == DiagId::sema_unused_comparison {
            let (top, n) = self.top_comparison(e, loc);
            note = n;
            if !top {
                // clang `DiagnoseUnusedExprResult`: a comparison that is
                // not the statement itself (`(a == b);`) is checked as
                // the call it is, at the operator.
                let call = self.unused_comparison_call(e, loc);
                if let Some((i, _, a)) = call.and_then(|c| self.unused_call_result(c, loc)) {
                    (id, args) = (i, a);
                } else {
                    id = DiagId::sema_unused_expr;
                    args.clear();
                }
            }
        }
        if comma && id == DiagId::sema_unused_expr {
            if self.inst.stack.is_sfinae() {
                return;
            }
            id = DiagId::sema_unused_comma_left_operand;
        }
        if !Self::is_nodiscard_warning(id) && self.in_macro_body(e) {
            return;
        }
        // The expression's range (clang `<< R1 << R2` / `getSourceRange`):
        // a diagnostic with a range keeps its "expanded from macro" notes
        // for a macro argument.
        let mut d = args.into_iter().fold(self.diag(id, loc), Diag::arg);
        if id == DiagId::sema_unused_voidptr {
            // clang's only range is the fix-it removing the `*`.
            if let Some(star) = self.voidptr_star(e) {
                d = d.fixit(kiln_diag::FixIt::remove(kiln_source::Span::new(
                    star,
                    star.with_offset(1),
                )));
            }
        } else if self.clang_compat >= 22 {
            // clang 22 decides the macro-argument backtrace on the
            // diagnostic's `R1`/`R2` as streamed (spec/diag.md §3.3): a
            // built-in binary operator's two operands, else the
            // expression with an unset (invalid) `R2`.
            let x = self.ignore_parens(e);
            if self.ast.exprs.get(x).kind() == ExprKind::BinaryOperator
                && matches!(id, DiagId::sema_unused_expr | DiagId::sema_unused_comma_left_operand)
            {
                let [l, r] = self.ast.exprs.operands(x);
                d = d.range(self.expr_range(l)).range(self.expr_range(r));
            } else {
                d = d.range(self.expr_range(e)).range(kiln_source::Span::INVALID);
            }
        } else {
            d = d.range(self.expr_range(e));
        }
        // clang rebuilds every expression statement and for-increment of
        // an instantiation (`TransformExprStmt` → `ActOnExprStmt`), so a
        // non-dependent one warns again with the instantiation's notes,
        // not deduplicated against the template definition's warning.
        // The comma's left operand is checked only as the comma is built.
        if !comma && !self.inst.stack.is_empty() {
            d = d.allow_duplicate();
        }
        if let Some(n) = note {
            // The fix-it's range (clang `FixItHint::CreateReplacement` of
            // the operator) keeps the note's macro-argument backtrace too.
            let text = if n == DiagId::note_equality_comparison_to_assign { "=" } else { "|=" };
            let op = kiln_source::Span::new(loc, loc.with_offset(2));
            d = d.with_note(self.diag(n, loc).fixit(kiln_diag::FixIt::replace(op, text)));
        }
        // Only the generic warnings go through clang's `DiagIfReachable`.
        if matches!(id, DiagId::sema_unused_expr | DiagId::sema_unused_comma_left_operand) {
            self.diag_if_reachable(d, e);
        } else {
            self.emit(d);
        }
    }

    /// The overloaded comparison at `loc` that [`Self::unused_warning`]
    /// reported for `e` (clang's `WarnExpr`), along the operands it looks
    /// through.
    fn unused_comparison_call(&self, e: ExprId, loc: Loc) -> Option<ExprId> {
        let ex = &self.ast.exprs;
        let mut x = e;
        for _ in 0..256 {
            x = self.ignore_parens(x);
            let n = ex.get(x);
            x = match n.kind() {
                ExprKind::CXXOperatorCallExpr if n.loc() == loc => return Some(x),
                ExprKind::CXXBindTemporaryExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::ImplicitCastExpr => ex.operand(x),
                ExprKind::CStyleCastExpr | ExprKind::CXXFunctionalCastExpr
                    if ex.cast_kind(x) == CastKind::ConstructorConversion =>
                {
                    ex.operand(x)
                }
                ExprKind::BinaryOperator if ex.binary_op(x) == BinaryOp::Comma => ex.operands(x)[1],
                ExprKind::ConditionalOperator => ex.cond_arms(x)[1],
                ExprKind::BinaryConditionalOperator => {
                    ex.binary_conditional_operands(x, &self.ast.lists)[3]
                }
                _ => return None,
            };
        }
        None
    }

    /// The `*` of the `(void*)` cast `e` (the last one spelled before
    /// the operand).
    fn voidptr_star(&self, e: ExprId) -> Option<Loc> {
        let x = self.ignore_parens(e);
        let at = self.ast.exprs.get(x).loc();
        let end = self.begin_loc(self.ast.exprs.operand(x));
        let text = self.diags.sm().span_text(kiln_source::Span::new(at, end))?;
        let i = text.rfind('*')?;
        Some(at.with_offset(u32::try_from(i).ok()?))
    }

    /// clang 22 `warn_unused_return_type`: "ignoring {return
    /// value|temporary} of type 'T' declared with 'nodiscard' attribute",
    /// with the attribute's message if any.
    fn unused_type_warning(
        &self,
        which: &str,
        decl: DeclId,
        name: String,
        text: Option<String>,
        at: Loc,
    ) -> (DiagId, Loc, Vec<String>) {
        // clang names the class, enumeration or typedef declaration
        // (unqualified, `'W<int>'`), not the type.
        let shown = format!("'{}'", self.name_for_diagnostic(decl));
        let mut args = vec![which.to_owned(), shown, name];
        let id = match text {
            Some(t) => {
                args.push(t);
                DiagId::sema_unused_return_type_msg
            }
            None => DiagId::sema_unused_return_type,
        };
        (id, at, args)
    }

    /// The `nodiscard` forms of the unused-result warning.
    fn is_nodiscard_warning(id: DiagId) -> bool {
        matches!(
            id,
            DiagId::sema_unused_result
                | DiagId::sema_unused_result_msg
                | DiagId::sema_unused_constructor
                | DiagId::sema_unused_constructor_msg
                | DiagId::sema_unused_return_type
                | DiagId::sema_unused_return_type_msg
        )
    }

    /// clang `SourceManager::isMacroBodyExpansion` of the expression's
    /// location (its operator, for an operator expression).
    fn in_macro_body(&self, e: ExprId) -> bool {
        let at = self.eloc(self.ignore_paren_imp_casts(e));
        self.diags
            .sm()
            .expansion_info(at)
            .is_some_and(|x| matches!(x.kind, kiln_source::ExpansionKind::Macro { .. }))
    }

    /// clang `DiagnoseUnusedComparison`: whether `e` itself (not
    /// parenthesized, not nested) is the comparison at `loc`, and then the
    /// fix-it note for an `==` / `!=` (built-in or overloaded) whose left
    /// operand is an lvalue: `=` / `|=`.
    fn top_comparison(&self, e: ExprId, loc: Loc) -> (bool, Option<DiagId>) {
        use kiln_ast::names::OverloadedOperator as O;
        let mut x = e;
        while matches!(
            self.ast.exprs.get(x).kind(),
            ExprKind::ExprWithCleanups
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ImplicitCastExpr
        ) {
            x = self.ast.exprs.operand(x);
        }
        if self.ast.exprs.get(x).loc() != loc {
            return (false, None);
        }
        let (eq, lhs) = match self.ast.exprs.get(x).kind() {
            ExprKind::BinaryOperator => match self.ast.exprs.binary_op(x) {
                BinaryOp::EQ => (Some(true), self.ast.exprs.operands(x)[0]),
                BinaryOp::NE => (Some(false), self.ast.exprs.operands(x)[0]),
                BinaryOp::LT | BinaryOp::GT | BinaryOp::LE | BinaryOp::GE | BinaryOp::Cmp => {
                    return (true, None);
                }
                _ => return (false, None),
            },
            ExprKind::CXXOperatorCallExpr => {
                let eq = match self.ast.exprs.operator_call_op(x) {
                    O::EqualEqual => true,
                    O::ExclaimEqual => false,
                    O::Less | O::Greater | O::LessEqual | O::GreaterEqual | O::Spaceship => {
                        return (true, None);
                    }
                    _ => return (false, None),
                };
                let args = self.ast.lists.get(self.ast.exprs.call_args(x));
                let Some(&a) = args.first() else { return (false, None) };
                (Some(eq), ExprId::new(a))
            }
            _ => return (false, None),
        };
        // clang `IgnoreParenImpCasts` also looks through a materialized
        // temporary (`M{} == 1` is not assignable).
        let mut lhs = self.ignore_paren_imp_casts(lhs);
        while self.ast.exprs.get(lhs).kind() == ExprKind::MaterializeTemporaryExpr {
            lhs = self.ignore_paren_imp_casts(self.ast.exprs.operand(lhs));
        }
        if self.ast.exprs.get(lhs).value_category() != ValueCategory::LValue {
            return (true, None);
        }
        let note = eq.map(|eq| {
            if eq {
                DiagId::note_equality_comparison_to_assign
            } else {
                DiagId::note_inequality_comparison_to_or_assign
            }
        });
        (true, note)
    }

    #[allow(clippy::too_many_lines, reason = "one flat classification of expression kinds")]
    pub(crate) fn unused_warning(&self, e: ExprId) -> Option<(DiagId, Loc, Vec<String>)> {
        let x = self.ignore_parens(e);
        let n = *self.ast.exprs.get(x);
        let loc = n.loc();
        match n.kind() {
            // clang's `isUnusedResultAWarning`: user-defined comparisons
            // warn as the built-in ones do.
            ExprKind::CXXOperatorCallExpr
                if !self.ast.types.is_reference(n.ty())
                    && !self.ast.types.is_void(n.ty())
                    && matches!(
                        self.ast.exprs.operator_call_op(x),
                        kiln_ast::names::OverloadedOperator::EqualEqual
                            | kiln_ast::names::OverloadedOperator::ExclaimEqual
                            | kiln_ast::names::OverloadedOperator::Less
                            | kiln_ast::names::OverloadedOperator::Greater
                            | kiln_ast::names::OverloadedOperator::LessEqual
                            | kiln_ast::names::OverloadedOperator::GreaterEqual
                    ) =>
            {
                let which = match self.ast.exprs.operator_call_op(x) {
                    kiln_ast::names::OverloadedOperator::EqualEqual => "0",
                    kiln_ast::names::OverloadedOperator::ExclaimEqual => "1",
                    _ => "2",
                };
                Some((DiagId::sema_unused_comparison, loc, vec![which.to_owned()]))
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                Some((DiagId::sema_unused_expr, loc, Vec::new()))
            }
            ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr | ExprKind::CXXMemberCallExpr => {
                // clang `isUnusedResultAWarning`: a call with a callee
                // declaration (`getCalleeDecl`), reported at the callee's
                // start.
                let callee = self.ast.exprs.callee(x);
                // clang 22 reports an operator call at its start.
                let at = if self.clang_compat >= 22 && n.kind() == ExprKind::CXXOperatorCallExpr {
                    self.begin_loc(x)
                } else {
                    self.begin_loc(callee)
                };
                self.unused_call_result(x, at)
            }
            ExprKind::BinaryOperator => {
                let op = self.ast.exprs.binary_op(x);
                match op {
                    BinaryOp::EQ => {
                        Some((DiagId::sema_unused_comparison, loc, vec!["0".to_owned()]))
                    }
                    BinaryOp::NE => {
                        Some((DiagId::sema_unused_comparison, loc, vec!["1".to_owned()]))
                    }
                    BinaryOp::LT | BinaryOp::GT | BinaryOp::LE | BinaryOp::GE => {
                        Some((DiagId::sema_unused_comparison, loc, vec!["2".to_owned()]))
                    }
                    BinaryOp::Comma => {
                        // clang `isUnusedResultAWarning`: `(x = y, 0)` is
                        // an idiom for hiding an assignment's result (an
                        // integer literal 0 as the right operand, [expr.comma]).
                        let r = self.ast.exprs.operands(x)[1];
                        let ri = self.ignore_parens(r);
                        if self.ast.exprs.get(ri).kind() == ExprKind::IntegerLiteral
                            && self.ast.exprs.int_value(ri) == Some(0)
                        {
                            return None;
                        }
                        self.unused_warning(r)
                    }
                    BinaryOp::LAnd | BinaryOp::LOr => {
                        // `a && f()` is control flow when the right side has effects.
                        let r = self.ast.exprs.operands(x)[1];
                        self.unused_warning(r).map(|_| (DiagId::sema_unused_expr, loc, Vec::new()))
                    }
                    _ if op.is_assignment() => None,
                    // A volatile scalar `.*` / `->*` result is read when
                    // discarded ([expr.context]/2): clang sees the
                    // `LValueToRValue` cast and does not warn.
                    BinaryOp::PtrMemD | BinaryOp::PtrMemI
                        if self.std >= kiln_lex::Std::Cxx11
                            && self.ast.types.effective_quals(n.ty()).is_volatile()
                            && self.ast.types.as_record(n.ty()).is_none() =>
                    {
                        None
                    }
                    _ => Some((DiagId::sema_unused_expr, loc, Vec::new())),
                }
            }
            ExprKind::UnaryOperator => {
                let op = self.ast.exprs.unary_op(x);
                if op.is_inc_dec() {
                    return None;
                }
                if op == UnaryOp::Deref && self.ast.types.effective_quals(n.ty()).is_volatile() {
                    return None;
                }
                Some((DiagId::sema_unused_expr, loc, Vec::new()))
            }
            ExprKind::ConditionalOperator => {
                // Only when both arms warn (otherwise it may be control
                // flow); clang reports the false arm's warning.
                let [t, f] = self.ast.exprs.cond_arms(x);
                self.unused_warning(t)?;
                self.unused_warning(f)
            }
            ExprKind::BinaryConditionalOperator => {
                let ops = self.ast.exprs.binary_conditional_operands(x, &self.ast.lists);
                self.unused_warning(ops[3])
            }
            ExprKind::CXXScalarValueInitExpr if !self.ast.types.is_void(n.ty()) => {
                Some((DiagId::sema_unused_expr, self.begin_loc(x), Vec::new()))
            }
            ExprKind::CStyleCastExpr | ExprKind::CXXFunctionalCastExpr => {
                match self.ast.exprs.cast_kind(x) {
                    CastKind::ToVoid | CastKind::Dependent => None,
                    // `X(1);` is checked through its constructor call
                    // (clang `isUnusedResultAWarning`), reported at the cast.
                    CastKind::ConstructorConversion => self
                        .unused_warning(self.ast.exprs.operand(x))
                        .map(|(id, _, args)| (id, loc, args)),
                    _ if let Some(w) = self.unused_through_cast(x, loc) => Some(w),
                    // clang `warn_unused_voidptr`: `(void*)x` written so
                    // (not through a typedef) is taken for a typo of
                    // `(void)x`.
                    _ if n.kind() == ExprKind::CStyleCastExpr
                        && n.ty().quals_bits() == 0
                        && matches!(self.ast.types.view(n.ty().ty()),
                            TypeView::Pointer(p) if p == QualType::VOID) =>
                    {
                        Some((DiagId::sema_unused_voidptr, loc, Vec::new()))
                    }
                    _ => Some((DiagId::sema_unused_expr, loc, Vec::new())),
                }
            }
            // clang `isUnusedResultAWarning`'s default case: a void
            // result is never unused (`static_cast<void>(x);`).
            ExprKind::CXXStaticCastExpr if self.ast.types.is_void(n.ty()) => None,
            // Always unused, but through a conversion of a call or
            // construction its attributes are checked.
            ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXReinterpretCastExpr => {
                Some(self.unused_through_cast(x, loc).unwrap_or((
                    DiagId::sema_unused_expr,
                    loc,
                    Vec::new(),
                )))
            }
            ExprKind::CXXBindTemporaryExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::ImplicitCastExpr => self.unused_warning(self.ast.exprs.operand(x)),
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                self.unused_construct_result(x, loc)
            }
            ExprKind::StmtExpr => self.unused_stmt_expr(x, loc),
            // clang's default case, at `getExprLoc` (the base's begin:
            // `ExtVectorElementExpr` has no location of its own there).
            ExprKind::ExtVectorElementExpr => {
                Some((DiagId::sema_unused_expr, self.begin_loc(x), Vec::new()))
            }
            ExprKind::DeclRefExpr | ExprKind::MemberExpr | ExprKind::ArraySubscriptExpr => {
                if self.ast.types.effective_quals(n.ty()).is_volatile() {
                    None
                } else if n.kind() == ExprKind::ArraySubscriptExpr {
                    // clang `isUnusedResultAWarning` reports a subscript
                    // at its `]` (`getRBracketLoc`).
                    let at = self.ast.exprs.end_loc(x).unwrap_or(loc);
                    Some((DiagId::sema_unused_expr, at, Vec::new()))
                } else if n.kind() == ExprKind::DeclRefExpr {
                    // clang's `Expr::getExprLoc` of a DeclRefExpr is its
                    // begin: a qualified name (`N::x;`) is reported at
                    // its nested-name-specifier (WP-318).
                    Some((DiagId::sema_unused_expr, self.begin_loc(x), Vec::new()))
                } else {
                    Some((DiagId::sema_unused_expr, loc, Vec::new()))
                }
            }
            ExprKind::IntegerLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CharacterLiteral
            | ExprKind::StringLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CXXNullPtrLiteralExpr
            | ExprKind::GNUNullExpr
            | ExprKind::UnaryExprOrTypeTraitExpr
            | ExprKind::CXXNoexceptExpr
            | ExprKind::TypeTraitExpr
            | ExprKind::ArrayTypeTraitExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::CXXTypeidExpr
            | ExprKind::CompoundLiteralExpr
            | ExprKind::LambdaExpr => Some((DiagId::sema_unused_expr, loc, Vec::new())),
            _ => None,
        }
    }

    /// clang `DiagnoseUnusedExprResult` for a discarded call `x` with a
    /// callee declaration (`getCalleeDecl`), reported at `at`: a
    /// nodiscard result type or callee, else a `pure` / `const` callee.
    fn unused_call_result(&self, x: ExprId, at: Loc) -> Option<(DiagId, Loc, Vec<String>)> {
        let f = self.referenced_decl_of_callee(self.ast.exprs.callee(x));
        let t = self.ast.exprs.get(x).ty();
        if self.ast.types.is_void(t) {
            return None;
        }
        // clang `getUnusedResultAttr`: a nodiscard class or enumeration
        // returned by value, a `warn_unused_result` typedef the result
        // type names (through further typedefs), and the callee
        // ([dcl.attr.nodiscard]/2); clang 22 asks the callee first.
        let by_tag = || {
            if self.call_returns_reference(x) {
                return None;
            }
            let tag = self.ast.types.as_record(t).or_else(|| self.ast.types.as_enum(t))?;
            Some((self.find_attr(tag, AttrKind::NODISCARD)?, tag))
        };
        // The typedef path reads the call's return type as declared
        // (clang `getCallReturnType`): a reference return keeps its
        // typedef there, not in the call's (dereferenced) type.
        let ret = if self.call_returns_reference(x) {
            f.and_then(|f| self.ast.decls.get(f).ty())
                .and_then(|ft| self.sugared_proto(ft))
                .map(|p| p.ret())
        } else {
            Some(t)
        };
        let by_type = || by_tag().or_else(|| ret.and_then(|r| self.typedef_nodiscard(r)));
        // The latest declaration's, an explicit specialization's own
        // included (clang `getUnusedResultAttr` on the most recent one).
        let by_callee = || f.and_then(|f| self.find_attr(self.ast.latest(f), AttrKind::NODISCARD));
        let found = if self.clang_compat >= 22 {
            by_callee().map(|a| (a, None)).or_else(|| by_type().map(|(a, t)| (a, Some(t))))
        } else {
            by_type().map(|(a, t)| (a, Some(t))).or_else(|| by_callee().map(|a| (a, None)))
        };
        if let Some((a, ty)) = found {
            // clang appends the attribute's message
            // ([dcl.attr.nodiscard]/4).
            let attr = *self.ast.attrs.get(a);
            let text = ExprId::from_raw(attr.a).and_then(|m| self.string_msg(m));
            let name = format!("'{}'", self.nodiscard_shown(&attr));
            // clang 22 `warn_unused_return_type`: a nodiscard
            // type is named, under -Wunused-value.
            if let Some(ty) = ty
                && self.clang_compat >= 22
            {
                return Some(self.unused_type_warning("0", ty, name, text, at));
            }
            return Some(match text {
                Some(t) => (DiagId::sema_unused_result_msg, at, vec![name, t]),
                None => (DiagId::sema_unused_result, at, vec![name]),
            });
        }
        // clang `warn_unused_call`: a `pure` / `const` callee
        // whose result is not `void` (WP-182).
        let f = f?;
        for (k, name) in [(AttrKind::PURE, "pure"), (AttrKind::CONST, "const")] {
            if self.find_attr(f, k).is_some() {
                return Some((DiagId::sema_unused_call, at, vec![name.to_owned()]));
            }
        }
        None
    }

    /// The `warn_unused_result` attribute of the first typedef in `t`'s
    /// sugar that has one (clang `getAs<TypedefType>` and `desugar`, in
    /// `getUnusedResultAttr`), with that typedef (WP-1837).
    fn typedef_nodiscard(&self, t: QualType) -> Option<(AttrId, DeclId)> {
        let types = &self.ast.types;
        let mut q = t;
        for _ in 0..256 {
            if let TypeView::Typedef { decl, .. } = types.view(q.ty())
                && let Some(a) = self.find_attr(decl, AttrKind::NODISCARD)
            {
                return Some((a, decl));
            }
            let next = types.desugar_once(q);
            if next.ty() == q.ty() {
                return None;
            }
            q = next;
        }
        None
    }

    /// The name clang gives a `NODISCARD` attribute in the unused-result
    /// warnings: `nodiscard` or `warn_unused_result`, after the scope as
    /// written under clang 22 (`'gnu::warn_unused_result'`,
    /// `'_Clang::warn_unused_result'`).
    pub(crate) fn nodiscard_shown(&self, node: &AttrNode) -> String {
        let canonical = crate::decl_attrs::attr_name(node).unwrap_or("nodiscard");
        if self.clang_compat >= 22
            && node.syntax == kiln_ast::attr::AttrSyntax::Cxx11
            && let Some(&(Some(scope), _)) = self.attr_spellings.get(&node.loc)
        {
            return format!("{}::{canonical}", self.ast.symbols().as_str(scope));
        }
        canonical.to_owned()
    }

    /// A discarded temporary `x` of a nodiscard class, or made by a
    /// nodiscard constructor ([dcl.attr.nodiscard]/4, clang
    /// `warn_unused_constructor`), reported at `loc`. Before clang 22 only
    /// the `[[nodiscard]]` spelling (clang `IsCXX11NoDiscard`) applies.
    fn unused_construct_result(&self, x: ExprId, loc: Loc) -> Option<(DiagId, Loc, Vec<String>)> {
        let n = *self.ast.exprs.get(x);
        let ctor = self.ast.exprs.constructor(x);
        let by_ctor = self.find_attr(ctor, AttrKind::NODISCARD);
        let a = by_ctor.or_else(|| {
            let class = self.ast.types.as_record(n.ty())?;
            self.find_attr(class, AttrKind::NODISCARD)
        })?;
        let class = self.ast.types.as_record(n.ty());
        let attr = *self.ast.attrs.get(a);
        if self.clang_compat < 22 && !attr.is_standard_nodiscard() {
            return None;
        }
        let name = format!("'{}'", self.nodiscard_shown(&attr));
        if by_ctor.is_none()
            && self.clang_compat >= 22
            && let Some(class) = class
        {
            let text = ExprId::from_raw(attr.a).and_then(|m| self.string_msg(m));
            return Some(self.unused_type_warning("1", class, name, text, loc));
        }
        Some(match ExprId::from_raw(attr.a).and_then(|m| self.string_msg(m)) {
            Some(t) => (DiagId::sema_unused_constructor_msg, loc, vec![name, t]),
            None => (DiagId::sema_unused_constructor, loc, vec![name]),
        })
    }

    /// clang `DiagnoseUnusedExprResult` under an explicit cast `x`: a
    /// `NoOp`, constructor or integral conversion of a call or
    /// construction (`static_cast<bool>(s)` calling a nodiscard
    /// conversion function), its implicit casts stripped, is checked as
    /// that call or construction, at the cast.
    fn unused_through_cast(&self, x: ExprId, loc: Loc) -> Option<(DiagId, Loc, Vec<String>)> {
        if !matches!(
            self.ast.exprs.cast_kind(x),
            CastKind::NoOp | CastKind::ConstructorConversion | CastKind::IntegralCast
        ) {
            return None;
        }
        if self.ast.exprs.elided_list_element(x).is_some() {
            // `T{y}` that is `y` itself: clang asks its `InitListExpr`,
            // which only knows the class (WP-6087).
            let class = self.ast.types.as_record(self.ast.exprs.get(x).ty())?;
            let attr = *self.ast.attrs.get(self.find_attr(class, AttrKind::NODISCARD)?);
            let text = ExprId::from_raw(attr.a).and_then(|m| self.string_msg(m));
            let name = format!("'{}'", self.nodiscard_shown(&attr));
            return Some(if self.clang_compat >= 22 {
                self.unused_type_warning("0", class, name, text, loc)
            } else if let Some(text) = text {
                (DiagId::sema_unused_result_msg, loc, vec![name, text])
            } else {
                (DiagId::sema_unused_result, loc, vec![name])
            });
        }
        let inner = self.ignore_imp_casts(self.ast.exprs.operand(x));
        match self.ast.exprs.get(inner).kind() {
            ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr | ExprKind::CXXMemberCallExpr => {
                self.unused_call_result(inner, loc)
            }
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                self.unused_construct_result(inner, loc)
            }
            _ => None,
        }
    }

    /// clang `Expr::getReferencedDeclOfCallee`: the declaration a callee
    /// names, under parens, implicit casts and substituted template
    /// parameters, through `.*` / `->*` (its right operand) and unary
    /// `*`, `&` and `+`.
    pub(crate) fn referenced_decl_of_callee(&self, callee: ExprId) -> Option<DeclId> {
        let ex = &self.ast.exprs;
        let mut e = self.ignore_paren_imp_casts(callee);
        for _ in 0..256 {
            let n = ex.get(e);
            e = match n.kind() {
                ExprKind::SubstNonTypeTemplateParmExpr => {
                    self.ignore_paren_imp_casts(ex.subst_replacement(e))
                }
                ExprKind::BinaryOperator if ex.binary_op(e).is_ptr_mem() => {
                    self.ignore_paren_imp_casts(ex.operands(e)[1])
                }
                ExprKind::UnaryOperator
                    if matches!(
                        ex.unary_op(e),
                        UnaryOp::Deref | UnaryOp::AddrOf | UnaryOp::Plus
                    ) =>
                {
                    self.ignore_paren_imp_casts(ex.operand(e))
                }
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => return Some(ex.decl(e)),
                _ => return None,
            };
        }
        None
    }

    /// True if `e` (under parens) names a function that is already invalid
    /// (an unknown return or parameter type): clang's
    /// `BuildDeclarationNameExpr` makes such a name an error unless it is
    /// resolved as a call's overload set, so taking its address or
    /// converting it is erroneous without a diagnostic of its own
    /// (`&A::f` into a pointer to member, `void (*p)() = k;`; WP-379).
    pub(crate) fn names_invalid_function(&self, e: ExprId) -> bool {
        let x = self.ignore_parens(e);
        self.ast.exprs.get(x).kind() == ExprKind::DeclRefExpr && {
            let d = self.ast.decls.get(self.ast.exprs.decl(x));
            d.kind().is_function() && d.has(DeclFlags::INVALID)
        }
    }

    /// clang `CallExpr::getCallReturnType` is a reference: the callee's
    /// declared result (a call's own type drops the reference).
    fn call_returns_reference(&self, call: ExprId) -> bool {
        self.ast.exprs.get(call).value_category().is_glvalue()
    }

    pub(crate) fn find_attr(&self, d: DeclId, kind: AttrKind) -> Option<AttrId> {
        let own = self.ast.class_keeps_own_attrs(d);
        let mut cur = Some(if own { self.ast.definition(d).unwrap_or(d) } else { d });
        let mut n = 0;
        while let Some(x) = cur {
            if let Some(a) = self
                .ast
                .lists
                .iter::<AttrId>(self.ast.attrs.of_decl(x))
                .find(|&a| self.ast.attrs.get(a).kind == kind)
            {
                return Some(a);
            }
            n += 1;
            if own || n > 4096 {
                break;
            }
            cur = self.ast.prev(x);
        }
        None
    }

    // -- names -------------------------------------------------------------------

    /// An unqualified id-expression `name` that is the callee of a call
    /// (followed by `(`): as [`Sema::act_on_id_expression`], but non-member
    /// functions it names become an `UnresolvedLookupExpr` with ADL
    /// unless argument-dependent lookup is suppressed
    /// (spec/sema-overload.md §2.1–§2.2), and a function it names
    /// directly is marked referenced only by [`Sema::act_on_call`] once
    /// the call is known not to be dependent ([temp.dep.candidate]).
    /// `classified`: the parser classified the name where a declaration
    /// or type-id could begin (clang's `ClassifyName`, which forms the
    /// overload set even of a lone invalid function; else clang's
    /// `CheckDeclInExpr` makes the reference an undiagnosed error).
    pub fn act_on_call_name(&mut self, name: Symbol, loc: Loc, classified: bool) -> ExprId {
        let saved = std::mem::replace(&mut self.classified_call_ref, classified);
        let e = self.act_on_call_name_dn(DeclName::ident(name), loc);
        self.classified_call_ref = saved;
        e
    }

    /// True if `d` is declared directly in a function body (a block-scope
    /// declaration, [basic.scope.block]).
    pub(crate) fn is_block_scope_decl(&self, d: DeclId) -> bool {
        self.ast.decls.get(d).ctx().is_some_and(|c| self.kind_of(c).is_function())
    }

    /// [`Sema::act_on_call_name`] for any unqualified-id (`operator()(x)`
    /// inside a member function names `this->operator()`; WP-121).
    pub fn act_on_call_name_dn(&mut self, name: DeclName, loc: Loc) -> ExprId {
        let saved = std::mem::replace(&mut self.deferring_call_ref, true);
        let e = self.act_on_id_expression_dn(name, loc, None);
        self.deferring_call_ref = saved;
        e
    }

    /// An id-expression naming `name` ([expr.prim.id]), optionally
    /// qualified by the nested-name-specifier `qualifier`, which the
    /// resulting `DeclRefExpr` records as written (clang's
    /// `getQualifier()`; the expression printer shows it).
    pub fn act_on_id_expression(
        &mut self,
        name: Symbol,
        loc: Loc,
        qualifier: Option<crate::using::Qualifier>,
    ) -> ExprId {
        self.act_on_id_expression_dn(DeclName::ident(name), loc, qualifier)
    }

    /// [`Self::act_on_id_expression`], told whether the name is the whole
    /// operand of unary `&` (clang's `isAddressOfOperand`). A qualified
    /// name there that names a non-static member forms no implicit member
    /// access in a lambda, so `&C::m` does not capture `this`
    /// ([expr.prim.id.general]/3, [expr.prim.lambda.capture]/8). The parser
    /// also identifies a qualified callee classified while scanning for
    /// a declaration.
    pub fn act_on_id_expression_in(
        &mut self,
        name: Symbol,
        loc: Loc,
        qualifier: Option<crate::using::Qualifier>,
        address_operand: bool,
        classified_call: bool,
    ) -> ExprId {
        let addr = address_operand && qualifier.is_some();
        let saved = std::mem::replace(&mut self.address_operand, addr);
        let saved_classified = std::mem::replace(&mut self.classified_call_ref, classified_call);
        let e = self.act_on_id_expression(name, loc, qualifier);
        self.classified_call_ref = saved_classified;
        self.address_operand = saved;
        e
    }

    /// The qualifier's begin `b` of the overload-set reference `e` named
    /// at `loc` (clang's `OverloadExpr::getBeginLoc`).
    fn set_overload_begin(&mut self, e: ExprId, begin: Option<Loc>, loc: Loc) {
        if let Some(b) = begin
            && b != loc
        {
            let _ = self.ast.templates.expr_begin.insert(e, b);
        }
    }

    /// clang's `getBeginLoc` of a qualified name is the qualifier's: the
    /// begin `b` of `DeclRefExpr` `e` named at `loc`.
    fn set_qualified_begin(&mut self, e: ExprId, begin: Option<Loc>, loc: Loc) {
        if let Some(b) = begin
            && b != loc
        {
            if self.ast.exprs.get(e).kind() == ExprKind::DeclRefExpr {
                let _ = self.ast.templates.expr_begin.insert(e, b);
            } else if let Some(r) = self.member_refs.get_mut(&e) {
                r.begin = Some(b);
            }
        }
    }

    /// The empty-lookup error for the unqualified `name`: `use of
    /// undeclared 'operator+'` for an operator-, conversion- or
    /// literal-operator-id, `use of undeclared identifier 'f'` otherwise
    /// (clang's `DiagnoseEmptyLookup`).
    pub(crate) fn undeclared_use_id(name: DeclName) -> DiagId {
        use kiln_ast::names::DeclNameKind as K;
        match name.kind() {
            K::Operator | K::Conversion | K::LiteralOperator => DiagId::sema_undeclared_use,
            _ => DiagId::sema_undeclared_var_use,
        }
    }

    /// The replaceable global allocation functions are visible to lookup
    /// without `<new>` ([basic.stc.dynamic.general]/2): declares them
    /// before an unqualified or `::`-qualified lookup of their names.
    fn declare_global_new_delete_for(&mut self, name: DeclName, qualifier: Option<DeclId>) {
        use kiln_ast::names::OverloadedOperator as O;
        if qualifier.is_none_or(|q| q == self.ast.tu)
            && matches!(name.as_operator(), Some(O::New | O::ArrayNew | O::Delete | O::ArrayDelete))
        {
            self.declare_global_new_delete();
        }
    }

    /// Looks up a qualified expression name and carries the namespace
    /// walk to its written-reference row. The namespace lookup records
    /// its lookup-time mark through `lookup_in_dn` in either mode.
    pub(crate) fn lookup_qualified_expr_name(
        &self,
        qualifier: DeclId,
        name: DeclName,
    ) -> (Found, Option<WalkProvenance>) {
        if self.records_written_refs()
            && self.inst.stack.is_empty()
            && matches!(self.kind_of(qualifier), DeclKind::Namespace | DeclKind::TranslationUnit)
        {
            let (found, walk) =
                self.lookup_qualified_walk(qualifier, name, LookupKind::Ordinary, true);
            (found, Some(walk))
        } else {
            (self.lookup_qualified_dn(qualifier, name, LookupKind::Ordinary), None)
        }
    }

    /// [`Sema::act_on_id_expression`] for any unqualified-id: an
    /// identifier, an operator-function-id or a conversion-function-id
    /// ([expr.prim.id.unqual]/1; WP-121).
    pub fn act_on_id_expression_dn(
        &mut self,
        name: DeclName,
        loc: Loc,
        qualifier: Option<crate::using::Qualifier>,
    ) -> ExprId {
        self.act_on_id_expression_dn_impl(name, loc, qualifier, None, None)
    }

    /// [`Sema::act_on_id_expression_dn`] for an id-expression that is the
    /// whole operand of unary `&` when `address_operand` (`&C::operator+`,
    /// `&C::operator int`, and dependent qualified-id substitution).
    pub fn act_on_id_expression_dn_in(
        &mut self,
        name: DeclName,
        loc: Loc,
        qualifier: Option<crate::using::Qualifier>,
        address_operand: bool,
    ) -> ExprId {
        let addr = address_operand && qualifier.is_some();
        let saved = std::mem::replace(&mut self.address_operand, addr);
        let e = self.act_on_id_expression_dn_impl(name, loc, qualifier, None, None);
        self.address_operand = saved;
        e
    }

    /// Re-resolves an unqualified dependent using-declarator reference
    /// ([temp.dep.general]/4, WP-4773) in the instantiated enclosing class
    /// `owner` that declared the `UnresolvedUsingValue`, keeping the result
    /// unqualified (`nns = None`) so nested classes' newly-concrete dependent
    /// bases cannot shadow `owner`'s `using`-declaration.
    pub(crate) fn act_on_id_expression_in_using_owner(
        &mut self,
        name: DeclName,
        loc: Loc,
        owner: DeclId,
    ) -> ExprId {
        self.act_on_id_expression_dn_impl(name, loc, None, Some(owner), None)
    }

    /// Builds an id-expression from an already-instantiated definition-time
    /// found set (`TemplateTables::dependent_member_found`;
    /// `[basic.scope.class]/2`, `[class.mem.general]/7`, `[temp.dep.expr]`,
    /// WP-4869) instead of re-looking up the name in the complete class.
    pub(crate) fn act_on_id_expression_dn_with_found(
        &mut self,
        name: DeclName,
        loc: Loc,
        qualifier: Option<crate::using::Qualifier>,
        using_owner: Option<DeclId>,
        found: Found,
        address_operand: bool,
    ) -> ExprId {
        let addr = address_operand && qualifier.is_some();
        let saved = std::mem::replace(&mut self.address_operand, addr);
        let e = self.act_on_id_expression_dn_impl(name, loc, qualifier, using_owner, Some(found));
        self.address_operand = saved;
        e
    }

    /// Extracts the parallel definition-time found declarations (`found.found`,
    /// falling back to `found.decls` per slot) and records them on
    /// `CXXDependentScopeMemberExpr` `e` (spec/ast.md §8.10; WP-4869).
    pub(crate) fn note_dep_member_found_from(&mut self, e: ExprId, found: &Found) {
        if found.decls.is_empty() {
            return;
        }
        let decls: Vec<DeclId> = found
            .decls
            .iter()
            .enumerate()
            .map(|(i, &d)| found.found.get(i).copied().unwrap_or(d))
            .collect();
        self.ast.note_dependent_member_found(e, &decls);
    }

    /// True when class `rec` is currently being defined (inside its class body
    /// before `}`, i.e. a non-complete-class context of `rec`).
    pub(crate) fn is_being_defined(&self, rec: DeclId) -> bool {
        let first = self.ast.first(rec);
        self.defining.iter().any(|&d| self.ast.first(d) == first)
    }

    /// True when every declaration in `found` is declared directly in `rec`.
    pub(crate) fn found_all_direct_in(&self, rec: DeclId, found: &[DeclId]) -> bool {
        let first = self.ast.first(rec);
        !found.is_empty()
            && found
                .iter()
                .all(|&f| self.ast.semantic_parent(f).is_some_and(|p| self.ast.first(p) == first))
    }

    /// The enclosing class (`CXXRecord`) that declared an
    /// `UnresolvedUsingValue` in `found.decls` (WP-4773).
    pub(crate) fn unresolved_using_owner(&self, found: &Found) -> Option<DeclId> {
        found.decls.iter().find_map(|&x| {
            let x = self.ast.strip_shadow(x);
            (self.kind_of(x) == DeclKind::UnresolvedUsingValue)
                .then(|| self.ast.decls.get(x).ctx())
                .flatten()
                .filter(|&c| self.kind_of(c) == DeclKind::CXXRecord)
        })
    }

    #[allow(clippy::too_many_lines)]
    fn act_on_id_expression_dn_impl(
        &mut self,
        name: DeclName,
        loc: Loc,
        qualifier: Option<crate::using::Qualifier>,
        using_owner: Option<DeclId>,
        pre_found: Option<Found>,
    ) -> ExprId {
        let has_pre_found = pre_found.is_some();
        let classified = std::mem::take(&mut self.classified_call_ref);
        let written = qualifier;
        let nns = qualifier.map(|q| q.nns);
        let begin = qualifier.map(|q| q.loc);
        let qualifier = qualifier.map(|q| q.ctx);
        // An unqualified conversion-function-id naming a dependent type
        // (`operator T()`) is type-dependent ([temp.dep.expr]/3): in a
        // member function it is an implicit `this->operator T`, looked up
        // at instantiation (clang `ActOnDependentIdExpression`).
        if !has_pre_found
            && qualifier.is_none()
            && using_owner.is_none()
            && self.is_dependent_conversion_name(name)
            && self.current_this().is_some()
        {
            return self.builder().dependent_member(None, true, name, false, None, None, loc);
        }
        if !has_pre_found && using_owner.is_none() {
            self.declare_global_new_delete_for(name, qualifier);
        }
        if !has_pre_found {
            match qualifier.or(using_owner) {
                Some(q) => self.declare_implicit_named(q, name),
                None => self.declare_implicit_named_in_scope(name),
            }
        }
        let (found, walk_prov) = match pre_found {
            Some(f) => (f, None),
            None => match (qualifier, using_owner) {
                (Some(q), _) => self.lookup_qualified_expr_name(q, name),
                (None, Some(o)) => (self.lookup_qualified_dn(o, name, LookupKind::Ordinary), None),
                (None, None) if self.records_written_refs() && self.inst.stack.is_empty() => {
                    let (f, p) = self.lookup_name_provenance(name, LookupKind::Ordinary);
                    (f, Some(p))
                }
                (None, None) => (self.lookup_name_dn(name, LookupKind::Ordinary), None),
            },
        };
        let found = if has_pre_found {
            found
        } else {
            self.conversion_template_fallback(found, qualifier.or(using_owner), name, loc)
        };
        if self.diagnose_member_ambiguity(&found, name, loc) {
            return self.recover_err(&[], loc);
        }
        // A builtin whose visible declarations are all invalid
        // redeclarations of it (spec/sema.md §5.4): clang's lookup finds
        // its implicit declaration too.
        if !has_pre_found
            && using_owner.is_none()
            && qualifier.is_none_or(|q| q == self.ast.tu)
            && !found.decls.is_empty()
            && found.decls.iter().all(|&d| {
                self.kind_of(d) == DeclKind::Function
                    && self.ast.decls.get(d).flags().contains(DeclFlags::INVALID)
            })
            && let Some(sym) = name.as_ident()
            && let Some(b) = self.lookup_builtin(sym, loc)
        {
            return self.build_decl_ref(b, loc);
        }
        // ClassifyName diagnoses a qualified singleton's deleted use
        // even when its latest declaration failed the redefinition check.
        if classified
            && qualifier.is_some()
            && let [d] = found.decls[..]
        {
            let d = self.ast.strip_shadow(d);
            if self.kind_of(d) == DeclKind::Function && self.is_recovered_deleted_redeclaration(d) {
                self.diagnose_deleted_use(d, loc);
                return self.recover_err(&[], loc);
            }
        }
        // clang's `CheckDeclInExpr` (`BuildDeclarationNameExpr`): a name
        // whose lookup found only invalid functions (its `resolveKind`
        // keeps one) is an erroneous expression, undiagnosed; a call of
        // it reports nothing. Not an unqualified callee the parser
        // classified (`classified`), which clang's `ClassifyName` makes
        // an overload set without the check: the call is resolved
        // against the invalid function (WP-288).
        let checked = !(self.deferring_call_ref && classified);
        if checked
            && !found.decls.is_empty()
            && found.decls.iter().all(|&d| {
                let d = self.ast.strip_shadow(d);
                self.kind_of(d) == DeclKind::Function && self.is_invalid_candidate(d)
            })
        {
            return self.recover_err(&[], loc);
        }
        let Some(&d) = found.decls.first() else {
            // A builtin is declared in the global namespace on first use,
            // so `::__builtin_memmove` names it too (clang).
            if !has_pre_found
                && using_owner.is_none()
                && qualifier.is_none_or(|q| q == self.ast.tu)
                && let Some(sym) = name.as_ident()
                && let Some(b) = self.lookup_builtin(sym, loc)
            {
                let e = self.build_decl_ref(b, loc);
                self.set_qualified_begin(e, begin, loc);
                return e;
            }
            if !has_pre_found
                && qualifier.is_none()
                && using_owner.is_none()
                && self.deferring_call_ref
                && Self::undeclared_use_id(name) == DiagId::sema_undeclared_use
            {
                // `operator<=>(a, b)` with nothing visible: argument-
                // dependent lookup at the call, or at instantiation when
                // an argument is dependent ([basic.lookup.argdep]/1,
                // [temp.dep.candidate]), like an undeclared identifier.
                return self.act_on_undeclared_call_name_dn(name, loc);
            }
            // `D::x` with `D` the current instantiation and nothing found:
            // a member of an unknown specialization when `D` has a
            // dependent base ([temp.dep.type]/6, [temp.dep.expr]/3;
            // clang's `wasNotFoundInCurrentInstantiation`), looked up again
            // at instantiation (libc++ test support's
            // `return (UnwrapAdaptor::c);`), as is `E::x` with `E` an
            // opaque member enumeration of a class template.
            if !has_pre_found
                && let (Some(ctx), Some(nns), Some(b)) = (qualifier, nns, begin)
                && matches!(self.kind_of(ctx), DeclKind::CXXRecord | DeclKind::Enum)
                && let Some(n) =
                    self.unknown_specialization_nns(crate::using::Qualifier { ctx, nns, loc: b })
            {
                return self.act_dependent_scope_ref(n, name, None, b, loc);
            }
            // A declaration that is reachable but not visible: clang's
            // missing-import error, then the name is used as found
            // ([module.reach], spec/modules.md §5).
            if !has_pre_found
                && using_owner.is_none()
                && let Some(f) = self.module_hidden_lookup(name, qualifier, LookupKind::Ordinary)
            {
                self.module_diagnose_hidden(&f, name, loc);
                self.modules_see_hidden(true);
                let e = self.act_on_id_expression_dn(name, loc, written);
                self.modules_see_hidden(false);
                return e;
            }
            let text = self.decl_name_str(name);
            if let Some(q) = qualifier {
                // clang reports it through delayed typo correction, at the
                // end of the full-expression.
                let msg =
                    self.diag(DiagId::sema_no_member, loc).arg(text).arg(self.qualifier_desc(q));
                let e = self.recover_err(&[], loc);
                let e = self.mark_expr_error(e);
                self.emit_delayed_typo(msg, e);
                self.note_expr_walk_prov(e, walk_prov);
                return e;
            }
            let msg = self.diag(Self::undeclared_use_id(name), loc).arg(text);
            let e = self.recover_err(&[], loc);
            let e = self.mark_expr_error(e);
            if self.clang_compat < 22 {
                // clang 19's `TypoExpr`: reported at the end of the
                // full-expression or where the parser gives up on it
                // (`f(u 8, x)` skips to the `)`, WP-420).
                self.emit_delayed_typo(msg, e);
            } else {
                // clang 22: the range of the name.
                let end = self.token_end(loc).unwrap_or(loc);
                self.emit(msg.range(kiln_source::Span::new(loc, end)));
            }
            return e;
        };
        if found.decls.len() > 1
            && found.decls.iter().any(|&x| self.kind_of(x) == DeclKind::UnresolvedUsingValue)
            && !self.is_ambiguous_lookup(&found)
        {
            // A dependent using-declarator beside the class's own
            // overloads (`using T::f; int f(char);` or `using T::x; using
            // U::x;`): one overload set, resolved at instantiation, like a
            // lone one (below). Mixed with a non-overloadable declaration
            // (`using typename T::In; using U::In;` or `using T::x; int x;`)
            // it is ambiguous and diagnosed below.
            let e = self.builder().dependent_member(None, true, name, false, nns, None, loc);
            if qualifier.is_none()
                && let Some(owner) = self.unresolved_using_owner(&found)
            {
                self.ast.note_dependent_using_owner(e, owner);
            }
            self.note_dep_member_found_from(e, &found);
            self.set_overload_begin(e, begin, loc);
            return e;
        }
        // clang `LookupResult::resolveKind`: an invalid function template
        // (one declared with a parameter type that names no type) is
        // ignored beside other declarations, so `t3` naming an invalid
        // template and a valid function is that function (WP-308).
        let bad = |s: &Self, x: DeclId| {
            s.kind_of(x) == DeclKind::FunctionTemplate && s.ast.decls.get(x).has(DeclFlags::INVALID)
        };
        let mut found = found;
        let mut d = d;
        if found.decls.len() > 1 && found.decls.iter().any(|&x| !bad(self, x)) {
            let keep: Vec<bool> = found.decls.iter().map(|&x| !bad(self, x)).collect();
            if keep.contains(&false) {
                let mut k = keep.iter();
                found.decls.retain(|_| k.next().copied().unwrap_or(true));
                if found.found.len() == keep.len() {
                    let mut k = keep.iter();
                    found.found.retain(|_| k.next().copied().unwrap_or(true));
                }
                d = found.decls[0];
            }
        }
        // A function template declared at file scope with a builtin's name
        // (`template<class D, class S> void *__builtin_memmove(D*, S*,
        // size_t)`) does not redeclare the builtin: clang's redeclaration
        // lookup creates the builtin in the translation unit first
        // (`HandleDeclarator`'s `CreateBuiltins`), so both are candidates
        // and the builtin wins a tie as a non-template ([over.match.best]/2.4;
        // spec/sema.md §5.4).
        if qualifier.is_none_or(|q| q == self.ast.tu)
            && found.naming.is_none()
            && found.decls.iter().any(|&x| self.kind_of(x) == DeclKind::FunctionTemplate)
            && found.decls.iter().all(|&x| {
                matches!(self.kind_of(x), DeclKind::FunctionTemplate | DeclKind::Function)
                    && self.ast.decls.builtin_id(x).is_none()
                    && self.ast.decls.get(x).ctx().map(|c| self.ast.redecl_context(c))
                        == Some(self.ast.tu)
            })
            && let Some(sym) = name.as_ident()
            && let Some(b) = self.lookup_builtin(sym, loc)
        {
            found.decls.push(b);
            if !found.found.is_empty() {
                found.found.push(b);
            }
        }
        let any_tmpl = found.decls.iter().any(|&x| self.kind_of(x) == DeclKind::FunctionTemplate);
        if any_tmpl
            && found.decls.iter().all(|&x| {
                let k = self.kind_of(x);
                k == DeclKind::FunctionTemplate || k.is_function()
            })
        {
            // A name of a function template without `<` ([temp.arg.explicit]/4):
            // an overload set resolved at the call (clang's
            // `UnresolvedLookupExpr`; deduction is WP-071).
            if found.naming.is_some()
                && !self.address_operand
                && found.decls.iter().any(|&x| self.member_via_dependent_base(x))
                && let Some((this_ty, _)) = self.this_class()
            {
                return self.dependent_implicit_set(this_ty, &found.decls, name, nns, loc);
            }
            if found.naming.is_some() {
                // A member template: the member overload set (an
                // implicit `this->` for instance members).
                let valid = found.decls.clone();
                let e = self.overload_name_ref(name, &found, &valid, qualifier.is_none(), nns, loc);
                self.set_overload_begin(e, begin, loc);
                return e;
            }
            // ADL only for a name followed by `(` ([basic.lookup.argdep]/1:
            // `(f)(x)` suppresses it; clang `UseArgumentDependentLookup`).
            let adl = self.call_uses_adl(&found.decls, qualifier.is_none());
            let e = self.builder().unresolved_lookup(
                name,
                &lookup_set_order(&found.decls, qualifier.is_none()),
                adl,
                nns,
                None,
                loc,
            );
            // What lookup found for each element (spec/ast.md §8.8).
            self.ast.note_unresolved_found(e, &lookup_set_order(&found.found, qualifier.is_none()));
            if found.decls.len() > 1 {
                // [basic.link]/14: the id-expression names every function
                // template in the set (WP-1819).
                self.module_note_overload_set(&found.decls, loc);
            }
            self.set_overload_begin(e, begin, loc);
            self.note_expr_walk_prov(e, walk_prov);
            return e;
        }
        let fns = found.decls.iter().all(|&x| self.ast.decls.get(x).kind().is_function());
        // An invalid redeclaration is not a separate overload: clang's
        // `resolveKind` ignores an invalid declaration unless it is the
        // only one left (redeclarations of an invalid function are
        // invalid and off its chain, WP-288).
        let mut valid: Vec<DeclId> =
            found.decls.iter().copied().filter(|&x| !self.is_invalid_candidate(x)).collect();
        if fns && valid.is_empty() {
            valid.extend(found.decls.last().copied());
        }
        // `&N::f` stays the qualified name, not `this->N::f`: an address-of
        // operand forms no implicit member access ([expr.unary.op]/3), so a
        // single member forms a pointer to member without touching `this` and
        // an overload set is resolved against the target type ([over.over])
        // even when `N` turns out unrelated to the instantiated class (WP-715).
        let addr_qualified = self.address_operand && nns.is_some();
        if fns
            && !addr_qualified
            && found.naming.is_some()
            && valid.iter().any(|&x| self.member_via_dependent_base(x))
            && let Some((this_ty, _)) = self.this_class()
        {
            let e = self.dependent_implicit_set(this_ty, &valid, name, nns, loc);
            if let [d] = valid[..] {
                self.note_qualified_dependent_member(e, d, nns);
            }
            self.set_overload_begin(e, begin, loc);
            return e;
        }
        if fns && (valid.len() > 1 || self.call_uses_adl(&valid, qualifier.is_none())) {
            let e = self.overload_name_ref(name, &found, &valid, qualifier.is_none(), nns, loc);
            self.set_overload_begin(e, begin, loc);
            self.note_expr_walk_prov(e, walk_prov);
            return e;
        }
        if fns && valid.len() == 1 {
            d = valid[0];
        } else if found.decls.len() > 1 && valid.len() <= 1 {
            // Likewise for other entities: `const int c = 1; const c = 2;`
            // names the valid `c`, `y; y;` the last `y` (silently).
            d = valid.first().or(found.decls.last()).copied().unwrap_or(d);
        } else if found.decls.len() > 1 {
            // Distinct entities found via using-directives ([namespace.udir]/6).
            self.diagnose_ambiguous_reference(name, &found.decls, qualifier.is_none(), loc);
            let e = self.recover_err(&[], loc);
            self.note_expr_walk_prov(e, walk_prov.filter(|p| p.qualified.is_some()));
            return e;
        }
        if self.kind_of(d) == DeclKind::UnresolvedUsingIfExists {
            self.diag_unresolved_using(d, loc);
            return self.recover_err(&[], loc);
        }
        if self.kind_of(d) == DeclKind::UnresolvedUsingValue && self.is_block_scope_decl(d) {
            // A local named by a dependent block-scope using-declarator
            // (`using E<T>::a; ... a`): a dependent name looked up again
            // in the instantiation (clang's `UnresolvedLookupExpr` over
            // the `UnresolvedUsingValueDecl`, without ADL).
            return self.builder().unresolved_lookup_in(name, &[d], false, nns, None, true, loc);
        }
        if self.kind_of(d) == DeclKind::UnresolvedUsingValue {
            // A member named by a dependent using-declarator: an implicit
            // `this->name` (or `Class::name`) resolved at instantiation
            // (clang's UnresolvedLookupExpr over the
            // UnresolvedUsingValueDecl). It begins at the written name
            // or its qualifier (spec/ast.md §21).
            let e = self.builder().dependent_member(None, true, name, false, nns, None, loc);
            if qualifier.is_none()
                && let Some(owner) =
                    self.ast.decls.get(d).ctx().filter(|&c| self.kind_of(c) == DeclKind::CXXRecord)
            {
                self.ast.note_dependent_using_owner(e, owner);
            }
            self.ast.note_dependent_member_found(e, &[d]);
            self.set_overload_begin(e, begin, loc);
            return e;
        }
        if let Some(naming) = found.naming {
            // [class.access.base]/5: the object is `*this` for an implicit
            // member access, also one through a dependent base (an implicit
            // `this->Q::name`, [temp.dep.type]/6) whose check is replayed in
            // the instantiation with `*this`'s instantiated class.
            // `&C::m` names the member without an object
            // ([expr.unary.op]/3): [class.protected] then requires the
            // naming class to be the context's class or derived from it.
            let object = if !self.is_instance_member(d) || (self.address_operand && nns.is_some()) {
                None
            } else if self.member_via_dependent_base(d) {
                self.this_class().map(|(_, c)| c)
            } else {
                self.implicit_object_class(d)
            };
            let via = found.found.first().copied().unwrap_or(d);
            self.check_member_access(via, naming, object, loc);
        }
        if self.is_class_member_ref(d) {
            if !(self.address_operand && nns.is_some())
                && self.member_via_dependent_base(d)
                && let Some((this_ty, _)) = self.this_class()
            {
                let e = self.dependent_implicit_member(this_ty, name, nns, loc);
                self.note_qualified_dependent_member(e, d, nns);
                self.set_qualified_begin(e, begin, loc);
                return e;
            }
            let e = self.implicit_member_ref(d, loc, found.shadow(0), nns);
            self.set_qualified_begin(e, begin, loc);
            if let Some(naming) = found.naming {
                self.note_last_naming(e, naming);
            }
            return e;
        }
        // clang 22 reports a TU-local enumerator at the qualified name's
        // first token (`modules/exposure.rs`).
        self.modules.qualified_use_begin = begin.filter(|&b| b != loc);
        let e = self.build_decl_ref_qualified(d, loc, found.shadow(0), nns);
        self.modules.qualified_use_begin = None;
        self.set_qualified_begin(e, begin, loc);
        self.note_function_name_use(d, e, loc, qualifier.is_none());
        if let Some(naming) = found.naming {
            self.note_last_naming(e, naming);
        }
        if self.kind_of(d).is_function() || self.is_ns_anon_indirect(d) || qualifier.is_some() {
            self.note_expr_walk_prov(e, walk_prov);
        }
        e
    }

    /// [basic.lookup.argdep]/1–3: every declaration in `decls` is a
    /// non-member function or function template, neither a block-scope
    /// function declaration nor an implicit builtin (spec/sema-overload.md
    /// §2.2, clang `UseArgumentDependentLookup`).
    pub(crate) fn decls_allow_adl(&self, decls: &[DeclId]) -> bool {
        decls.iter().all(|&d| {
            let t = self.ast.strip_shadow(d);
            matches!(self.kind_of(t), DeclKind::Function | DeclKind::FunctionTemplate)
                && self.ast.decls.builtin_id(t).is_none()
                && !self
                    .ast
                    .decls
                    .lexical_ctx(t)
                    .is_some_and(|l| self.ast.decls.get(l).kind().is_function())
                && !self
                    .ast
                    .decls
                    .get(t)
                    .ctx()
                    .is_some_and(|c| crate::overload::adl::is_class_kind(self.kind_of(c)))
        })
    }

    /// [basic.lookup.argdep]/1–3 for the callee of a call being built by
    /// [`Sema::act_on_call_name`]: an `unqualified` name whose lookup
    /// found only non-member functions (or function templates), none of
    /// them a block-scope declaration or an implicit builtin
    /// (spec/sema-overload.md §2.2, clang `UseArgumentDependentLookup`).
    #[inline(never)]
    pub(crate) fn call_uses_adl(&self, decls: &[DeclId], unqualified: bool) -> bool {
        !self.is_c()
            && unqualified
            && self.deferring_call_ref
            && !decls.is_empty()
            && self.decls_allow_adl(decls)
    }

    /// [basic.lookup.argdep]/1–3 for an unqualified, unparenthesized
    /// function or operator template-id callee whose ordinary lookup found
    /// `decls` (with member naming class `naming`, if any): ADL applies
    /// when ordinary lookup found nothing ([temp.names]/3, P0846) or only
    /// declarations allowed by [`Self::decls_allow_adl`] (not a class
    /// member, block-scope function declaration, builtin, or non-function).
    pub(crate) fn template_id_uses_adl(&self, decls: &[DeclId], naming: Option<DeclId>) -> bool {
        !self.is_c() && (decls.is_empty() || (naming.is_none() && self.decls_allow_adl(decls)))
    }

    /// The `UnresolvedLookupExpr` for an id-expression naming the
    /// functions `valid` (the non-invalid decls of `found`): overload
    /// resolution happens at the call (spec/sema-overload.md §2.1).
    /// Unqualified results are listed newest first (§2.1, candidate
    /// order). `None` after diagnosing an unsupported form.
    #[inline(never)]
    pub(crate) fn overload_name_ref(
        &mut self,
        name: DeclName,
        found: &Found,
        valid: &[DeclId],
        unqualified: bool,
        nns: Option<kiln_ast::NnsId>,
        loc: Loc,
    ) -> ExprId {
        if let Some(e) = self.implicit_member_overload(name, found, valid, nns, loc) {
            return e;
        }
        let adl = found.naming.is_none() && self.call_uses_adl(valid, unqualified);
        let mut decls: Vec<DeclId> = Vec::with_capacity(valid.len());
        let mut via: Vec<DeclId> = Vec::with_capacity(valid.len());
        for (i, &d) in found.decls.iter().enumerate() {
            if valid.contains(&d) {
                decls.push(d);
                via.push(found.found.get(i).copied().unwrap_or(d));
            }
        }
        if unqualified && found.naming.is_none() {
            decls.reverse();
            via.reverse();
        }
        self.build_overload_ref(name, &decls, &via, found.naming, adl, nns, loc)
    }

    /// An overloaded member name used with an implicit object
    /// ([class.mfct.non.static]/2, [over.match.call]/2.2): `this->f` where
    /// `this` may be used and its class is (derived from) the members'
    /// class (spec/sema-overload.md §2.3). Without such a `this` the set
    /// stays an `UnresolvedLookupExpr`, and a non-static winner is "call
    /// to non-static member function without an object argument".
    fn implicit_member_overload(
        &mut self,
        name: DeclName,
        found: &Found,
        valid: &[DeclId],
        nns: Option<kiln_ast::NnsId>,
        loc: Loc,
    ) -> Option<ExprId> {
        // `&C::f` naming a qualified overload set forms a pointer to member
        // ([expr.unary.op]/3), never an implicit `this->C::f` (which would
        // capture `this` in a lambda or trigger a static member function
        // declaration's `this` watch, [expr.prim.this]/3).
        if self.address_operand && nns.is_some() {
            return None;
        }
        let instance = |s: &Self, d: DeclId| {
            let d = if s.kind_of(d) == DeclKind::FunctionTemplate {
                s.pattern_of(d).unwrap_or(d)
            } else {
                d
            };
            s.is_instance_member(d)
        };
        let &first = valid.iter().find(|&&d| instance(self, d))?;
        let first = if self.kind_of(first) == DeclKind::FunctionTemplate {
            self.pattern_of(first).unwrap_or(first)
        } else {
            first
        };
        let Some(class) = self.implicit_object_class(first) else {
            // A base on the way to the members' class is dependent: the
            // call is resolved at instantiation. Not for `&N::f`, which
            // stays the qualified set (WP-715).
            if self.address_operand && nns.is_some() {
                return None;
            }
            let this_ty = self.dependent_implicit_this(first)?;
            // With a static candidate too, `this` is captured only if
            // an instance member wins at instantiation.
            return Some(self.dependent_implicit_set(this_ty, valid, name, nns, loc));
        };
        let (this_ty, _) = self.this_class()?;
        let mut decls = Vec::with_capacity(valid.len());
        let mut via = Vec::with_capacity(valid.len());
        for (i, &d) in found.decls.iter().enumerate() {
            if valid.contains(&d) {
                decls.push(d);
                via.push(found.found.get(i).copied().unwrap_or(d));
            }
        }
        // With a static candidate too, `this` is captured only once the
        // call names an instance member (`finish_member_winner`).
        let all_instance =
            decls.iter().all(|&d| self.is_instance_member(self.templated_or_self(d)));
        let obj_ty = self.ast.types.pointee(this_ty).unwrap_or(QualType::ERROR);
        if all_instance {
            self.note_this_use(loc);
        }
        let this = self.build_this(this_ty, true, loc);
        if self.ast.types.is_dependent(obj_ty) {
            // [temp.dep.expr]/3: `this` is type-dependent in a member of a
            // class template, so the call of an overloaded member through
            // it is resolved at instantiation, as `this->f(…)` is
            // (`try_dependent_member_q`). Overloads that differ only in a
            // dependent `enable_if_t<…, int> = 0` cannot be told apart
            // before then (libc++ `__shared_ptr_emplace`).
            // [temp.dep.type]: an unqualified name found in a non-dependent
            // base class binds to that base at definition time and must not
            // re-lookup into dependent bases at instantiation (WP-4802).
            let b = conv::decay_dependent(self, this);
            let e = self.builder().dependent_member(Some(b), true, name, false, nns, None, loc);
            if nns.is_none()
                && let Some(owner) = self.bound_non_dependent_base_owner(class, &via)
            {
                self.ast.note_dependent_using_owner(e, owner);
            }
            if self.is_being_defined(class) && self.found_all_direct_in(class, &via) {
                self.ast.note_dependent_member_found(e, &via);
            }
            return Some(e);
        }
        let set = crate::overload::OvlMember {
            name,
            decls,
            found: via,
            naming: found.naming.unwrap_or(class),
            obj_ty,
            def: class,
            base: this,
            arrow: true,
            nns,
            implicit: true,
            targs: None,
        };
        Some(self.build_member_overload(set, loc))
    }

    /// A `DeclRefExpr` naming the value `d`.
    pub fn build_decl_ref(&mut self, d: DeclId, loc: Loc) -> ExprId {
        self.build_decl_ref_via(d, loc, None)
    }

    /// A `DeclRefExpr` naming the value `d`, found through the
    /// using-shadow `shadow` when that is set (clang's `FoundDecl`).
    pub fn build_decl_ref_via(&mut self, d: DeclId, loc: Loc, shadow: Option<DeclId>) -> ExprId {
        self.build_decl_ref_qualified(d, loc, shadow, None)
    }

    /// A `DeclRefExpr` naming the value `d`, found through `shadow`, with
    /// the nested-name-specifier `nns` as written (`N::x`, `A<int>::y`,
    /// `::z`).
    pub fn build_decl_ref_qualified(
        &mut self,
        d: DeclId,
        loc: Loc,
        shadow: Option<DeclId>,
        nns: Option<kiln_ast::ids::NnsId>,
    ) -> ExprId {
        let extra = (shadow.is_some() || nns.is_some()).then_some(kiln_ast::expr::DeclRefExtra {
            qualifier: nns,
            template_args: None,
            found_decl: shadow,
        });
        self.build_decl_ref_extra(d, loc, extra)
    }

    /// [`Self::build_decl_ref_via`] with the side record `extra` (a
    /// variable template specialization records the template as its
    /// found decl and the arguments as written; a qualified name its
    /// nested-name-specifier).
    #[allow(
        clippy::too_many_lines,
        reason = "the 074/087 use checks and the 070b variable-template record meet here"
    )]
    pub(crate) fn build_decl_ref_extra(
        &mut self,
        d: DeclId,
        loc: Loc,
        extra: Option<kiln_ast::expr::DeclRefExtra>,
    ) -> ExprId {
        // A variable template specialization records its template as the
        // found decl, which is no using-shadow.
        let shadow = extra.and_then(|x| x.found_decl).filter(|&f| {
            extra.is_some_and(|x| x.template_args.is_none())
                || self.kind_of(f) != DeclKind::VarTemplate
        });
        let n = *self.ast.decls.get(d);
        match n.kind() {
            // [dcl.struct.bind]/1: a binding is not usable before its
            // decomposition is initialized.
            DeclKind::Binding if n.has(DeclFlags::INVALID) => return self.recover_err(&[], loc),
            DeclKind::Binding if n.ty().is_none() => {
                let msg =
                    self.diag(DiagId::sema_binding_in_own_initializer, loc).arg(self.decl_name(d));
                self.emit(msg);
                return self.recover_err(&[], loc);
            }
            // A local variable named before it has an initializer (in its
            // own initializer, or declared without one) arms the
            // uninitialized-values analysis of the body.
            DeclKind::Var => self.note_uninit_var(d),
            DeclKind::ParmVar
            | DeclKind::Binding
            | DeclKind::Function
            | DeclKind::EnumConstant
            | DeclKind::NonTypeTemplateParm
            | DeclKind::ContractResultName => {}
            DeclKind::IndirectField
                if self
                    .ast
                    .lists
                    .iter::<DeclId>(self.ast.indirect_field_chain(d))
                    .next()
                    .map(|h| self.kind_of(h))
                    == Some(DeclKind::Var) =>
            {
                return self.anonymous_member_ref(d, loc);
            }
            DeclKind::CXXMethod if self.is_static_method(d) => {}
            _ if self.is_class_member_ref(d) => {
                return self.implicit_member_ref(d, loc, shadow, extra.and_then(|x| x.qualifier));
            }
            // [temp.names]/1: a template is named with arguments in an
            // expression (clang's `diagnoseMissingTemplateArguments`): a
            // class or alias template or a template template parameter
            // that the parser took as an id-expression (no `(` or `{`
            // follows) as well.
            DeclKind::VarTemplate
            | DeclKind::Concept
            | DeclKind::ClassTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::TemplateTemplateParm => {
                let what = match n.kind() {
                    DeclKind::Concept => "concept",
                    DeclKind::VarTemplate => "variable template",
                    DeclKind::ClassTemplate => "class template",
                    DeclKind::TypeAliasTemplate => "alias template",
                    _ => "template template parameter",
                };
                self.missing_template_args(d, what, extra.and_then(|x| x.qualifier), loc);
                return self.recover_unusable_decl(&[], loc, shadow.unwrap_or(d));
            }
            // [expr.prim.id.unqual]/1: a namespace (or a namespace alias,
            // printed as the namespace it names) is no expression (clang's
            // `err_unexpected_namespace`).
            DeclKind::Namespace | DeclKind::NamespaceAlias => {
                let ns = self.ast.resolve_alias(d);
                let msg = self
                    .diag(DiagId::sema_unexpected_namespace_name, loc)
                    .arg(format!("'{}'", self.decl_name(ns)));
                self.emit(msg);
                return self.recover_unusable_decl(&[], loc, shadow.unwrap_or(d));
            }
            k if crate::lookup::is_type_kind(k) => {
                let msg = self
                    .diag(DiagId::sema_ref_non_value, loc)
                    .arg(format!("'{}'", self.decl_name(d)));
                self.emit(msg);
                return self.recover_unusable_decl(&[], loc, shadow.unwrap_or(d));
            }
            // [expr.prim.id.unqual]/3: an id-expression names a value;
            // anything else lookup can find is not one (clang's
            // `CheckDeclInExpr`: `err_ref_non_value` with the declaration).
            _ => {
                let note = self.diag(DiagId::note_declared_at, n.loc());
                let msg = self
                    .diag(DiagId::sema_ref_non_value, loc)
                    .arg(format!("'{}'", self.decl_name(d)))
                    .with_note(note);
                self.emit(msg);
                return self.recover_unusable_decl(&[], loc, shadow.unwrap_or(d));
            }
        }
        // A reference to a function already invalid (its body failed to
        // instantiate, diagnosed then) is erroneous with no diagnostic of
        // its own (clang's `BuildDeclarationNameExpr`).
        // A function invalid only for an invalid parameter is named as
        // usual (clang resolves its calls through an overload set).
        if n.kind().is_function() && n.has(DeclFlags::INVALID) && !self.invalid_by_param(d) {
            return self.recover_err(&[], loc);
        }
        // clang `DiagnoseUseOfDecl`: the constraints are checked before
        // the return type is deduced, so a function whose constraints are
        // not satisfied never instantiates its body ([temp.inst]/5;
        // `A<T>::r()` for `static auto r() requires false`).
        if matches!(n.kind(), DeclKind::Function | DeclKind::CXXMethod)
            && ((!self.is_class_member_ref(d) && self.diagnose_unsatisfied_use(d, loc))
                || self.check_undeduced_use(d, loc))
        {
            return self.recover_err(&[], loc);
        }
        // clang `BuildDeclarationNameExpr`: "Only create DeclRefExpr's for
        // valid Decl's" (an invalid variable's uses raise no more errors).
        if matches!(n.kind(), DeclKind::Var | DeclKind::ParmVar) && n.has(DeclFlags::INVALID) {
            // A variable whose initializer an earlier unit of an
            // evaluation session instantiated and left invalid: the
            // reference reaches its record, so the diagnostics that
            // explain the error are replayed (spec/eval-session.md §5.1,
            // WP-2451).
            if self.eval_replay.is_some() {
                self.sess_reach_at(&crate::session::Key::Init(self.ast.first(d)), loc);
            }
            return self.recover_err(&[], loc);
        }
        self.check_sve_use(d, loc);
        // clang `DiagnoseUseOfDecl` -> `checkTypeSupport`, then "Only
        // create DeclRefExpr's for valid Decl's" (WP-1804).
        if self.check_long_double_use(d, loc) {
            return self.recover_err(&[], loc);
        }
        self.c_check_static_in_inline(d, loc);
        // [dcl.spec.auto.general]/11: a placeholder variable's type is
        // not known inside its own initializer.
        if n.kind() == DeclKind::Var
            && !n.has(DeclFlags::INVALID)
            && let Some(t) = n.ty()
            && self.contains_undeduced_auto(t)
            && !self.undeduced_var_spec_use_19(d)
        {
            let msg = match self.auto_expl_spec_in_own_init(d, loc) {
                Some(m) => m,
                None => self
                    .diag(DiagId::sema_auto_var_in_own_initializer, loc)
                    .arg(self.decl_name(d))
                    .arg(self.ty_arg(t)),
            };
            self.emit(msg);
            self.invalidate(d);
            return self.recover_err(&[], loc);
        }
        // The exception specification is part of the type ([dcl.fct]/14):
        // resolved before the reference takes it (clang's
        // `DiagnoseUseOfDecl`).
        if matches!(n.kind(), DeclKind::Function | DeclKind::CXXMethod) {
            self.resolve_exc_for_type(d, loc);
        }
        // Re-read: `check_undeduced_use` may have deduced the return type.
        let mut declared = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
        // A pack names its pattern ([temp.variadic]/5): `Ts... x` gives `x`
        // the type `Ts`.
        if let TypeView::PackExpansion { pattern, .. } = self.ast.types.view(declared.ty()) {
            declared = pattern;
        }
        let ty = if self.ast.decls.builtin_id(d).is_some() {
            QualType::BUILTIN_FN
        } else if matches!(n.kind(), DeclKind::Function | DeclKind::CXXMethod)
            && self.undeduced_dependent_use(d)
        {
            QualType::DEPENDENT
        } else if n.kind() == DeclKind::NonTypeTemplateParm
            && self.ast.types.as_record(declared).is_some()
        {
            // [temp.param]/8: an lvalue of type `const T`.
            self.ast.types.qualify(declared, kiln_ast::types::Quals::CONST)
        } else if n.kind() == DeclKind::NonTypeTemplateParm
            && let Some((name, _)) = self.undeduced_ctad(declared)
        {
            // `template<C V>` of a class template `C`: the type is
            // deduced per argument, so a use is type-dependent (clang's
            // dependent `DeducedTemplateSpecializationType`, WP-3710).
            let dep =
                self.ast.types.deduced_template_specialization(name, Some(QualType::DEPENDENT));
            QualType::new(dep.ty(), dep.quals_bits() | declared.quals_bits())
        } else if n.kind() == DeclKind::EnumConstant
            && let Some(t) = self.enumerator_pre_brace_type(d)
        {
            self.c_enumerator_type(d, declared, t)
        } else if n.kind() == DeclKind::EnumConstant && self.is_c() {
            self.c_enumerator_type(d, declared, declared)
        } else if n.kind() == DeclKind::NonTypeTemplateParm
            && self.placeholder_keyword(declared).is_some()
        {
            // `template<auto& R>`: the placeholder is deduced per
            // argument, so a use is type-dependent (clang's dependent
            // `AutoType`).
            let t = self.dependent_auto(declared);
            self.non_reference(t)
        } else {
            self.non_reference(declared)
        };
        let defer = self.deferring_call_ref
            && n.kind() == DeclKind::Function
            && self.ast.decls.builtin_id(d).is_none();
        if !defer {
            self.ast.decls.set_flags(d, DeclFlags::REFERENCED);
        }
        // clang `BuildDeclRefExpr` decides a reference's non-odr-use
        // before `MarkDeclRefReferenced` instantiates its definition: a
        // reference whose initializer this naming instantiates stays an
        // odr-use (`ref_odr_at_build`).
        let ref_init_missing =
            n.kind() == DeclKind::Var && self.odr_ref_initializer_missing(d, declared);
        if n.kind() == DeclKind::Var {
            self.note_var_referenced(d, loc);
        } else {
            self.note_imported_used_fn(d);
        }
        if matches!(n.kind(), DeclKind::Var | DeclKind::ParmVar) {
            self.count_var_ref(d);
        }
        self.diagnose_deprecated(d, loc);
        if n.kind() == DeclKind::Function {
            self.diagnose_main_use(d, loc);
        }
        let nou = if self.unevaluated > 0 { NonOdrUse::Unevaluated } else { NonOdrUse::None };
        // [expr.prim.id.unqual]/3: naming a variable captured by an
        // enclosing lambda (spec/sema-lambda.md §3).
        let (ty, flags) = match n.kind() {
            DeclKind::Var | DeclKind::ParmVar | DeclKind::ContractResultName => {
                match self.capture_at_decl_ref(d, loc) {
                    Some(t) => (t, ExprFlags::REFERS_TO_ENCLOSING),
                    None => (ty, ExprFlags::NONE),
                }
            }
            // clang 19 keeps a captured binding's own type (its
            // `getCapturedDeclRefType` adjusts variables only); clang 22
            // follows [expr.prim.id.unqual]/3 for bindings too (`const`
            // inside a non-mutable lambda that copies it).
            DeclKind::Binding => match self.capture_at_decl_ref(d, loc) {
                Some(t) if self.clang_compat >= 22 => (t, ExprFlags::REFERS_TO_ENCLOSING),
                Some(_) => (ty, ExprFlags::REFERS_TO_ENCLOSING),
                None => (ty, ExprFlags::NONE),
            },
            _ => (ty, ExprFlags::NONE),
        };
        // [expr.prim.id.unqual]/6-7: const in a contract predicate.
        let ty = if self.contract_ctx.is_empty() {
            ty
        } else {
            self.contract_constify(d, ty, flags == ExprFlags::REFERS_TO_ENCLOSING)
        };
        if let Some(targs) = extra.and_then(|r| r.template_args) {
            self.note_folded_template_args(targs, loc);
        }
        let e = self.builder().decl_ref(d, ty, loc, extra, nou, flags);
        // A specialization named with an unexpanded pack in the written
        // template arguments or the qualifier holds the pack (clang's
        // `computeDependence(DeclRefExpr *)`); its own arguments show it no
        // more when they are the values of an alias (WP-5845, WP-6382).
        self.mark_written_pack(e, extra);
        if (flags == ExprFlags::REFERS_TO_ENCLOSING
            && matches!(n.kind(), DeclKind::Var | DeclKind::ParmVar)
            && self.captured_by_copy_in_dependent_object_lambda(d))
            || extra.and_then(|x| x.qualifier).is_some_and(|q| {
                self.nns_traverses_dependent_base_inherited(q, self.ast.decls.get(d).name())
            })
        {
            self.ast.exprs.mark_type_dependent(e);
        }
        // A structured binding is odr-used whenever it is named; a
        // variable only once its full-expression shows the lvalue-to-rvalue
        // conversion does not make the reference a constant use
        // (`act_on_full_expr_at`), which every constant expression ends
        // before it is evaluated. A binding waits for the end of its
        // full-expression too, which leaves it unmarked when it is read or
        // a call receives it (`closure_copy_reads_variable`); in a
        // template definition, with the potential captures.
        if flags == ExprFlags::REFERS_TO_ENCLOSING
            && n.kind() == DeclKind::Binding
            && self.unevaluated == 0
            && self.odr_use_names_closure_copy(d)
        {
            if self.in_template() {
                self.potential_caps.push(e);
            } else {
                self.pending_odr.push(e);
            }
        }
        // A binding to a bit-field designates it (clang `BuildDeclRefExpr`).
        if n.kind() == DeclKind::Binding
            && let Some(b) = self.ast.decls.binding_expr(d)
            && self.is_bitfield(b)
        {
            self.ast.exprs.mark_bitfield(e);
        }
        if defer {
            self.deferred_call_refs.push((e, d));
        }
        // Inside a template definition a use is only a reference; odr-use
        // happens at instantiation ([temp.res.general]/6).
        if self.unevaluated == 0 && !self.in_template() {
            match n.kind() {
                DeclKind::Function | DeclKind::CXXMethod => {
                    let at = self.eloc(e);
                    if let Some(ule) = self.deferring_template_id_use {
                        self.defer_template_id_use(ule, e, d, at, true);
                    } else {
                        self.mark_function_named(d, at);
                        self.note_immediate_ref(e, d);
                    }
                }
                DeclKind::Var | DeclKind::ParmVar => {
                    let at = self.eloc(e);
                    self.mark_var_named(e, d, at, ref_init_missing);
                }
                _ => {}
            }
        } else if matches!(n.kind(), DeclKind::Function | DeclKind::CXXMethod) {
            let at = self.eloc(e);
            if self.unevaluated == 0 && self.ast.odr_uses.is_on() && !self.in_discarded_statement()
            {
                let kind = self.odr_name_kind();
                self.note_odr_pattern(d, at, kind);
            }
            if self.unevaluated == 0 && self.deferring_template_id_use.is_none() {
                self.note_use_in_template_head(d, at);
            }
            self.exc_spec_needed(d, at);
            if let Some(ule) = self.deferring_template_id_use {
                if self.unevaluated == 0 && self.in_template() {
                    self.defer_template_def_id_use(ule, e, d, at, true);
                }
            } else {
                self.note_immediate_ref(e, d);
            }
        } else if self.unevaluated == 0
            && matches!(n.kind(), DeclKind::Var | DeclKind::ParmVar | DeclKind::Binding)
        {
            if n.kind() != DeclKind::Binding {
                let at = self.eloc(e);
                self.mark_var_named(e, d, at, ref_init_missing);
            }
            self.note_potential_capture(e, d);
        }
        // A consteval-only leaf, also in a template definition: it is
        // then recorded with the pattern and checked in each
        // instantiation and expansion ([`Sema::note_inst_consteval_only`];
        // WP-1263: `m == b` of two `constexpr info` variables in a
        // `template for` body was accepted at run time).
        if self.unevaluated == 0 {
            self.note_consteval_only_ref(e, d);
        }
        e
    }

    /// Whether the next evaluated reference can instantiate the
    /// initializer of reference variable `d`.
    pub(crate) fn odr_ref_initializer_missing(&self, d: DeclId, ty: QualType) -> bool {
        self.unevaluated == 0
            && !self.in_template()
            && self.ast.types.is_reference(ty)
            && !self.var_has_init(d)
    }

    /// The record kind of the pending odr-use `r` ([`Sema::queue_var_odr_use`]).
    fn pending_odr_kind(&mut self, r: ExprId) -> kiln_ast::odr_uses::OdrUseKind {
        if !self.odr_implicit_refs.is_empty() && self.odr_implicit_refs.remove(&r) {
            kiln_ast::odr_uses::OdrUseKind::Implicit
        } else {
            kiln_ast::odr_uses::OdrUseKind::Named
        }
    }

    /// The mark site of a variable, parameter or static data member that
    /// `e` names at `at` in a potentially-evaluated operand, by an
    /// id-expression (`build_decl_ref`) or a class member access
    /// (spec/sema.md §5.2). Outside a template definition the use is
    /// queued for the end of its full-expression
    /// ([`Sema::queue_var_odr_use`], whose only caller this is: lint
    /// `odr_use_lint`); in one, a variable's pattern witness is queued
    /// for the end of its full-expression too, where a constant that is
    /// only read leaves none ([`Sema::queue_odr_pattern_var`]). The
    /// witness is on the entity the variable declares whatever its scope.
    /// An instantiation that keeps the node (a template argument in a
    /// local's type, an array bound) uses the entity its own declaration
    /// declares, which the declared-from edges give
    /// (`Sema::note_odr_local_link`).
    pub(crate) fn mark_var_named(&mut self, e: ExprId, d: DeclId, at: Loc, ref_init_missing: bool) {
        if !self.in_template() {
            self.queue_var_odr_use(e, d, ref_init_missing);
        } else if self.kind_of(d) == DeclKind::Var
            && self.ast.odr_uses.is_on()
            && !self.in_discarded_statement()
        {
            let kind = self.odr_name_kind();
            self.queue_odr_pattern_var(e, d, at, kind);
        }
    }

    /// Queues the use of a variable or static data member for the end of
    /// its full-expression, after instantiating the initializer if needed.
    fn queue_var_odr_use(&mut self, e: ExprId, d: DeclId, ref_init_missing: bool) {
        if ref_init_missing && self.var_has_init(d) {
            self.ref_odr_at_build.insert(e);
        }
        if self.ast.odr_uses.is_on()
            && self.odr_name_kind() == kiln_ast::odr_uses::OdrUseKind::Implicit
        {
            self.odr_implicit_refs.insert(e);
        }
        self.pending_odr.push(e);
    }

    /// The text of a narrow string literal.
    pub(crate) fn string_text(&self, e: ExprId) -> Option<String> {
        let s = self.string_lit_of(e)?;
        let id = self.ast.exprs.string_lit(s);
        let (enc, bytes) = self.ast.strings.get(id);
        if !matches!(enc, StringEncoding::Ordinary | StringEncoding::Utf8) {
            return None;
        }
        let bytes = bytes.strip_suffix(&[0]).unwrap_or(bytes);
        Some(String::from_utf8_lossy(bytes).into_owned())
    }

    /// The text of a narrow string literal that a diagnostic prints (an
    /// attribute's or a `static_assert`'s message), escaped as clang
    /// escapes a string argument ([`kiln_diag::escape_diag_text`]).
    pub(crate) fn string_msg(&self, e: ExprId) -> Option<String> {
        let s = self.string_lit_of(e)?;
        let id = self.ast.exprs.string_lit(s);
        let (enc, bytes) = self.ast.strings.get(id);
        if !matches!(enc, StringEncoding::Ordinary | StringEncoding::Utf8) {
            return None;
        }
        // The pool stores no terminator: a trailing 0 is a real unit (clang
        // prints `"a\x"`'s recovery value as `a<U+0000>`).
        Some(kiln_diag::escape_diag_text(bytes))
    }

    // -- literals ----------------------------------------------------------------

    /// Rejects a user-defined literal: M2 declares no literal operators
    /// ([over.literal]), so lookup always fails ([lex.ext]/2-8). The
    /// error is clang's, at the suffix `ud_loc`.
    pub(crate) fn reject_ud_suffix(
        &mut self,
        ud: Option<&str>,
        ud_loc: Loc,
        operand: UdOperand,
    ) -> bool {
        let Some(suffix) = ud else { return false };
        let op = format!("'operator\"\"{suffix}'");
        let msg = match operand {
            UdOperand::Integer | UdOperand::Float => {
                let ty = if operand == UdOperand::Integer {
                    QualType::ULONGLONG
                } else {
                    QualType::LONGDOUBLE
                };
                let raw = self.const_char_ptr(QualType::CHAR);
                self.diag(DiagId::sema_udl_no_operator_raw, ud_loc)
                    .arg(op)
                    .arg(self.ty_arg(ty))
                    .arg(self.ty_arg(raw))
            }
            UdOperand::Char(ty) => {
                self.diag(DiagId::sema_udl_no_operator, ud_loc).arg(op).arg(self.ty_arg(ty))
            }
            UdOperand::String(elem) => {
                let p = self.const_char_ptr(elem);
                let size = self.size_type();
                self.diag(DiagId::sema_udl_no_operator_string, ud_loc)
                    .arg(op)
                    .arg(self.ty_arg(p))
                    .arg(self.ty_arg(size))
            }
        };
        self.emit(msg);
        true
    }

    /// `const elem *`.
    pub(crate) fn const_char_ptr(&mut self, elem: QualType) -> QualType {
        let c = self.ast.types.qualify(elem, kiln_ast::types::Quals::CONST);
        self.ast.types.pointer_to(c)
    }

    /// An integer literal ([lex.icon]).
    pub fn act_on_integer_literal(
        &mut self,
        lit: &IntegerLiteral<'_>,
        loc: Loc,
        ud_loc: Loc,
    ) -> ExprId {
        if self.reject_ud_suffix(lit.ud_suffix, ud_loc, UdOperand::Integer) {
            return self.recover_err(&[], loc);
        }
        let radix = ast_radix(lit.radix);
        if lit.suffix.size == kiln_lex::literal::IntSize::BitInt {
            return self.bit_int_literal(lit, radix, loc);
        }
        // An `ll` suffix before C++11: clang's `ext_cxx11_longlong`.
        if lit.suffix.size == kiln_lex::literal::IntSize::LongLong
            && self.std < kiln_lex::Std::Cxx11
            && !self.is_c()
        {
            self.error(DiagId::pp_long_long_ext, loc);
        }
        match literal::classify_integer_literal(self, lit) {
            Ok(t) => {
                if let Some(w) = &t.warning {
                    let d = w.diag(self, loc);
                    self.emit(d);
                }
                let e = if let Ok(v) = u64::try_from(t.value) {
                    self.builder().int_literal(t.ty, v, radix, loc)
                } else {
                    #[allow(clippy::cast_possible_wrap, reason = "bit pattern")]
                    let cv = self.int_const(t.ty, t.value as i128);
                    self.builder().wide_int_literal(t.ty, cv, radix, loc)
                };
                if lit.imaginary { self.imaginary_literal(e, loc) } else { e }
            }
            Err(err) => {
                let d = err.diag(self, loc);
                self.emit(d);
                self.recover_err(&[], loc)
            }
        }
    }

    /// A `wb` / `uwb` literal (C23 6.4.4.1p3, WP-1331): `_BitInt(N)` with
    /// the smallest `N` that holds the value and a sign bit (at least 2),
    /// `unsigned _BitInt(N)` with the smallest `N` that holds it (at least
    /// 1), as clang `Sema::ActOnNumericConstant`. Wider than the target's
    /// `BITINT_MAXWIDTH` (128 on `AArch64`) is clang's "too large" error,
    /// recovering as the widest `_BitInt` with the value truncated. A value
    /// wider than 128 bits on a target that allows wider (x86-64) is
    /// "too large" too: kiln's literal values are 128-bit (spec/sema.md
    /// "C mode release-review gaps").
    fn bit_int_literal(&mut self, lit: &IntegerLiteral<'_>, radix: Radix, loc: Loc) -> ExprId {
        let u = lit.suffix.unsigned;
        let max = self.abi.bit_int_max_width;
        let (value, wide) = lit.wrapping_value();
        let need = if wide { u32::MAX } else { literal::bit_int_literal_width(value, u) };
        let width = if need > max {
            let id = if u {
                DiagId::sema_int_literal_too_large
            } else {
                DiagId::sema_int_literal_too_large_signed
            };
            let d = self.diag(id, loc);
            self.emit(d);
            if max > 128 {
                return self.recover_err(&[], loc);
            }
            max
        } else {
            need
        };
        let value = if width < 128 { value & ((1u128 << width) - 1) } else { value };
        let ty = self.ast.types.bit_int(!u, width);
        let e = if let Ok(v) = u64::try_from(value) {
            self.builder().int_literal(ty, v, radix, loc)
        } else {
            let cv = self.uint_const(ty, value);
            self.builder().wide_int_literal(ty, cv, radix, loc)
        };
        if lit.imaginary { self.imaginary_literal(e, loc) } else { e }
    }

    /// A floating literal ([lex.fcon]).
    pub fn act_on_float_literal(
        &mut self,
        lit: &FloatLiteral<'_>,
        loc: Loc,
        ud_loc: Loc,
    ) -> ExprId {
        if self.reject_ud_suffix(lit.ud_suffix, ud_loc, UdOperand::Float) {
            return self.recover_err(&[], loc);
        }
        match literal::classify_float_literal(self, lit) {
            Ok(t) => {
                if let Some(w) = &t.warning {
                    let d = w.diag(self, loc);
                    self.emit(d);
                }
                let cv = literal::float_const(self, t.ty, t.bits);
                let e = self.builder().float_literal(t.ty, cv, loc);
                if lit.imaginary { self.imaginary_literal(e, loc) } else { e }
            }
            Err(err) => {
                let d = err.diag(self, loc);
                self.emit(d);
                self.recover_err(&[], loc)
            }
        }
    }

    /// The GNU imaginary constant of real literal `sub` (clang
    /// `ActOnNumericConstant`: `ext_imaginary_constant`).
    fn imaginary_literal(&mut self, sub: ExprId, loc: Loc) -> ExprId {
        self.error(DiagId::sema_imaginary_constant, loc);
        let ty = self.ety(sub);
        let cty = self.ast.types.complex(ty);
        self.builder().imaginary_literal(sub, cty, loc)
    }

    /// A character literal ([lex.ccon]).
    pub fn act_on_char_literal(&mut self, lit: &CharLiteral<'_>, loc: Loc, ud_loc: Loc) -> ExprId {
        if let Some(sfx) = lit.ud_suffix {
            let plain = CharLiteral { ud_suffix: None, ..lit.clone() };
            let e = self.act_on_char_literal(&plain, loc, ud_loc);
            return self.char_udl(e, sfx, loc, ud_loc);
        }
        let kind = match lit.encoding {
            Encoding::Ordinary => CharKind::Ascii,
            Encoding::Wide => CharKind::Wide,
            Encoding::Utf8 => CharKind::Utf8,
            Encoding::Utf16 => CharKind::Utf16,
            Encoding::Utf32 => CharKind::Utf32,
        };
        match literal::type_char_literal(self, lit) {
            Ok((ty, v)) => self.builder().char_literal(ty, kind, v, loc),
            Err(err) => {
                let d = err.diag(self, loc);
                self.emit(d);
                self.recover_err(&[], loc)
            }
        }
    }

    /// A string literal, concatenated from adjacent pieces
    /// ([lex.string]/7). `unevaluated` for unevaluated strings
    /// ([lex.string.uneval]: `static_assert` messages, `extern "C"`,
    /// attribute arguments).
    pub fn act_on_string_literal(
        &mut self,
        pieces: &[(StringLiteral<'_>, Loc)],
        unevaluated: bool,
        ud_loc: Loc,
    ) -> ExprId {
        let loc = pieces.first().map_or(Loc::INVALID, |p| p.1);
        if let Some(ud) = pieces.iter().find_map(|(p, _)| p.ud_suffix) {
            let enc = pieces
                .iter()
                .map(|(p, _)| p.encoding)
                .find(|&e| e != Encoding::Ordinary)
                .unwrap_or(Encoding::Ordinary);
            let elem = literal::string_literal_elem(self.char8(), enc);
            let plain: Vec<(StringLiteral<'_>, Loc)> = pieces
                .iter()
                .map(|(p, l)| (StringLiteral { ud_suffix: None, ..p.clone() }, *l))
                .collect();
            let e = self.act_on_string_literal(&plain, unevaluated, ud_loc);
            return self.string_udl(e, ud, elem, loc, ud_loc);
        }
        // The encoding: all the same, or ordinary pieces and one other.
        let mut enc = Encoding::Ordinary;
        let mut units = None::<u32>;
        for (p, l) in pieces {
            if p.encoding == Encoding::Ordinary {
                continue;
            }
            if enc != Encoding::Ordinary && enc != p.encoding {
                self.error(DiagId::sema_unsupported_string_concat, *l);
                return self.recover_err(&[], loc);
            }
            enc = p.encoding;
            units = Some(p.units.unit_bits());
        }
        let bits = units.unwrap_or(8);
        let mut out: Vec<u32> = Vec::new();
        for (p, _) in pieces {
            if p.encoding == Encoding::Ordinary && bits != 8 {
                // Re-encode the ordinary piece's UTF-8 in the wider form.
                let bytes: Vec<u8> =
                    p.units.iter().map(|u| u8::try_from(u).unwrap_or(b'?')).collect();
                for c in String::from_utf8_lossy(&bytes).chars() {
                    if bits == 16 {
                        out.extend(c.encode_utf16(&mut [0; 2]).iter().map(|&u| u32::from(u)));
                    } else {
                        out.push(u32::from(c));
                    }
                }
            } else {
                out.extend(p.units.iter());
            }
        }
        let count = out.len() as u64 + 1;
        let senc = match enc {
            Encoding::Ordinary => StringEncoding::Ordinary,
            Encoding::Utf8 => StringEncoding::Utf8,
            Encoding::Utf16 => StringEncoding::Utf16,
            Encoding::Utf32 => StringEncoding::Utf32,
            Encoding::Wide if bits == 16 => StringEncoding::Wide16,
            Encoding::Wide => StringEncoding::Wide32,
        };
        let mut bytes = Vec::with_capacity(out.len() * (bits as usize / 8));
        for u in &out {
            #[allow(clippy::cast_possible_truncation, reason = "code units fit their width")]
            match bits {
                8 => bytes.push(*u as u8),
                16 => bytes.extend_from_slice(&(*u as u16).to_le_bytes()),
                _ => bytes.extend_from_slice(&u.to_le_bytes()),
            }
        }
        let id = self.ast.strings.intern(senc, &bytes);
        let ty = literal::string_literal_type(self, enc, count);
        let kind = if unevaluated {
            StringKind::Unevaluated
        } else {
            match enc {
                Encoding::Ordinary => StringKind::Ordinary,
                Encoding::Wide => StringKind::Wide,
                Encoding::Utf8 => StringKind::Utf8,
                Encoding::Utf16 => StringKind::Utf16,
                Encoding::Utf32 => StringKind::Utf32,
            }
        };
        let _ = CodeUnits::U8(Vec::new());
        let e = self.builder().string_literal(ty, kind, id, loc);
        if let [_, .., (_, end)] = pieces {
            self.builder().record_end_loc(e, *end);
            let locs: Vec<Loc> = pieces.iter().map(|(_, l)| *l).collect();
            self.builder().record_string_token_locs(e, &locs);
        }
        e
    }

    /// `true` / `false` ([lex.bool]).
    pub fn act_on_bool_literal(&mut self, value: bool, loc: Loc) -> ExprId {
        self.builder().bool_literal(QualType::BOOL, value, loc)
    }

    /// `nullptr` ([lex.nullptr]).
    pub fn act_on_nullptr(&mut self, loc: Loc) -> ExprId {
        self.builder().nullptr_literal(QualType::NULLPTR, loc)
    }

    /// `( e )` ([expr.prim.paren]).
    pub fn act_on_paren(&mut self, e: ExprId, lparen: Loc, rparen: Loc) -> ExprId {
        let x = self.builder().paren(e, lparen, rparen);
        if self.special.has_pending() {
            self.widen_pending_template_id(e, x);
        }
        x
    }

    // -- assignment checks -------------------------------------------------------

    /// [expr.assign]/1, [expr.pre.incr]: the operand must be a modifiable
    /// lvalue. Diagnoses and returns false otherwise.
    pub(crate) fn check_modifiable(&mut self, e: ExprId, loc: Loc) -> bool {
        self.check_shadowing_decl_modification(e, loc);
        let n = *self.ast.exprs.get(e);
        let t = n.ty();
        if self.ast.types.is_function(t) || self.ast.types.is_array(t) {
            let id = if self.ast.types.is_function(t) {
                DiagId::sema_non_object_not_modifiable
            } else {
                DiagId::sema_array_not_modifiable
            };
            let msg = self.diag(id, loc).arg(self.ty_arg(t));
            self.emit(msg);
            return false;
        }
        if n.value_category() != ValueCategory::LValue {
            // clang's `CM_LValueCast`: an explicit cast of an lvalue, for a
            // better diagnostic than the generic one (GCC's cast-as-lvalue).
            let inner = self.ignore_parens(e);
            if n.value_category() == ValueCategory::PRValue
                && self.ast.exprs.get(inner).kind().is_explicit_cast()
            {
                let sub = self.ignore_paren_imp_casts(self.ast.exprs.operand(inner));
                if self.ast.exprs.get(sub).value_category() == ValueCategory::LValue {
                    let at = self.begin_loc(inner);
                    self.error(DiagId::sema_lvalue_cast_not_supported, at);
                    return false;
                }
            }
            self.error(DiagId::sema_not_assignable, loc);
            return false;
        }
        if self.has_duplicate_vector_lanes(e) {
            self.error(DiagId::sema_duplicate_vector_components_not_mlvalue, loc);
            return false;
        }
        if self.ast.types.effective_quals(t).is_const() {
            let mut base = self.ignore_parens(e);
            // clang classifies a vector element through its vector.
            while self.ast.exprs.get(base).object_kind() == ObjectKind::VectorComponent
                && match self.ast.exprs.get(base).kind() {
                    ExprKind::ArraySubscriptExpr => true,
                    ExprKind::ExtVectorElementExpr => {
                        !self.ast.exprs.get(base).has(ExprFlags::ARROW)
                    }
                    _ => false,
                }
            {
                let v = ExprId::new(self.ast.exprs.get(base).a());
                base = self.ignore_parens(v);
            }
            if self.ast.exprs.get(base).kind() == ExprKind::DeclRefExpr
                && !self.contract_ctx.is_empty()
                && let d = self.ast.exprs.decl(base)
                && self.contract_made_const(d)
            {
                // [expr.prim.id.unqual]/6-7 (spec/contracts.md §5.2).
                let msg = self.diag(DiagId::sema_contract_const_modify, loc).arg(self.decl_name(d));
                self.emit(msg);
            } else if !self.contract_ctx.is_empty()
                && let Some(field) = self.contract_this_member(base)
            {
                // [expr.prim.this]/2 (P2900R14): `this` points to const
                // in a contract predicate (spec/contracts.md §5.2).
                let msg =
                    self.diag(DiagId::sema_contract_const_modify, loc).arg(self.decl_name(field));
                self.emit(msg);
            } else if self.ast.exprs.get(base).kind() == ExprKind::DeclRefExpr
                && self.ast.exprs.get(base).has(ExprFlags::REFERS_TO_ENCLOSING)
                && let d = self.ast.exprs.decl(base)
                && !self
                    .ast
                    .types
                    .effective_quals(self.ast.decls.get(d).ty().unwrap_or(t))
                    .is_const()
            {
                // [expr.prim.lambda.closure]/5: the copy is a member of
                // the const closure object.
                self.error(DiagId::sema_assign_captured_by_copy, loc);
            } else if self.ast.exprs.get(base).kind() == ExprKind::DeclRefExpr {
                let d = self.ast.exprs.decl(base);
                let dt = self.ast.decls.get(d).ty().unwrap_or(t);
                let msg = self
                    .diag(DiagId::sema_assign_const_var, loc)
                    .arg(self.decl_name(d))
                    .arg(self.ty_arg(dt));
                let note = self
                    .diag(DiagId::note_var_declared_const, self.ast.decls.get(d).loc())
                    .arg(self.decl_name(d));
                self.emit(msg.with_note(note));
            } else if self.diagnose_const_return(e, loc) {
            } else if !self.diagnose_const_this_member(e, loc) {
                self.error(DiagId::sema_read_only_not_assignable, loc);
            }
            return false;
        }
        true
    }

    /// clang `DiagnoseConstAssignment`'s `ConstFunction`: the modified
    /// operand is a call to a function whose return type is
    /// const-qualified (after its reference), [expr.assign]/1. The note
    /// is at the return type's first type-specifier.
    fn diagnose_const_return(&mut self, e: ExprId, loc: Loc) -> bool {
        let mut c = self.ignore_paren_imp_casts(e);
        // Through `.` member accesses of non-const members (clang walks
        // the `MemberExpr` bases: `get().m = 1`).
        while self.ast.exprs.get(c).kind() == ExprKind::MemberExpr
            && !self.ast.exprs.get(c).has(ExprFlags::ARROW)
        {
            let field = self.ast.exprs.decl(c);
            let declared = self.ast.decls.get(field).ty().unwrap_or(QualType::ERROR);
            if self.ast.types.effective_quals(declared).is_const() {
                return false;
            }
            c = self.ignore_paren_imp_casts(self.ast.exprs.operand(c));
        }
        if !matches!(
            self.ast.exprs.get(c).kind(),
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr
        ) {
            return false;
        }
        let Some(f) = self.callee_decl(c) else { return false };
        let n = self.ast.decls.get(f);
        if !n.kind().is_function() {
            return false;
        }
        let fty = n.ty().unwrap_or(QualType::ERROR);
        let Some(ret) = self.ast.types.proto(fty).map(kiln_ast::types::FuncProto::ret) else {
            return false;
        };
        let pointee = match self.ast.types.canonical_view(ret) {
            TypeView::LValueRef(p) | TypeView::RValueRef(p) => p,
            _ => ret,
        };
        if !self.ast.types.effective_quals(pointee).is_const() {
            return false;
        }
        let name = format!("'{}'", self.name_for_diagnostic(f));
        let at = self.ret_type_loc(f);
        let note = self
            .diag(DiagId::note_function_returns_const, at)
            .arg(name.clone())
            .arg(self.ty_arg(ret));
        let msg = self.diag(DiagId::sema_assign_const_function_ret, loc).arg(name);
        self.emit(msg.with_note(note));
        true
    }

    /// Where function `f`'s return type was written (its first
    /// type-specifier, clang `getReturnTypeSourceRange`), for a function
    /// whose return type is dependent or const-qualified; else its name.
    fn ret_type_loc(&self, f: DeclId) -> Loc {
        let mut d = f;
        for _ in 0..8 {
            if let Some(&l) = self.type_spec_locs.get(&d) {
                return l;
            }
            let from = self.ast.instantiated_from(d).or_else(|| {
                self.ast.spec_info(d).and_then(|(_, i)| self.templated_function(i.from))
            });
            match from {
                Some(p) if p != d => d = p,
                _ => break,
            }
        }
        self.ast.decls.get(f).loc()
    }

    fn mark_bitfield_if(&mut self, result: ExprId, from: ExprId) {
        if !self.ast.exprs.get(result).value_category().is_glvalue() {
            return;
        }
        if self.is_bitfield(from) {
            self.ast.exprs.mark_bitfield(result);
        } else if self.ast.exprs.get(from).object_kind() == ObjectKind::VectorComponent {
            self.ast.exprs.mark_vector_component(result);
        }
    }

    // -- unary operators ---------------------------------------------------------

    /// A prefix unary operator, or postfix `++`/`--` ([expr.unary.op],
    /// [expr.pre.incr], [expr.post.incr]).
    /// `*e` written directly after a unary `&` (`&*p`; clang passes
    /// `IsAfterAmp`): as [`Sema::act_on_unary`], without C's
    /// `-Wvoid-ptr-dereference` from C99 (6.5.3.2p3: neither operator
    /// is evaluated).
    pub fn act_on_deref_after_amp(&mut self, e: ExprId, loc: Loc) -> ExprId {
        let saved = std::mem::replace(&mut self.deref_after_amp, true);
        let r = self.act_on_unary(UnaryOp::Deref, e, loc);
        self.deref_after_amp = saved;
        r
    }

    pub fn act_on_unary(&mut self, op: UnaryOp, e: ExprId, loc: Loc) -> ExprId {
        if self.is_err_expr(e) {
            return self.recover_err(&[e], loc);
        }
        if op == UnaryOp::Extension {
            // GNU `__extension__ e` is always built in and applies no
            // conversion: it has the operand's type, value category and
            // object kind, dependent or not (clang `BuildUnaryOp`,
            // "extension is always a builtin operator"). It is not an
            // id-expression, so `decltype(__extension__ x)` is `T&` for
            // an lvalue `x` and mangles `DT` (spec/abi.md, WP-1029).
            let t = self.ety(e);
            return self.builder().unary(op, e, t, loc, ExprFlags::CANNOT_OVERFLOW);
        }
        if op != UnaryOp::AddrOf && self.reject_objectless_method(e) {
            return self.recover_err(&[e], loc);
        }
        let e = if op == UnaryOp::AddrOf {
            self.undo_dependent_implicit_member(e)
        } else {
            // [expr.ref]/7.3.2: clang's `BuildUnaryOp` recovers a bound
            // member function operand of any operator but `&`.
            let e = self.recover_bound_member(e);
            if self.is_err_expr(e) {
                return self.recover_err(&[e], loc);
            }
            e
        };
        let t0 = self.ety(e);
        if self.is_dependent_overloadable(t0)
            || (self.expr_is_type_dependent(e) && !self.ast.types.is_dependent(t0))
        {
            // `&C::m` of a member of dependent type (or an inherited member
            // through a class with a dependent base, WP-4785): formed at
            // instantiation, where the qualified name is rebuilt.
            if op == UnaryOp::AddrOf && self.member_refs.get(&e).is_some_and(|r| r.qualified) {
                self.member_refs.remove(&e);
            }
            let d = self.builder().dependent_unary(op, e, loc);
            self.note_dependent_oper(d, crate::overload::oper::unary_oper(op), &[e]);
            return d;
        }
        // `&C::m` of a non-static member forms a pointer to member
        // ([expr.unary.op]/3) whatever the type of `m`: it never calls an
        // `operator&` (clang's `isQualifiedMemberAccess` in
        // `BuildUnaryOp`). Looking one up would also complete the class
        // of `m` and its associated classes, an instantiation run while
        // the name is still pending.
        let x = if op == UnaryOp::AddrOf && self.member_refs.get(&e).is_some_and(|r| r.qualified) {
            self.builtin_unary(op, e, loc)
        } else {
            let collecting = self.push_attempt_collector();
            let res =
                self.try_overloaded_operator(OperForm::Unary(op), &[e], &[], loc, Loc::INVALID);
            let attempts = if collecting {
                self.pop_attempt_collector()
            } else {
                crate::written_keys::AttemptBuf::new()
            };
            let out = match res {
                OperResult::Done(x) => x,
                OperResult::Converted(v) => self.builtin_unary(op, v[0], loc),
                OperResult::Builtin | OperResult::BuiltinNotes(_) => self.builtin_unary(op, e, loc),
            };
            if !attempts.is_unused() {
                self.stash_expr_attempts(out, attempts);
            }
            out
        };
        if op == UnaryOp::AddrOf && self.special.has_pending() {
            self.widen_pending_template_id(e, x);
        }
        x
    }

    /// The built-in unary operator `op` ([expr.unary.op], [expr.pre.incr],
    /// [expr.post.incr]).
    #[allow(clippy::too_many_lines)]
    pub(crate) fn builtin_unary(&mut self, op: UnaryOp, e: ExprId, loc: Loc) -> ExprId {
        let e = if op == UnaryOp::AddrOf { e } else { self.resolve_single_overload_candidate(e) };
        let t0 = self.ety(e);
        if op != UnaryOp::AddrOf {
            if self.check_overload_use(e) {
                return self.recover_err(&[e], loc);
            }
            self.commit_template_id_use(e);
        }
        let bad = |s: &mut Self, e: ExprId| {
            let msg = s.diag(DiagId::sema_invalid_unary_operand, loc).arg(s.ty_arg(t0));
            s.emit(msg);
            s.recover_err(&[e], loc)
        };
        // clang `CreateBuiltinUnaryOp`: SVE vectors allow `+`, `-` and,
        // with an integer element, `~`.
        if self.is_sve_vector(t0)
            && (matches!(op, UnaryOp::Plus | UnaryOp::Minus)
                || (op == UnaryOp::Not && self.has_integer_repr(t0)))
        {
            let x = conv::decay(self, e);
            let ty = self.ety(x);
            let flags =
                if op == UnaryOp::Minus { ExprFlags::NONE } else { ExprFlags::CANNOT_OVERFLOW };
            return self.builder().unary(op, x, ty, loc, flags);
        }
        if self.is_vector_type(t0)
            && matches!(op, UnaryOp::Plus | UnaryOp::Minus | UnaryOp::Not | UnaryOp::LNot)
        {
            return match self.vector_unary(op, e, loc) {
                Some(x) => x,
                None => bad(self, e),
            };
        }
        if matches!(op, UnaryOp::Plus | UnaryOp::Minus | UnaryOp::Not)
            && (self.ast.types.is_array(t0) || self.ast.types.is_function(t0))
        {
            return self.unary_of_decayed(op, e, loc);
        }
        // An `_Atomic(T)` operand is checked as its `T` (the lvalue
        // conversion strips it, clang `DefaultLvalueConversion`).
        let tv = self.ast.types.as_atomic(t0).unwrap_or(t0);
        match op {
            UnaryOp::Plus | UnaryOp::Minus => {
                let ok = self.is_arith_operand(tv)
                    || (op == UnaryOp::Plus && !self.is_c() && self.ast.types.is_pointer(tv));
                if !ok {
                    return bad(self, e);
                }
                let x = conv::usual_unary_conversions(self, e);
                let ty = self.ety(x);
                let flags =
                    if op == UnaryOp::Plus || self.narrower_than_int(conv::strip_cv(self, tv)) {
                        ExprFlags::CANNOT_OVERFLOW
                    } else {
                        ExprFlags::NONE
                    };
                self.builder().unary(op, x, ty, loc, flags)
            }
            UnaryOp::Not => {
                // GNU: `~` of a complex operand is its conjugate.
                let complex = self.ast.types.as_complex(tv).is_some();
                if !(complex || self.ast.types.is_integral(tv) || conv::is_unscoped_enum(self, tv))
                {
                    return bad(self, e);
                }
                let x = conv::usual_unary_conversions(self, e);
                let ty = self.ety(x);
                self.builder().unary(op, x, ty, loc, ExprFlags::CANNOT_OVERFLOW)
            }
            // clang `CreateBuiltinUnaryOp`: the operand is of a scalar type,
            // which an enumeration in its own list is not yet. `if (e)` and
            // `e && true` only convert it, which is valid.
            UnaryOp::LNot if self.is_open_enum_instance(tv) => bad(self, e),
            UnaryOp::LNot => match conv::contextually_convert_to_bool(self, e) {
                Ok(x) => {
                    let ty = self.truth_ty();
                    self.builder().unary(op, x, ty, loc, ExprFlags::CANNOT_OVERFLOW)
                }
                Err(_) => bad(self, e),
            },
            UnaryOp::Deref => {
                // A type-dependent operand that is not of an overloadable
                // type (`*p` for `T*` or `X*`, `*a` for `T (&a)[N]`): when
                // the operand is already a pointer to a dependent type (e.g.
                // `*(X*)nullptr` or `*this`), the result has that pointee
                // type (clang's `CheckIndirectionOperand`), so member access
                // `(*(X*)nullptr).m` sees the current instantiation.
                if self.ast.types.is_dependent(t0) {
                    if self.ast.types.is_pointer(t0)
                        && let Some(p) = self.pointee_sugared(t0)
                        && self.ast.types.is_dependent(p)
                    {
                        let x = conv::decay_dependent(self, e);
                        return self.builder().unary(op, x, p, loc, ExprFlags::CANNOT_OVERFLOW);
                    }
                    return self.builder().dependent_unary(op, e, loc);
                }
                let x = conv::decay(self, e);
                if self.is_err_expr(x) {
                    return self.recover_err(&[x], loc);
                }
                let pt = self.ety(x);
                let Some(p) =
                    self.ast.types.is_pointer(pt).then(|| self.pointee_sugared(pt)).flatten()
                else {
                    let msg = self
                        .diag(DiagId::sema_indirection_requires_pointer, loc)
                        .arg(self.ty_arg(t0));
                    self.emit(msg);
                    return self.recover_err(&[e], loc);
                };
                if self.ast.types.is_void(p) && self.is_c() {
                    return self.c_void_deref(x, p, loc);
                }
                if self.ast.types.is_void(p) {
                    let msg =
                        self.diag(DiagId::sema_indirection_incomplete, loc).arg(self.ty_arg(pt));
                    self.emit(msg);
                    return self.recover_err(&[x], loc);
                }
                self.builder().unary(op, x, p, loc, ExprFlags::CANNOT_OVERFLOW)
            }
            UnaryOp::AddrOf => self.address_of(e, loc),
            UnaryOp::Real | UnaryOp::Imag => self.real_imag(op, e, loc),
            UnaryOp::PreInc | UnaryOp::PreDec | UnaryOp::PostInc | UnaryOp::PostDec => {
                self.inc_dec(op, e, loc)
            }
            // `__extension__` is built by `act_on_unary` before any
            // conversion, and a `co_await` is a `CoawaitExpr` whose
            // `operator co_await` is looked up by `operator_coawait`: sema
            // never forms a built-in unary operator of either here.
            UnaryOp::Extension | UnaryOp::Coawait => {
                unreachable!("built-in unary operator '{}'", op.spelling())
            }
        }
    }

    /// Unary `+`, `-` or `~` of an array or function `e` (clang
    /// `CreateBuiltinUnaryOp`): the usual unary conversions come first, so
    /// the operand is a pointer, valid only for C++'s unary `+`
    /// ([expr.unary.op]/7; C23 6.5.4.3p1 wants an arithmetic type, `~` an
    /// integer one) and reported as the pointer type.
    fn unary_of_decayed(&mut self, op: UnaryOp, e: ExprId, loc: Loc) -> ExprId {
        let x = conv::decay(self, e);
        if self.is_err_expr(x) {
            return x;
        }
        let tx = self.ety(x);
        if op == UnaryOp::Plus && !self.is_c() {
            return self.builder().unary(op, x, tx, loc, ExprFlags::CANNOT_OVERFLOW);
        }
        let msg = self.diag(DiagId::sema_invalid_unary_operand, loc).arg(self.ty_arg(tx));
        self.emit(msg);
        self.recover_err(&[x], loc)
    }

    fn address_of(&mut self, e: ExprId, loc: Loc) -> ExprId {
        self.record_modified_param(e);
        if let Some(x) = self.member_overload(e) {
            if x == e
                && let Some(ule) = self.member_overload_as_lookup(x)
            {
                // The overload set moves from the implicit member access to
                // the qualified lookup: keep any pending written-ref /
                // template-pattern tracking on `ule` (WP-3731).
                self.retarget_written_ref(x, ule);
                // `&C::f` in a member function of `C`: the overload set
                // a pointer to member is taken from ([expr.unary.op]/3).
                return self.builder().unary(
                    UnaryOp::AddrOf,
                    ule,
                    QualType::OVERLOAD,
                    loc,
                    ExprFlags::CANNOT_OVERFLOW,
                );
            }
            if x == e && self.implicit_member_operand(e).is_some() {
                // `&f` of an implicit member set: a lookup of the name
                // (clang's `ActOnIdExpression` for an address-of operand),
                // from which the target selects a static member or a
                // static member template's specialization ([over.over]/1,
                // /3; spec/sema-overload.md §2.3). `&(f)` stays a member
                // access.
                return self.builder().unary(
                    UnaryOp::AddrOf,
                    e,
                    QualType::OVERLOAD,
                    loc,
                    ExprFlags::CANNOT_OVERFLOW,
                );
            }
            if let Some(r) = self.address_of_member_template_id(e, x, loc) {
                return r;
            }
            // [expr.unary.op]/4: `&b.f` is not a pointer to member.
            self.error(DiagId::sema_nonconst_member_fn_ptr, loc);
            return self.recover_err(&[e], loc);
        }
        // `&(C::f)` of an overload set of instance members without an
        // object: as for one member function below.
        let x = self.ignore_parens(e);
        if x != e && self.ast.exprs.get(x).kind() == ExprKind::UnresolvedLookupExpr {
            let decls = self.ast.unresolved_decls(x);
            let instance = |s: &Self, d: DeclId| {
                let f = s.templated_or_self(d);
                s.kind_of(f) == DeclKind::CXXMethod
                    && !s.is_static_method(f)
                    && !s.has_explicit_object(f)
            };
            if !decls.is_empty() && decls.iter().all(|&d| instance(self, d)) {
                self.error(DiagId::sema_member_call_without_object, self.eloc(x));
                return self.recover_err(&[e], loc);
            }
        }
        if self.overload_operand(e).is_some_and(|(_, addr)| !addr) {
            // [over.over]: `&f` of an overload set is resolved by its target.
            return self.builder().unary(
                UnaryOp::AddrOf,
                e,
                QualType::OVERLOAD,
                loc,
                ExprFlags::CANNOT_OVERFLOW,
            );
        }
        // `&(C::f)` is no pointer to member ([expr.unary.op]/4): without
        // an object, its member name is "without an object" (clang's
        // `DiagnoseInstanceReference`, at the name, before validity).
        if x != e
            && let Some(r) = self.member_refs.get(&x).copied()
            && r.error
            && self.kind_of(r.decl) == DeclKind::CXXMethod
        {
            self.member_refs.remove(&x);
            self.error(DiagId::sema_member_call_without_object, self.eloc(x));
            return self.recover_err(&[e], loc);
        }
        if self.names_invalid_function(e) && (x == e || !self.member_refs.contains_key(&x)) {
            self.member_refs.remove(&x);
            return self.recover_err(&[e], loc);
        }
        if let Some(mp) = self.member_pointer_of(e, loc) {
            return mp;
        }
        // [expr.unary.op]/4: neither is `&(C::f)` with an implicit object,
        // `&(f)` nor `&b.f` (clang's `err_parens_pointer_member_function`
        // for a bound member function).
        if self.ety(e) == QualType::BOUND_MEMBER
            && self.ast.exprs.get(x).kind() == ExprKind::MemberExpr
        {
            self.error(DiagId::sema_nonconst_member_fn_ptr, loc);
            return self.recover_err(&[e], loc);
        }
        let Some(t) = self.check_addressable(e, loc) else {
            return self.recover_err(&[e], loc);
        };
        self.check_address_of_packed_member(e);
        // C: an lvalue of type `void` (clang `ext_typecheck_addrof_void`);
        // from C99 `&*p` is `p` (6.5.3.2p3; WP-1312).
        if self.is_c() && self.ast.types.is_void(t) {
            let x = self.ignore_parens(e);
            let deref = self.ast.exprs.get(x).kind() == ExprKind::UnaryOperator
                && self.ast.exprs.unary_op(x) == UnaryOp::Deref;
            if !deref || !self.c_at_least(kiln_lex::CStd::C99) {
                let msg = self.diag(DiagId::sema_c_addrof_void, loc).range(self.expr_range(e));
                self.emit(msg);
            }
        }
        let ty = self.ast.types.pointer_to(t);
        self.builder().unary(UnaryOp::AddrOf, e, ty, loc, ExprFlags::CANNOT_OVERFLOW)
    }

    /// `&b.f<args>` where `x` is the overloaded member access under `e`:
    /// resolves a single static member function specialization (recording its
    /// overload set in `ovl.template_id_refs` so a target type under
    /// `[over.over]/1` can retarget it, WP-4831), or keeps `&e` overloaded when
    /// explicit arguments alone select a non-static specialization while
    /// another template in the set is static.
    fn address_of_member_template_id(&mut self, e: ExprId, x: ExprId, loc: Loc) -> Option<ExprId> {
        let Some((d, f)) = self.single_member_template_spec(x) else {
            let explicit = self.ovl.members.get(&x).and_then(|m| m.targs);
            self.discard_explicit_nttp_resolutions(explicit);
            return None;
        };
        if self.is_static_method(d)
            && let Some(m) = self.ovl.members.remove(&x)
        {
            let at = self.ast.exprs.get(x).loc();
            self.resolve_written_ref(x, d, Some(f), Some(m.naming));
            // The overload set is formed first: the early resolution's use
            // is provisional, keyed by it, until a target retargets the
            // template-id ([temp.inst]/5; `pending_tid_uses`, WP-4832).
            let ule = m.targs.and_then(|targs| {
                let ule = self.build_overload_ref(
                    m.name,
                    &m.decls,
                    &m.found,
                    Some(m.naming),
                    false,
                    m.nns,
                    at,
                );
                if self.ast.exprs.get(ule).kind() == ExprKind::UnresolvedLookupExpr {
                    // Record `expr_targs` unconditionally without a template-id
                    // `end_loc`: `ule` is a synthetic `[over.over]` carrier
                    // (never attached to the AST), so leaving `end_loc` unset
                    // prevents `WrittenExtents` from attributing a partial
                    // `sf<args>` orphan extent to `ule` (or to a discarded
                    // `DeclRefExpr` during `retarget_template_id`), while the
                    // live `MemberExpr` `r` keeps the full `base.sf<args>`
                    // extent via `keep_template_id_end(x, r)` (WP-4993).
                    let _ = self.ast.templates.expr_targs.insert(ule, targs);
                    Some(ule)
                } else {
                    None
                }
            });
            let saved_defer = std::mem::replace(&mut self.deferring_template_id_use, ule);
            let r = self.finish_member_winner(&m, d, f, at);
            self.deferring_template_id_use = saved_defer;
            // Move any template-pattern written-ref node from the discarded
            // overloaded member access `x` onto the resolved node `r`.
            self.retarget_written_ref(x, r);
            // `&this->sf<int>` ends at the template-id's `>` (spec/ast.md §21).
            self.keep_template_id_end(x, r);
            if !self.is_err_expr(r)
                && let Some(ule) = ule
            {
                if let Some(&b) = self.ast.templates.expr_begin.get(x) {
                    let _ = self.ast.templates.expr_begin.insert(ule, b);
                }
                let _ = self.ovl.template_id_refs.insert(r, ule);
            }
            let r = self.rebuild_parens(e, r);
            return Some(self.address_of(r, loc));
        }
        let explicit = self.ovl.members.get(&x).and_then(|m| m.targs);
        self.discard_explicit_nttp_resolutions(explicit);
        self.has_static_member_template(x).then(|| {
            self.builder().unary(
                UnaryOp::AddrOf,
                e,
                QualType::OVERLOAD,
                loc,
                ExprFlags::CANNOT_OVERFLOW,
            )
        })
    }

    /// clang's `CheckAddressOfOperand` for an operand that is not a
    /// member-pointer name ([expr.unary.op]/3): the operand's type, or
    /// `None` after reporting a builtin function name, a bit-field or an
    /// rvalue at `loc`.
    pub(crate) fn check_addressable(&mut self, e: ExprId, loc: Loc) -> Option<QualType> {
        if self.check_builtin_fn_use(e) {
            return None;
        }
        let n = *self.ast.exprs.get(e);
        if n.object_kind() == ObjectKind::BitField {
            self.error(DiagId::sema_addrof_bitfield, loc);
            return None;
        }
        if n.object_kind() == ObjectKind::VectorComponent {
            self.error(DiagId::sema_addrof_vector_element, loc);
            return None;
        }
        if n.value_category() != ValueCategory::LValue {
            let msg = self.diag(DiagId::sema_addrof_rvalue, loc).arg(self.ty_arg(n.ty()));
            self.emit(msg);
            return None;
        }
        Some(n.ty())
    }

    fn inc_dec(&mut self, op: UnaryOp, e: ExprId, loc: Loc) -> ExprId {
        // clang `CheckIncrementDecrementOperand`: an `_Atomic` operand is
        // checked, and yields, its value type.
        let operand_t = self.ety(e);
        let atomic = self.ast.types.as_atomic(operand_t);
        let t = atomic.unwrap_or(operand_t);
        let inc = matches!(op, UnaryOp::PreInc | UnaryOp::PostInc);
        if self.ast.types.builtin(t) == Some(BuiltinType::Bool) && !self.is_c() {
            // clang: decrementing is always an error; incrementing is a
            // DefaultError extension (`-Wno-increment-bool` accepts it).
            if !inc {
                let msg = self.diag(DiagId::sema_decrement_bool, loc);
                self.emit(msg);
                return self.recover_err(&[e], loc);
            }
            let msg = self.diag(DiagId::sema_increment_bool, loc);
            self.emit(msg);
        }
        // C17 6.5.2.4p1, 6.5.3.1p1: any real or pointer type, `_Bool` and
        // enumerations included.
        if self.ast.types.as_enum(t).is_some() && !self.is_c() {
            let msg = self
                .diag(DiagId::sema_incdec_enum, loc)
                .arg(if inc { "0" } else { "1" })
                .arg(self.ty_arg(t));
            self.emit(msg);
            return self.recover_err(&[e], loc);
        }
        if self.ast.types.is_pointer(t) {
            if !self.completing_at(loc, |s| s.check_pointer_arith(t, loc)) {
                return self.recover_err(&[e], loc);
            }
        } else if self.ast.types.as_complex(t).is_some() {
            // clang 19 `ext_increment_complex`: every complex type.
            let msg = self.diag(DiagId::sema_increment_complex, loc).arg(op.spelling());
            self.emit(msg);
        } else if !self.ast.types.is_arithmetic(t)
            && (!self.is_c() || self.ast.types.as_enum(t).is_none())
        {
            let msg = self
                .diag(DiagId::sema_incdec_invalid, loc)
                .arg(if inc { "0" } else { "1" })
                .arg(self.ty_arg(t));
            self.emit(msg);
            return self.recover_err(&[e], loc);
        }
        if !self.check_modifiable(e, loc) {
            return self.recover_err(&[e], loc);
        }
        self.check_volatile_inc_dec(inc, operand_t, loc);
        let flags =
            if self.narrower_than_int(t) { ExprFlags::CANNOT_OVERFLOW } else { ExprFlags::NONE };
        let c = self.is_c();
        let ty = if op.is_postfix() || atomic.is_some() || c { conv::strip_cv(self, t) } else { t };
        let r = self.builder().unary(op, e, ty, loc, flags);
        if c && !op.is_postfix() {
            self.ast.exprs.set_c_prefix_incdec_prvalue(r);
        }
        self.mark_bitfield_if(r, e);
        r
    }

    /// Pointer arithmetic needs a pointer to a complete object type
    /// ([expr.add]/1); a `void` or function pointee is an error in C++
    /// (a GNU extension only in C: `sema_arith_void_pointer`).
    fn check_pointer_arith(&mut self, pt: QualType, loc: Loc) -> bool {
        let Some(p) = self.pointee_sugared(pt) else { return true };
        // C: the GNU extension, element size 1 (WP-1285).
        let c = self.is_c();
        if self.ast.types.is_void(p) {
            let id = if c {
                DiagId::sema_arith_void_pointer
            } else {
                DiagId::sema_arith_void_pointer_cxx
            };
            let msg = self.diag(id, loc).arg("0");
            self.emit(msg);
            return c;
        }
        if self.ast.types.is_function(p) {
            let id = if c {
                DiagId::sema_arith_function_pointer
            } else {
                DiagId::sema_arith_function_pointer_cxx
            };
            let msg = self.diag(id, loc).arg("0").arg(self.ty_arg(p)).arg("0").arg("");
            self.emit(msg);
            return c;
        }
        if self.ast.types.is_sizeless(p) {
            // clang `err_typecheck_arithmetic_incomplete_or_sizeless_type`.
            let msg = self.diag(DiagId::sema_arith_sizeless_pointee, loc).arg(self.ty_arg(p));
            self.emit(msg);
            return false;
        }
        if !self.require_complete(p, loc) {
            let msg = self.diag(DiagId::sema_arith_incomplete_pointee, loc).arg(self.ty_arg(p));
            self.emit(self.incomplete_note(msg, p));
            return false;
        }
        true
    }

    /// [`Self::check_pointer_arith`] for the pointer difference `lt - rt`
    /// (clang `checkArithmeticBinOpPointerOperands`): a `void` pointee on
    /// one side is diagnosed for that side, on both as `pointers to void`;
    /// likewise a function pointee, the two-pointer form naming the second
    /// pointee only when the pointer types differ (`pointers to function
    /// types 'void ()' and 'void (int)'`); then an incomplete pointee,
    /// left first.
    fn check_pointer_pair_arith(&mut self, lt: QualType, rt: QualType, loc: Loc) -> bool {
        let (Some(a), Some(b)) = (self.pointee_sugared(lt), self.pointee_sugared(rt)) else {
            return true;
        };
        let t = &self.ast.types;
        let pick = |l: bool, r: bool| match (l, r) {
            (true, true) => None,
            (true, false) => Some(lt),
            _ => Some(rt),
        };
        let (av, bv) = (t.is_void(a), t.is_void(b));
        if av || bv {
            let Some(one) = pick(av, bv) else {
                let c = self.is_c();
                let id = if c {
                    DiagId::sema_arith_void_pointer
                } else {
                    DiagId::sema_arith_void_pointer_cxx
                };
                let msg = self.diag(id, loc).arg("1");
                self.emit(msg);
                return c;
            };
            return self.check_pointer_arith(one, loc);
        }
        let (af, bf) = (t.is_function(a), t.is_function(b));
        if af || bf {
            let Some(one) = pick(af, bf) else {
                let differ = !self.ast.types.same_unqualified(lt, rt);
                let c = self.is_c();
                let id = if c {
                    DiagId::sema_arith_function_pointer
                } else {
                    DiagId::sema_arith_function_pointer_cxx
                };
                let msg = self
                    .diag(id, loc)
                    .arg("1")
                    .arg(self.ty_arg(a))
                    .arg(if differ { "1" } else { "0" })
                    .arg(self.ty_arg(b));
                self.emit(msg);
                return c;
            };
            return self.check_pointer_arith(one, loc);
        }
        self.check_pointer_arith(lt, loc) && self.check_pointer_arith(rt, loc)
    }

    // -- binary operators --------------------------------------------------------

    pub(crate) fn invalid_operands(&mut self, l: ExprId, r: ExprId, loc: Loc) -> ExprId {
        let (a, b) = self.ty_arg_pair(self.ety(l), self.ety(r));
        let msg = self
            .diag(DiagId::sema_invalid_operands, loc)
            .arg(a)
            .arg(b)
            .range(self.expr_range(l))
            .range(self.expr_range(r));
        self.emit(msg);
        self.recover_err(&[l, r], loc)
    }

    /// Reports at `loc` (the operator) the warning the last usual
    /// arithmetic conversions left, if any ([`Sema::arith_warning`]).
    pub(crate) fn report_arith_warning(&mut self, loc: Loc) {
        if let Some(w) = self.arith_warning.take() {
            self.emit_conv_error(w, loc);
        }
    }

    pub(crate) fn conv_failed(
        &mut self,
        err: &ConvError,
        l: ExprId,
        r: ExprId,
        loc: Loc,
    ) -> ExprId {
        self.emit_conv_error(err.clone(), loc);
        self.recover_err(&[l, r], loc)
    }

    /// A binary operator ([expr.mul] .. [expr.comma]).
    pub fn act_on_binary(&mut self, op: BinaryOp, l: ExprId, r: ExprId, loc: Loc) -> ExprId {
        // Named member functions without an object must be diagnosed before
        // trying to convert the operands.
        let invalid_member = self.reject_objectless_method(l) | self.reject_objectless_method(r);
        if invalid_member || self.is_err_expr(l) || self.is_err_expr(r) {
            return self.recover_err(&[l, r], loc);
        }
        if self.expr_is_type_dependent(l) || self.expr_is_type_dependent(r) {
            let e = self.builder().dependent_binary(op, l, r, loc);
            self.note_dependent_oper(e, crate::overload::oper::binary_oper(op), &[l, r]);
            return e;
        }
        self.binary_operator(op, l, r, None, loc)
    }

    /// A constraint conjunction (`&&`) or disjunction (`||`) on a
    /// constraint's normalization spine ([temp.constr.op]/1,
    /// [temp.constr.normal]/1): never performs operator overload resolution
    /// or records definition-context operator lookup candidates.
    pub fn act_on_constraint_binary(
        &mut self,
        op: BinaryOp,
        l: ExprId,
        r: ExprId,
        loc: Loc,
    ) -> ExprId {
        if self.is_err_expr(l) || self.is_err_expr(r) {
            return self.recover_err(&[l, r], loc);
        }
        if self.expr_is_type_dependent(l) || self.expr_is_type_dependent(r) {
            return self.builder().dependent_binary(op, l, r, loc);
        }
        if !self.check_constraint_expression(l) || !self.check_constraint_expression(r) {
            return self.recover_err(&[l, r], loc);
        }
        self.builtin_binary(op, l, r, loc)
    }

    /// A binary operator on non-dependent operands: an overloaded
    /// operator if an operand has class or enumeration type
    /// ([over.match.oper]), else the built-in one. `braced`: the braced
    /// right operand of an assignment ([expr.assign]/8).
    pub(crate) fn binary_operator(
        &mut self,
        op: BinaryOp,
        l: ExprId,
        r: ExprId,
        braced: Option<InitList>,
        loc: Loc,
    ) -> ExprId {
        // [expr.ref]/7.3.2: a bound member function operand is recovered
        // before overload resolution (clang's `BuildBinOp` runs
        // `CheckPlaceholderExpr` on each non-overload placeholder).
        if !matches!(op, BinaryOp::PtrMemD | BinaryOp::PtrMemI)
            && [l, r].iter().any(|&x| self.ety(x) == QualType::BOUND_MEMBER)
        {
            let (l, r) = (self.recover_bound_member(l), self.recover_bound_member(r));
            if self.is_err_expr(l) || self.is_err_expr(r) {
                return self.recover_err(&[l, r], loc);
            }
            return self.binary_operator(op, l, r, braced, loc);
        }
        let br = [None, braced];
        let collecting = self.push_attempt_collector();
        let res =
            self.try_overloaded_operator(OperForm::Binary(op), &[l, r], &br, loc, Loc::INVALID);
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        let unswept_builtin = (!self.has_open_declared_performer()
            && !self.has_local_attempt_sink())
        .then_some(crate::performer::Performer::unswept(crate::performer::SiteKind::Hook));
        let out = match res {
            OperResult::Done(e) => e,
            OperResult::Builtin => {
                self.with_selection_place(unswept_builtin, |s| s.builtin_binary(op, l, r, loc))
            }
            OperResult::Converted(v) => self
                .with_selection_place(unswept_builtin, |s| s.builtin_binary(op, v[0], v[1], loc)),
            OperResult::BuiltinNotes(notes) => {
                *self.trailing_notes.borrow_mut() = notes;
                self.trailing_subject.set(Some((loc, op.spelling())));
                let e =
                    self.with_selection_place(unswept_builtin, |s| s.builtin_binary(op, l, r, loc));
                self.trailing_notes.borrow_mut().clear();
                self.trailing_subject.set(None);
                e
            }
        };
        if !attempts.is_unused() {
            self.stash_expr_attempts(out, attempts);
        }
        out
    }

    /// `-Wconstant-logical-operand` ([expr.log.and], [expr.log.or]; clang
    /// `CheckLogicalOperands`): a non-`bool` integer left operand with a
    /// right operand that folds to an integer probably meant `&` / `|`.
    /// In C++ any folded value warns unless the right operand is `bool`
    /// or written by a macro; otherwise only a value other than 0 or 1.
    /// Not for an operator spelled in a macro or in an instantiation; the
    /// caller skips it when an enumerator operand already drew
    /// `-Wint-in-bool-context` (`diagnose_enum_constant_in_bool_context`).
    fn check_constant_logical_operand(&mut self, op: BinaryOp, l: ExprId, r: ExprId, loc: Loc) {
        let (lt, rt) = (self.ety(l), self.ety(r));
        let int_ty = |s: &Self, t: QualType| conv::is_integral_or_unscoped_enum(s, t);
        if !int_ty(self, lt)
            || self.ast.types.builtin(lt) == Some(BuiltinType::Bool)
            || !int_ty(self, rt)
            || self.expr_is_value_dependent(r)
            || self.diags.sm().is_macro_loc(loc)
            || !self.inst.stack.is_empty()
        {
            return;
        }
        let Some(v) = self.fold_rvalue_int(r) else { return };
        // In C only an operand other than 0 or 1 is diagnosed.
        if (self.is_c()
            || self.ast.types.builtin(rt) == Some(BuiltinType::Bool)
            || self.diags.sm().is_macro_loc(self.eloc(r)))
            && (v == 0 || v == 1)
        {
            return;
        }
        let and = op == BinaryOp::LAnd;
        let (text, bit) = if and { ("&&", "&") } else { ("||", "|") };
        let op_span = kiln_source::Span::new(loc, loc.with_offset(2));
        // Fix-its are file edits: one with an end inside a macro expansion
        // is dropped (`macro_fixit.rs`).
        let mut change = self.diag(DiagId::note_logical_instead_of_bitwise_change_operator, loc);
        change = change.arg(bit);
        for f in self.file_fixits(vec![kiln_diag::FixIt::replace(op_span, bit)]) {
            change = change.fixit(f);
        }
        let mut d = self
            .diag(DiagId::sema_constant_logical_operand, loc)
            .arg(text)
            .range(self.expr_range(r))
            .with_note(change);
        if and {
            let l_end = self.expr_end_loc(l);
            let r_end = self.expr_range(r).hi;
            let mut n = self.diag(DiagId::note_logical_instead_of_bitwise_remove_constant, loc);
            if let Some(from) = self.file_token_end(l_end) {
                let rm = kiln_diag::FixIt::remove(kiln_source::Span::new(from, r_end));
                for f in self.file_fixits(vec![rm]) {
                    n = n.fixit(f);
                }
            }
            d = d.with_note(n);
        }
        self.emit(d);
    }

    /// The built-in comma operator ([expr.comma]).
    fn comma_binary(&mut self, l: ExprId, r: ExprId, loc: Loc) -> ExprId {
        self.diagnose_comma_lhs(l);
        self.discard_assignment_ref(l);
        // clang `CheckCommaOperands`: the left operand is a
        // discarded-value expression ([expr.comma]/1).
        let l = self.ignored_value_conversions(l);
        let l = self.materialize_discarded(l);
        // C 6.5.17p2: the result is the right operand's value, so it
        // undergoes array/function-to-pointer and lvalue conversion
        // (clang `DefaultFunctionArrayLvalueConversion`; WP-1285).
        let r = if self.is_c() { conv::decay(self, r) } else { r };
        let ty = self.ety(r);
        let res = self.builder().binary(BinaryOp::Comma, l, r, ty, loc);
        self.mark_bitfield_if(res, r);
        res
    }

    /// The type of a comparison, `!`, `&&` or `||`: `bool` in C++, `int`
    /// in C (C17 6.5.3.3p5, 6.5.8p6, 6.5.9p3, 6.5.13p3, 6.5.14p3).
    pub(crate) fn truth_ty(&self) -> QualType {
        if self.is_c() { QualType::INT } else { QualType::BOOL }
    }

    /// The built-in `&&` / `||` ([expr.log.and], [expr.log.or]).
    fn logical_binary(&mut self, op: BinaryOp, l: ExprId, r: ExprId, loc: Loc) -> ExprId {
        if !self.diagnose_enum_constant_in_bool_context(l, r, loc) {
            self.check_constant_logical_operand(op, l, r, loc);
        }
        // clang `CheckLogicalOperands`: the first operand that
        // does not convert is diagnosed at its start.
        let conv_op = |s: &mut Self, e: ExprId| {
            conv::contextually_convert_to_bool(s, e).map_err(|err| {
                let at = s.begin_loc(e);
                s.emit(err.diag_at(s, at));
            })
        };
        let Ok(l2) = conv_op(self, l) else { return self.invalid_operands(l, r, loc) };
        let Ok(r2) = conv_op(self, r) else { return self.invalid_operands(l, r, loc) };
        let ty = self.truth_ty();
        self.builder().binary(op, l2, r2, ty, loc)
    }

    /// Resolves single-candidate overload operands and commits provisional
    /// template-id uses for a built-in binary operator (`None` when an operand
    /// is an unresolved overload set, which has been diagnosed).
    fn prepare_binary_operands(
        &mut self,
        op: BinaryOp,
        l: ExprId,
        r: ExprId,
    ) -> Option<(ExprId, ExprId)> {
        // [over.over]/1: an overload set needs a target; only an
        // assignment's right operand has one.
        let l = self.resolve_single_overload_candidate(l);
        let r = if op == BinaryOp::Assign { r } else { self.resolve_single_overload_candidate(r) };
        if self.check_overload_use(l) || (op != BinaryOp::Assign && self.check_overload_use(r)) {
            return None;
        }
        self.commit_template_id_use(l);
        if op != BinaryOp::Assign {
            self.commit_template_id_use(r);
        }
        Some((l, r))
    }

    /// Rejects bound-member or non-callable builtin operands on built-in
    /// binary operators other than `.*` / `->*` (clang `CheckPlaceholderExpr`).
    fn reject_binary_placeholder(&mut self, op: BinaryOp, l: ExprId, r: ExprId) -> bool {
        if matches!(op, BinaryOp::PtrMemD | BinaryOp::PtrMemI) {
            return false;
        }
        if let Some(&x) =
            [l, r].iter().find(|&&x| self.ast.exprs.get(x).ty() == QualType::BOUND_MEMBER)
        {
            self.diagnose_bound_member(x);
            return true;
        }
        let bad_l = self.check_builtin_fn_use(l);
        let bad_r = op != BinaryOp::Assign && self.check_builtin_fn_use(r);
        bad_l || bad_r
    }

    /// The built-in binary operator `op` ([expr.mul] .. [expr.comma]).
    pub(crate) fn builtin_binary(
        &mut self,
        op: BinaryOp,
        l: ExprId,
        r: ExprId,
        loc: Loc,
    ) -> ExprId {
        let Some((l, r)) = self.prepare_binary_operands(op, l, r) else {
            return self.recover_err(&[l, r], loc);
        };
        self.check_type_support_operands([l, r], loc);
        if self.reject_binary_placeholder(op, l, r) {
            return self.recover_err(&[l, r], loc);
        }
        self.check_arithmetic_null(op, l, r, loc);
        if !matches!(op, BinaryOp::Assign | BinaryOp::Comma | BinaryOp::PtrMemD | BinaryOp::PtrMemI)
            && (self.is_vector_type(self.ety(l)) || self.is_vector_type(self.ety(r)))
        {
            return self.vector_binary(op, l, r, loc);
        }
        if !matches!(
            op,
            BinaryOp::Assign
                | BinaryOp::Comma
                | BinaryOp::PtrMemD
                | BinaryOp::PtrMemI
                | BinaryOp::LAnd
                | BinaryOp::LOr
        ) && (self.is_sve_vector(self.ety(l)) || self.is_sve_vector(self.ety(r)))
        {
            return self.sve_binary(op, l, r, loc);
        }
        match op {
            BinaryOp::Assign => self.assign(l, r, loc),
            BinaryOp::MulAssign
            | BinaryOp::DivAssign
            | BinaryOp::RemAssign
            | BinaryOp::AddAssign
            | BinaryOp::SubAssign
            | BinaryOp::ShlAssign
            | BinaryOp::ShrAssign
            | BinaryOp::AndAssign
            | BinaryOp::XorAssign
            | BinaryOp::OrAssign => self.compound_assign(op, l, r, loc),
            BinaryOp::Comma => self.comma_binary(l, r, loc),
            BinaryOp::LAnd | BinaryOp::LOr => self.logical_binary(op, l, r, loc),
            BinaryOp::Add | BinaryOp::Sub => self.additive(op, l, r, loc),
            BinaryOp::Shl | BinaryOp::Shr => {
                let (lt, rt) = (self.value_ty(l), self.value_ty(r));
                let int_like = |s: &Self, t: QualType| {
                    s.ast.types.is_integral(t) || conv::is_unscoped_enum(s, t)
                };
                if !int_like(self, lt) || !int_like(self, rt) {
                    return self.invalid_operands(l, r, loc);
                }
                let l2 = conv::usual_unary_conversions(self, l);
                let r2 = conv::usual_unary_conversions(self, r);
                let ty = self.ety(l2);
                self.diagnose_shift_count(r2, ty, loc);
                self.builder().binary(op, l2, r2, ty, loc)
            }
            BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Rem
            | BinaryOp::And
            | BinaryOp::Xor
            | BinaryOp::Or => {
                let kind = if matches!(op, BinaryOp::And | BinaryOp::Xor | BinaryOp::Or) {
                    ArithConvKind::BitwiseOp
                } else {
                    ArithConvKind::Arithmetic
                };
                let (lt, rt) = (self.value_ty(l), self.value_ty(r));
                if !self.is_arith_operand(lt) || !self.is_arith_operand(rt) {
                    return self.invalid_operands(l, r, loc);
                }
                match conv::usual_arithmetic_conversions_kind(self, l, r, kind) {
                    Ok((l2, r2, ty)) => {
                        self.report_arith_warning(loc);
                        let needs_int = !matches!(op, BinaryOp::Mul | BinaryOp::Div);
                        if needs_int && !self.ast.types.is_integral(ty) {
                            return self.invalid_operands(l, r, loc);
                        }
                        if matches!(op, BinaryOp::Div | BinaryOp::Rem) {
                            self.detect_complex_division_precision_loss(op, r2, loc);
                            self.diagnose_division_by_zero(op, r2, loc);
                        }
                        self.builder().binary(op, l2, r2, ty, loc)
                    }
                    Err(err) => self.conv_failed(&err, l, r, loc),
                }
            }
            BinaryOp::LT
            | BinaryOp::GT
            | BinaryOp::LE
            | BinaryOp::GE
            | BinaryOp::EQ
            | BinaryOp::NE => self.comparison(op, l, r, loc),
            BinaryOp::Cmp => self.builtin_three_way(l, r, loc),
            BinaryOp::PtrMemD | BinaryOp::PtrMemI => self.act_on_ptr_mem(op, l, r, loc),
        }
    }

    /// clang 22 `DetectPrecisionLossInComplexDivision`: under
    /// `-fcomplex-arithmetic=promoted`, a complex divisor `r` (after the
    /// usual arithmetic conversions) whose floating element has no wider
    /// type holding twice its exponent range (`long double`,
    /// `__float128`) is recorded for the end-of-TU warning
    /// ([`Sema::diagnose_complex_division_precision_loss`]); `op` is `/`,
    /// `/=` or a remainder, which has no complex operand.
    fn detect_complex_division_precision_loss(&mut self, op: BinaryOp, r: ExprId, loc: Loc) {
        if !self.complex_promoted
            || self.clang_compat < 22
            || !matches!(op, BinaryOp::Div | BinaryOp::DivAssign)
        {
            return;
        }
        let Some(elem) = self.ast.types.as_complex(self.ety(r)) else { return };
        let Some(Err(wider)) = self.ast.types.complex_division_promotion(elem) else { return };
        let wider = self.ast.types.canonical(wider);
        let (first, list) = &mut self.complex_div_unmet;
        first.get_or_insert(loc);
        if let Some((_, n)) = list.iter_mut().find(|(t, _)| *t == wider) {
            *n += 1;
        } else {
            let n = list.len();
            list.push((wider, n));
        }
    }

    /// clang 22 `DiagnosePrecisionLossInComplexDivision` (the end of the
    /// translation unit, a precompiled header's too): one warning per
    /// wider type, all at the first such division, with the "additional
    /// uses" clause when its count is not 0.
    pub(crate) fn diagnose_complex_division_precision_loss(&mut self) {
        let (first, list) = std::mem::take(&mut self.complex_div_unmet);
        let Some(loc) = first else { return };
        for (_, n) in list {
            let d = self.diag(DiagId::sema_excess_precision_not_supported, loc);
            self.emit(d.arg(u32::from(n != 0)));
        }
    }

    /// clang's `-Wdivision-by-zero`: an integer divisor that folds to 0
    /// ([expr.mul]/4), a run-time behavior diagnostic
    /// (`DiagRuntimeBehavior` anchored at the divisor).
    fn diagnose_division_by_zero(&mut self, op: BinaryOp, r: ExprId, loc: Loc) {
        if self.runtime_diag_quiet() || !self.ast.types.is_integral(self.ety(r)) {
            return;
        }
        // A value-dependent divisor (`sizeof(T)`) has no value yet.
        if self.expr_is_value_dependent(r) {
            return;
        }
        if self.fold_int(r) == Some(0) {
            let what = if matches!(op, BinaryOp::Div | BinaryOp::DivAssign) {
                "division"
            } else {
                "remainder"
            };
            let msg =
                self.diag(DiagId::sema_division_by_zero, loc).arg(what).range(self.expr_range(r));
            self.diag_if_reachable(msg, r);
        }
    }

    /// clang's `-Wshift-count-negative`/`-Wshift-count-overflow`: a
    /// constant shift count outside `[0, width)` of the promoted left
    /// operand type `lty` ([expr.shift]/1), a run-time behavior
    /// diagnostic (clang `DiagnoseBadShiftValues`).
    ///
    /// clang folds the count as the operator is built (`EvaluateAsInt`),
    /// an immediate invocation's unvalued `ConstantExpr` included, and
    /// evaluates that invocation again at the end of the full-expression.
    /// Kiln evaluates a count that is one, under promotions, once: the
    /// result is kept for the end of the full-expression
    /// ([`Sema::prefold_immediate`], WP-1171).
    fn diagnose_shift_count(&mut self, r: ExprId, lty: QualType, loc: Loc) {
        if self.runtime_diag_quiet() {
            return;
        }
        let Some((width, _)) = int_info(&self.ast, lty) else { return };
        let mut c = r;
        while match self.ast.exprs.get(c).kind() {
            ExprKind::ParenExpr => true,
            ExprKind::ImplicitCastExpr => {
                matches!(self.ast.exprs.cast_kind(c), CastKind::IntegralCast | CastKind::NoOp)
            }
            _ => false,
        } {
            c = self.ast.exprs.operand(c);
        }
        let v = match self.prefold_immediate(c) {
            Some(v) => v.ok().and_then(|v| self.const_int(v)),
            None => self.fold_int(r),
        };
        let Some(v) = v else { return };
        let id = if v < 0 {
            DiagId::sema_shift_negative
        } else if v >= i128::from(width) {
            DiagId::sema_shift_gt_typewidth
        } else {
            return;
        };
        let msg = self.diag(id, loc).range(self.expr_range(r));
        self.diag_if_reachable(msg, r);
    }

    fn assign(&mut self, l: ExprId, r: ExprId, loc: Loc) -> ExprId {
        self.record_modified_param(l);
        if !self.check_modifiable(l, loc) {
            return self.recover_err(&[l, r], loc);
        }
        self.check_null_indirection(l);
        let lt = self.ety(l);
        let to = conv::strip_cv(self, lt);
        let conv = match conv::atomic_class_assign(self, to, r) {
            Some(x) => Ok(x),
            None => conv::implicit_convert(self, r, to, ConvCtx::Assignment),
        };
        let r2 = match conv {
            Ok(x) => x,
            Err(err) => {
                // An `_Atomic` target is checked as in C, at the operator
                // (clang `DiagnoseAssignmentResult`).
                let d = if self.ast.types.as_atomic(to).is_some()
                    || conv::c_assign::is_c_assign_diag(err.id)
                {
                    err.diag_at(self, loc)
                } else {
                    err.diag(self, r)
                };
                self.emit(d);
                match err.recovered {
                    Some(x) => x,
                    None => return self.recover_err(&[l, r], loc),
                }
            }
        };
        // clang `CheckAssignmentOperands`' lifetime check (spec/sema-class.md §5.6).
        self.check_assignment_lifetime(l, r2);
        let res = self.builder().binary(BinaryOp::Assign, l, r2, lt, loc);
        self.mark_bitfield_if(res, l);
        self.note_volatile_assign(l);
        res
    }

    fn compound_assign(&mut self, op: BinaryOp, l: ExprId, r: ExprId, loc: Loc) -> ExprId {
        // The operands are checked as for `E1 op E2` before `E1` is
        // checked to be modifiable (clang's `CreateBuiltinBinOp`).
        // An `_Atomic` target is checked by its value type (clang's
        // `CreateBuiltinBinOp` via `UsualArithmeticConversions`).
        let target_t = self.ety(l);
        let lt = self.ast.types.as_atomic(target_t).unwrap_or(target_t);
        let rt = self.ety(r);
        let rt = self.ast.types.as_atomic(rt).unwrap_or(rt);
        let (r2, lhs_ty, res_ty) = match op {
            BinaryOp::AddAssign | BinaryOp::SubAssign if self.ast.types.is_pointer(lt) => {
                if !self.is_index_operand(rt) {
                    return self.invalid_operands(l, r, loc);
                }
                if !self.check_pointer_arith(lt, loc) {
                    return self.recover_err(&[l, r], loc);
                }
                let r2 = conv::usual_unary_conversions(self, r);
                let p = conv::strip_cv(self, lt);
                (r2, p, p)
            }
            // [expr.ass]/6: `b += p` is `b = b + p`, and only a `bool`
            // takes the pointer back ([conv.bool]); the computation is the
            // promoted `b` plus `p` (clang's `CheckAdditionOperands` with
            // `CompLHSTy`, then `CheckAssignmentOperands`).
            BinaryOp::AddAssign
                if (self.ast.types.is_pointer(rt) || self.ast.types.is_array(rt))
                    && self.ast.types.same_unqualified(lt, QualType::BOOL) =>
            {
                let r2 = conv::usual_unary_conversions(self, r);
                let p = conv::strip_cv(self, self.ety(r2));
                if !self.check_pointer_arith(p, loc) {
                    return self.recover_err(&[l, r], loc);
                }
                (r2, QualType::INT, p)
            }
            BinaryOp::ShlAssign | BinaryOp::ShrAssign => {
                let int_like = |s: &Self, t: QualType| {
                    s.ast.types.is_integral(t) || conv::is_unscoped_enum(s, t)
                };
                if !int_like(self, lt) || !int_like(self, rt) {
                    return self.invalid_operands(l, r, loc);
                }
                let r2 = conv::usual_unary_conversions(self, r);
                let bw = conv::bit_field_width(self, l);
                let base = conv::strip_cv(self, lt);
                let p = conv::promoted_type(self, base, bw).unwrap_or(base);
                // clang `CheckShiftOperands` with `IsCompAssign`.
                self.diagnose_shift_count(r2, p, loc);
                (r2, p, p)
            }
            _ => {
                if !self.is_arith_operand(lt) || !self.is_arith_operand(rt) {
                    return self.invalid_operands(l, r, loc);
                }
                match conv::usual_arithmetic_conversions_kind(
                    self,
                    l,
                    r,
                    ArithConvKind::CompoundAssign,
                ) {
                    Ok((_, r2, ty)) => {
                        self.report_arith_warning(loc);
                        let needs_int = !matches!(
                            op,
                            BinaryOp::MulAssign
                                | BinaryOp::DivAssign
                                | BinaryOp::AddAssign
                                | BinaryOp::SubAssign
                        );
                        if needs_int && !self.ast.types.is_integral(ty) {
                            return self.invalid_operands(l, r, loc);
                        }
                        // clang `CheckMultiplyDivideOperands` /
                        // `CheckRemainderOperands` with `IsCompAssign`.
                        if matches!(op, BinaryOp::DivAssign | BinaryOp::RemAssign) {
                            self.detect_complex_division_precision_loss(op, r2, loc);
                            self.diagnose_division_by_zero(op, r2, loc);
                        }
                        (r2, ty, ty)
                    }
                    Err(err) => return self.conv_failed(&err, l, r, loc),
                }
            }
        };
        if !self.check_modifiable(l, loc) {
            return self.recover_err(&[l, r], loc);
        }
        self.check_null_indirection(l);
        // [expr.ass]/6: the result `E1 op E2` is assigned back to `E1`. An
        // arithmetic computation type converts implicitly to any arithmetic
        // left type, but not to an unscoped enumeration ([conv.prom]/3
        // promoted it), so `e += 1` is ill-formed (clang's
        // `CheckAssignmentOperands` with the computation result type).
        // In C the result converts as by assignment, to an enumeration or
        // from a complex type too (C17 6.5.16.2p3, 6.5.16.1p1).
        let real_from_complex =
            self.ast.types.as_complex(res_ty).is_some() && self.ast.types.as_complex(lt).is_none();
        if !self.is_c()
            && (real_from_complex || conv::is_unscoped_enum(self, lt))
            && !self.ast.types.same_unqualified(res_ty, conv::strip_cv(self, lt))
        {
            let msg = self.diag(DiagId::sema_assign_incompatible, loc).diff_args(self, lt, res_ty);
            self.emit(msg);
            return self.recover_err(&[l, r], loc);
        }
        // P1467 [conv.double]/1: the result converts back to `E1`'s type
        // (GCC: diagnosed at `E2`).
        conv::fp_rank_check(self, r, res_ty, conv::strip_cv(self, lt));
        self.check_assignment_lifetime(l, r2);
        let res = self.builder().compound_assign(op, l, r2, target_t, lhs_ty, res_ty, loc);
        self.mark_bitfield_if(res, l);
        res
    }

    fn additive(&mut self, op: BinaryOp, l: ExprId, r: ExprId, loc: Loc) -> ExprId {
        let (lt0, rt0) = (self.ety(l), self.ety(r));
        let l2 = conv::decay(self, l);
        let r2 = conv::decay(self, r);
        let (lt, rt) = (self.ety(l2), self.ety(r2));
        let (lp, rp) = (self.ast.types.is_pointer(lt), self.ast.types.is_pointer(rt));
        if lp && rp {
            if op != BinaryOp::Sub {
                return self.invalid_operands(l, r, loc);
            }
            let (a, b) = (self.ast.types.pointee(lt), self.ast.types.pointee(rt));
            // C: pointers to compatible types (C23 6.5.7p3), so
            // `int (*)[m] - int (*)[n]` is valid (two variable length
            // array types of compatible element types are compatible,
            // 6.7.7.3p6); C++: the same type ([expr.add]/2.2, clang
            // `CheckSubtractionOperands`).
            let same = match (a, b) {
                (Some(a), Some(b)) if self.is_c() => {
                    let t = &self.ast.types;
                    let (a, b) = (t.canonical(a).without_quals(), t.canonical(b).without_quals());
                    conv::c_assign::compatible(self, a, b)
                }
                (Some(a), Some(b)) => self.ast.types.same_unqualified(a, b),
                _ => false,
            };
            // clang `CheckSubtractionOperands`: the pointee check runs
            // after an incompatibility too.
            if !same {
                let msg = self
                    .diag(DiagId::sema_sub_ptr_compatible, loc)
                    .arg(self.ty_arg(lt))
                    .arg(self.ty_arg(rt));
                self.emit(msg);
            }
            if !self.check_pointer_pair_arith(lt, rt, loc) || !same {
                return self.recover_err(&[l2, r2], loc);
            }
            // [expr.add]/5 (a zero-size object: GNU zero-length arrays and
            // empty C structs; clang also counts a variable length array,
            // whose static size is zero): clang `CheckSubtractionOperands`'
            // `warn_sub_ptr_zero_size_types`, on the right pointee.
            if let Some(b) = b
                && self.zero_size_pointee(b)
            {
                let shown = self.ast.types.pointee_sugared(rt).unwrap_or(b);
                let msg = self
                    .diag(DiagId::sema_sub_ptr_zero_size_types, loc)
                    .arg(self.ty_arg(shown.without_quals()));
                self.emit(msg);
            }
            let ty = self.ptrdiff_type();
            return self.builder().binary(op, l2, r2, ty, loc);
        }
        if lp && self.is_index_operand(rt) {
            if !self.check_pointer_arith(lt, loc) {
                return self.recover_err(&[l2, r2], loc);
            }
            let r3 = conv::usual_unary_conversions(self, r2);
            return self.builder().binary(op, l2, r3, lt, loc);
        }
        if rp && self.is_index_operand(lt) && op == BinaryOp::Add {
            if !self.check_pointer_arith(rt, loc) {
                return self.recover_err(&[l2, r2], loc);
            }
            let l3 = conv::usual_unary_conversions(self, l2);
            return self.builder().binary(op, l3, r2, rt, loc);
        }
        if lp || rp {
            return self.invalid_operands(l, r, loc);
        }
        if !self.is_arith_operand(lt) || !self.is_arith_operand(rt) {
            return self.invalid_operands(l, r, loc);
        }
        match conv::usual_arithmetic_conversions_decayed(
            self,
            l2,
            r2,
            lt0,
            rt0,
            ArithConvKind::Arithmetic,
        ) {
            Ok((l3, r3, ty)) => {
                self.report_arith_warning(loc);
                self.builder().binary(op, l3, r3, ty, loc)
            }
            Err(err) => self.conv_failed(&err, l, r, loc),
        }
    }

    /// The composite pointer type of two pointer operands
    /// ([expr.type]/4), converting the operands to it.
    pub(crate) fn composite_pointer(
        &mut self,
        l: ExprId,
        r: ExprId,
    ) -> Option<(ExprId, ExprId, QualType)> {
        let (lt, rt) = (self.ety(l), self.ety(r));
        // [expr.type]/4 applies alike to pointers to members.
        let ptr = |s: &Self, t: QualType| s.ast.types.is_pointer(t) || s.is_member_pointer(t);
        let (lp, rp) = (
            self.ast.types.is_pointer(lt) || self.is_nullptr_type(lt),
            self.ast.types.is_pointer(rt) || self.is_nullptr_type(rt),
        );
        let (lmp, rmp) = (self.is_member_pointer(lt), self.is_member_pointer(rt));
        let (lnull, rnull) =
            (conv::is_null_pointer_constant(self, l), conv::is_null_pointer_constant(self, r));
        // C++98: a zero integral constant expression ([conv.ptr]/1).
        let lnull = lnull || (ptr(self, rt) && conv::cxx98_zero_constant(self, l, rt));
        let rnull = rnull || (ptr(self, lt) && conv::cxx98_zero_constant(self, r, lt));
        if self.is_nullptr_type(lt) && self.is_nullptr_type(rt) {
            return Some((l, r, lt));
        }
        if ptr(self, lt) && (rnull || self.is_nullptr_type(rt)) {
            let r2 = conv::implicit_convert(self, r, lt, ConvCtx::Comparison).ok()?;
            return Some((l, r2, lt));
        }
        if ptr(self, rt) && (lnull || self.is_nullptr_type(lt)) {
            let l2 = conv::implicit_convert(self, l, rt, ConvCtx::Comparison).ok()?;
            return Some((l2, r, rt));
        }
        if self.is_nullptr_type(lt) && rnull {
            let r2 = conv::implicit_convert(self, r, lt, ConvCtx::Comparison).ok()?;
            return Some((l, r2, lt));
        }
        if self.is_nullptr_type(rt) && lnull {
            let l2 = conv::implicit_convert(self, l, rt, ConvCtx::Comparison).ok()?;
            return Some((l2, r, rt));
        }
        if !((lp && rp) || (lmp && rmp)) {
            return None;
        }
        if self.ast.types.same_type(lt, rt) {
            return Some((l, r, lt));
        }
        // C17 6.5.8p2, 6.5.9p2: pointers to compatible types (6.2.7). Two
        // pointers to variable length arrays are never the same type --
        // each VLA type is its own node -- but are compatible whenever
        // their elements are, as `int (*)[n]` and `int (*)[m]` are.
        if self.is_c() && lp && rp && conv::c_assign::compatible(self, lt, rt) {
            return Some((l, r, lt));
        }
        if conv::standard_conversion(self, r, lt, ConvCtx::Comparison).is_some() {
            let r2 = conv::implicit_convert(self, r, lt, ConvCtx::Comparison).ok()?;
            return Some((l, r2, lt));
        }
        if conv::standard_conversion(self, l, rt, ConvCtx::Comparison).is_some() {
            let l2 = conv::implicit_convert(self, l, rt, ConvCtx::Comparison).ok()?;
            return Some((l2, r, rt));
        }
        // /4.6: similar types (any depth) give their cv-combined type,
        // `int **` and `const int **` give `const int *const *`.
        if let Some(to) = conv::cv_combined_type(self, lt, rt)
            && conv::standard_conversion(self, l, to, ConvCtx::Comparison).is_some()
            && conv::standard_conversion(self, r, to, ConvCtx::Comparison).is_some()
        {
            let l2 = conv::implicit_convert(self, l, to, ConvCtx::Comparison).ok()?;
            let r2 = conv::implicit_convert(self, r, to, ConvCtx::Comparison).ok()?;
            return Some((l2, r2, to));
        }
        self.cv_combined_pointer(l, r, lt, rt)
    }

    /// [expr.type]/4.3, /4.5 at one level: `void*` and `const T*` give
    /// `const void*`, `Base*` and `const Derived*` give `const Base*` -- a
    /// pointer to either pointee with both sides' cv-qualifiers, if both
    /// operands convert to it. For pointers to members (/4.6), `int B::*`
    /// and `const int D::*` give `const int D::*` the same way.
    fn cv_combined_pointer(
        &mut self,
        l: ExprId,
        r: ExprId,
        lt: QualType,
        rt: QualType,
    ) -> Option<(ExprId, ExprId, QualType)> {
        let types = &self.ast.types;
        let (lpe, rpe) = (types.pointee(lt)?, types.pointee(rt)?);
        let cv = types.effective_quals(lpe) | types.effective_quals(rpe);
        let class_of = |s: &Self, t: QualType| match s.ast.types.canonical_view(t) {
            TypeView::MemberPointer { class, .. } => Some(class),
            _ => None,
        };
        for (side, class) in [(lpe, class_of(self, lt)), (rpe, class_of(self, rt))] {
            let pointee = self.ast.types.unqualified(side);
            let pointee = self.ast.types.qualify(pointee, cv);
            let to = match class {
                Some(c) => self.ast.types.member_pointer(pointee, c),
                None => self.ast.types.pointer_to(pointee),
            };
            if conv::standard_conversion(self, l, to, ConvCtx::Comparison).is_some()
                && conv::standard_conversion(self, r, to, ConvCtx::Comparison).is_some()
            {
                let l2 = conv::implicit_convert(self, l, to, ConvCtx::Comparison).ok()?;
                let r2 = conv::implicit_convert(self, r, to, ConvCtx::Comparison).ok()?;
                return Some((l2, r2, to));
            }
        }
        None
    }

    /// An equality or relational comparison of two arrays (clang's
    /// `diagnoseTautologicalComparison`, array part): ill-formed in C++26
    /// ([expr.eq]/2, [expr.rel]/2, P2865; clang's `DefaultError`
    /// `-Warray-compare-cxx26`), deprecated in C++20 and C++23
    /// ([depr.array.comp]; `-Warray-compare` when that warning is off),
    /// `-Warray-compare` before. Then, where run-time behavior is
    /// diagnosed, clang's `warn_comparison_always` when both operands name
    /// variables: distinct ones never compare equal, one is a
    /// self-comparison. Not in a template instantiation (clang checks the
    /// definition only), constraint satisfaction included: clang's
    /// `inTemplateInstantiation` counts a `ConstraintsCheck` frame, so
    /// libc++'s `equality_comparable<int[5]>` holds (WP-446).
    fn diagnose_array_comparison(&mut self, op: BinaryOp, l: ExprId, r: ExprId, loc: Loc) {
        if self.inst.stack.in_instantiation_record() {
            return;
        }
        let (ls, rs) = (self.ignore_paren_imp_casts(l), self.ignore_paren_imp_casts(r));
        if !self.ast.types.is_array(self.ety(ls)) || !self.ast.types.is_array(self.ety(rs)) {
            return;
        }
        let id = if self.std >= kiln_lex::Std::Cxx26 {
            DiagId::sema_array_comparison_cxx26
        } else if self.std >= kiln_lex::Std::Cxx20
            && self.diags.is_enabled_at(DiagId::sema_depr_array_comparison, loc)
        {
            DiagId::sema_depr_array_comparison
        } else {
            DiagId::sema_array_comparison
        };
        let msg = self.diag(id, loc).range(self.expr_range(l)).range(self.expr_range(r));
        self.emit(msg);
        let var = |s: &Self, e: ExprId| {
            (s.ast.exprs.get(e).kind() == ExprKind::DeclRefExpr)
                .then(|| s.ast.exprs.decl(e))
                .filter(|&d| {
                    s.kind_of(d) == DeclKind::Var
                        && s.ast.decls.get(d).ty().is_some_and(|t| !s.ast.types.is_reference(t))
                })
        };
        let (Some(ld), Some(rd)) = (var(self, ls), var(self, rs)) else { return };
        // clang's `%select`s: self-|array, a constant|true|false.
        let (what, result) = if ld == rd {
            (0, if matches!(op, BinaryOp::EQ | BinaryOp::LE | BinaryOp::GE) { 1 } else { 2 })
        } else {
            let result = match op {
                BinaryOp::EQ => 2,
                BinaryOp::NE => 1,
                _ => 0,
            };
            (1, result)
        };
        let msg = self.diag(DiagId::sema_comparison_always, loc).arg(what).arg(result);
        self.diag_runtime_behavior_now(msg);
    }

    /// clang `Expr::isSameComparisonOperand` (simplified): through
    /// parentheses and implicit conversions, the same variable, `this`,
    /// or the same member of the same such operand.
    fn same_comparison_operand(&self, l: ExprId, r: ExprId) -> bool {
        let (l, r) = (self.ignore_paren_imp_casts(l), self.ignore_paren_imp_casts(r));
        let (ln, rn) = (self.ast.exprs.get(l), self.ast.exprs.get(r));
        if ln.kind() != rn.kind() {
            return false;
        }
        match ln.kind() {
            ExprKind::CXXThisExpr => true,
            ExprKind::DeclRefExpr => {
                let d = self.ast.exprs.decl(l);
                d == self.ast.exprs.decl(r)
                    && matches!(self.kind_of(d), DeclKind::Var | DeclKind::ParmVar)
            }
            ExprKind::MemberExpr => {
                self.ast.exprs.decl(l) == self.ast.exprs.decl(r)
                    && ln.has(ExprFlags::ARROW) == rn.has(ExprFlags::ARROW)
                    && self.kind_of(self.ast.exprs.decl(l)) == DeclKind::Field
                    && self.same_comparison_operand(
                        self.ast.exprs.operand(l),
                        self.ast.exprs.operand(r),
                    )
            }
            _ => false,
        }
    }

    /// clang `diagnoseTautologicalComparison`, self-comparison part:
    /// `x == x` of a non-floating type always evaluates to `true`
    /// (`==`, `<=`, `>=`), `false` (`!=`, `<`, `>`) or
    /// `std::strong_ordering::equal` (`<=>`), where run-time behavior is
    /// diagnosed. Not in a template instantiation nor from a macro; a
    /// class operand only at clang 22, where an operator without a viable
    /// candidate is checked as a built-in comparison (spec/sema.md §1.1).
    /// Arrays are `diagnose_array_comparison`'s. A vector comparison is
    /// checked after its operands are converted (clang
    /// `CheckVectorCompareOperands`), except a floating vector (clang's
    /// `hasFloatingRepresentation`).
    pub(crate) fn diagnose_self_comparison(
        &mut self,
        op: BinaryOp,
        l: ExprId,
        r: ExprId,
        loc: Loc,
    ) {
        if self.inst.stack.depth() > 0 || !self.same_comparison_operand(l, r) {
            return;
        }
        let t = self.ety(self.ignore_paren_imp_casts(l));
        let ty = &self.ast.types;
        if ty.is_array(t)
            || ty.is_floating(t)
            || ty.as_complex(t).is_some()
            || self.vector_parts(t).is_some_and(|v| ty.is_floating(v.elem))
            || (ty.as_record(t).is_some() && self.clang_compat < 22)
            || self.is_nullptr_type(t)
            || self.is_dependent_type(t)
        {
            return;
        }
        let begin_macro = |s: &Self, e: ExprId| s.begin_loc(e).is_macro();
        if loc.is_macro() || begin_macro(self, l) || begin_macro(self, r) {
            return;
        }
        let result = match op {
            BinaryOp::EQ | BinaryOp::LE | BinaryOp::GE => 1,
            BinaryOp::NE | BinaryOp::LT | BinaryOp::GT => 2,
            BinaryOp::Cmp => 3,
            _ => return,
        };
        let msg = self.diag(DiagId::sema_comparison_always, loc).arg(0).arg(result);
        self.diag_runtime_behavior_now(msg);
    }

    fn comparison(&mut self, op: BinaryOp, l: ExprId, r: ExprId, loc: Loc) -> ExprId {
        self.diagnose_array_comparison(op, l, r, loc);
        self.diagnose_self_comparison(op, l, r, loc);
        if matches!(op, BinaryOp::EQ | BinaryOp::NE) {
            self.diagnose_always_non_null_compare(op == BinaryOp::EQ, l, r);
        }
        let (lt0, rt0) = (self.ety(l), self.ety(r));
        let l2 = conv::decay(self, l);
        let r2 = conv::decay(self, r);
        let (lt, rt) = (self.ety(l2), self.ety(r2));
        if !self.misaligned.is_empty()
            && self.ast.types.is_pointer(lt)
            && self.ast.types.is_pointer(rt)
        {
            // clang converts both pointer operands to their composite
            // pointer type as initializations (`-Waddress-of-packed-member`).
            self.discard_misaligned_member_address(lt, l2);
            self.discard_misaligned_member_address(rt, r2);
        }
        if self.is_member_pointer(lt) || self.is_member_pointer(rt) {
            return self.member_pointer_comparison(op, l2, r2, loc);
        }
        // [expr.eq]/7 (P2996): two `std::meta::info` operands compare
        // equal when they reflect the same entity; nothing converts.
        if self.is_meta_info(lt) || self.is_meta_info(rt) {
            if self.is_meta_info(lt)
                && self.is_meta_info(rt)
                && matches!(op, BinaryOp::EQ | BinaryOp::NE)
            {
                let ty = self.truth_ty();
                return self.builder().binary(op, l2, r2, ty, loc);
            }
            return self.invalid_operands(l, r, loc);
        }
        if self.is_c()
            && let Some(res) = self.c_pointer_comparison(op, (l, r), (l2, r2), loc)
        {
            return res;
        }
        let ptr_like = |s: &Self, t: QualType| s.ast.types.is_pointer(t) || s.is_nullptr_type(t);
        if ptr_like(self, lt) || ptr_like(self, rt) {
            if !matches!(op, BinaryOp::EQ | BinaryOp::NE) {
                // [expr.rel]/1: the operands of a relational operator have
                // arithmetic, enumeration or pointer type, so a
                // `std::nullptr_t` operand is `invalid operands` (CWG583)
                // and a null pointer constant does not convert to the other
                // side's pointer type ([expr.rel]/3 applies only when both
                // are pointers): clang's `CheckCompareOperands`.
                if self.is_nullptr_type(lt) || self.is_nullptr_type(rt) {
                    return self.invalid_operands(l2, r2, loc);
                }
                let (lp, rp) = (self.ast.types.is_pointer(lt), self.ast.types.is_pointer(rt));
                let int = |s: &Self, t: QualType| s.ast.types.is_integral(t);
                let null_int = (lp && int(self, rt) && conv::is_null_pointer_constant(self, r2))
                    || (rp && int(self, lt) && conv::is_null_pointer_constant(self, l2));
                if null_int {
                    let msg = self
                        .diag(DiagId::sema_ordered_pointer_zero, loc)
                        .arg(self.ty_arg(lt))
                        .arg(self.ty_arg(rt));
                    self.emit(msg);
                    return self.recover_err(&[l2, r2], loc);
                }
            }
            if let Some((l3, r3, _)) = self.composite_pointer(l2, r2) {
                let ty = self.truth_ty();
                return self.builder().binary(op, l3, r3, ty, loc);
            }
            let int_like = |s: &Self, t: QualType| s.is_integral_or_enum(t);
            let id = if (ptr_like(self, lt) && int_like(self, rt))
                || (ptr_like(self, rt) && int_like(self, lt))
            {
                DiagId::sema_comparison_pointer_integer
            } else if ptr_like(self, lt) && ptr_like(self, rt) {
                DiagId::sema_comparison_distinct_pointers
            } else {
                DiagId::sema_invalid_operands
            };
            let msg = self
                .diag(id, loc)
                .arg(self.ty_arg(lt))
                .arg(self.ty_arg(rt))
                .range(self.expr_range(l))
                .range(self.expr_range(r));
            self.emit(msg);
            return self.recover_err(&[l2, r2], loc);
        }
        if !self.is_scalar(lt) || !self.is_scalar(rt) {
            return self.invalid_operands(l, r, loc);
        }
        let complex =
            self.ast.types.as_complex(lt).is_some() || self.ast.types.as_complex(rt).is_some();
        if complex && !matches!(op, BinaryOp::EQ | BinaryOp::NE) {
            return self.invalid_operands(l, r, loc);
        }
        match conv::usual_arithmetic_conversions_decayed(
            self,
            l2,
            r2,
            lt0,
            rt0,
            ArithConvKind::Comparison,
        ) {
            Ok((l3, r3, _)) => {
                self.report_arith_warning(loc);
                let ty = self.truth_ty();
                self.builder().binary(op, l3, r3, ty, loc)
            }
            Err(err) => self.conv_failed(&err, l, r, loc),
        }
    }

    pub(crate) fn is_member_pointer(&self, t: QualType) -> bool {
        matches!(self.ast.types.canonical_view(t), TypeView::MemberPointer { .. })
    }

    /// For a pointer-to-member type `t`, whether it points to a member
    /// function (`Some(true)`) or a data member (`Some(false)`).
    fn member_pointer_to_fn(&self, t: QualType) -> Option<bool> {
        match self.ast.types.canonical_view(t) {
            TypeView::MemberPointer { pointee, .. } => Some(self.ast.types.is_function(pointee)),
            _ => None,
        }
    }

    /// A comparison with a pointer-to-member operand (`l` and `r` already
    /// decayed), clang's `CheckCompareOperands` order: only `==` and `!=`
    /// are defined ([expr.rel]/2 does not cover member pointers, so `<`
    /// is `invalid operands`); a null pointer constant on the other side
    /// converts to the member pointer type (`NullToMemberPointer`,
    /// [expr.eq]/4); two member pointers are brought to their composite
    /// pointer type ([expr.type]/4: the derived class's member pointer,
    /// `BaseToDerivedMemberPointer`, [conv.mem]/2). No composite type,
    /// or a pointer on the other side, is `comparison of distinct pointer
    /// types`; anything else is `invalid operands`.
    fn member_pointer_comparison(
        &mut self,
        op: BinaryOp,
        l: ExprId,
        r: ExprId,
        loc: Loc,
    ) -> ExprId {
        if !matches!(op, BinaryOp::EQ | BinaryOp::NE) {
            return self.invalid_operands(l, r, loc);
        }
        let (lt, rt) = (self.ety(l), self.ety(r));
        let (lmp, rmp) = (self.is_member_pointer(lt), self.is_member_pointer(rt));
        let to_null = |s: &mut Self, e: ExprId, to: QualType| {
            conv::implicit_convert(s, e, to, ConvCtx::Comparison).ok()
        };
        if lmp
            && !rmp
            && (conv::is_null_pointer_constant(self, r) || conv::cxx98_zero_constant(self, r, lt))
            && let Some(r2) = to_null(self, r, lt)
        {
            return self.builder().binary(op, l, r2, QualType::BOOL, loc);
        }
        if rmp
            && !lmp
            && (conv::is_null_pointer_constant(self, l) || conv::cxx98_zero_constant(self, l, rt))
            && let Some(l2) = to_null(self, l, rt)
        {
            return self.builder().binary(op, l2, r, QualType::BOOL, loc);
        }
        if lmp && rmp {
            if self.ast.types.same_type(lt, rt) {
                return self.builder().binary(op, l, r, QualType::BOOL, loc);
            }
            // The composite type is the operand type the other operand
            // converts to; a conversion that exists but is ill-formed
            // (through a virtual base, ambiguous) is diagnosed at the
            // converted operand before the comparison itself, as clang does.
            let pair = if conv::standard_conversion(self, r, lt, ConvCtx::Comparison).is_some() {
                Some((r, lt, true))
            } else if conv::standard_conversion(self, l, rt, ConvCtx::Comparison).is_some() {
                Some((l, rt, false))
            } else {
                None
            };
            if let Some((e, to, right)) = pair {
                match conv::implicit_convert(self, e, to, ConvCtx::Comparison) {
                    Ok(e2) => {
                        let (l2, r2) = if right { (l, e2) } else { (e2, r) };
                        return self.builder().binary(op, l2, r2, QualType::BOOL, loc);
                    }
                    Err(err) => {
                        let at = self.begin_loc(e);
                        self.emit_conv_error(err, at);
                    }
                }
            }
        }
        let pointer_like =
            |s: &Self, t: QualType| s.ast.types.is_pointer(t) || s.is_member_pointer(t);
        if !(pointer_like(self, lt) && pointer_like(self, rt)) {
            return self.invalid_operands(l, r, loc);
        }
        let msg = self
            .diag(DiagId::sema_comparison_distinct_pointers, loc)
            .arg(self.ty_arg(lt))
            .arg(self.ty_arg(rt));
        self.emit(msg);
        self.recover_err(&[l, r], loc)
    }

    /// `c ? t : f` ([expr.cond]).
    #[allow(
        clippy::too_many_lines,
        reason = "the operand checks, conversions, and arm selection places meet here"
    )]
    pub fn act_on_conditional(&mut self, c: ExprId, t: ExprId, f: ExprId, loc: Loc) -> ExprId {
        let invalid_member = self.unevaluated > 0
            && (self.reject_objectless_method(c)
                | self.reject_objectless_method(t)
                | self.reject_objectless_method(f));
        if invalid_member || self.is_err_expr(c) || self.is_err_expr(t) || self.is_err_expr(f) {
            return self.recover_err(&[c, t, f], loc);
        }
        // clang's `CheckConditionalOperands`: `CheckPlaceholderExpr` on
        // the condition and both operands first (a bound member function
        // is recovered by calling it, [expr.ref]/7.3.2).
        let (c, t, f) = (
            self.recover_bound_member(c),
            self.recover_bound_member(t),
            self.recover_bound_member(f),
        );
        if self.is_err_expr(c) || self.is_err_expr(t) || self.is_err_expr(f) {
            return self.recover_err(&[c, t, f], loc);
        }
        let t = self.resolve_single_overload_candidate(t);
        let f = self.resolve_single_overload_candidate(f);
        // An operand that is still an overload set has no target
        // ([over.over]/1 lists no conditional operand): clang's
        // `CheckPlaceholderExpr` reports the first and stops.
        if self.check_overload_use(t) || self.check_overload_use(f) {
            return self.recover_err(&[c, t, f], loc);
        }
        self.commit_template_id_use(t);
        self.commit_template_id_use(f);
        let bad_t = self.check_builtin_fn_use(t);
        let bad_f = self.check_builtin_fn_use(f);
        if bad_t || bad_f {
            return self.recover_err(&[c, t, f], loc);
        }
        // The GNU element-wise conditional (clang `CXXCheckConditionalOperands`).
        if !self.expr_is_type_dependent(c) {
            let ct = self.ety(c);
            if self.is_vector_condition(ct) {
                return self.act_on_vector_conditional(c, t, f, loc);
            }
            if self.is_sve_condition(ct) {
                return self.sve_conditional(c, t, f, loc);
            }
        }
        let c2 = if self.expr_is_type_dependent(c) {
            c
        } else {
            match conv::contextually_convert_to_bool(self, c) {
                Ok(x) => x,
                Err(err) => {
                    let d = err.diag(self, c);
                    self.emit(d);
                    return self.recover_err(&[c, t, f], loc);
                }
            }
        };
        // [temp.dep.expr]/1: type-dependent if any operand is, the
        // condition included.
        if self.expr_is_type_dependent(c)
            || self.expr_is_type_dependent(t)
            || self.expr_is_type_dependent(f)
        {
            return self.builder().dependent_conditional(c2, t, f, loc);
        }
        if self.is_c()
            && let Some(res) = self.c_conditional(CondOps { c, c2, t, f, loc })
        {
            return res;
        }
        let (tt, ft) = (self.ety(t), self.ety(f));
        if self.ast.types.is_void(tt) || self.ast.types.is_void(ft) {
            return self.void_conditional(CondOps { c, c2, t, f, loc });
        }
        // [expr.cond]/4: operands of different types, one of class type:
        // each is tried as converted to match the other; exactly one
        // conversion is applied (clang `TryClassUnification`).
        let (t, f, mut unify_attempts) = if !self.ast.types.same_type(tt, ft)
            && (self.ast.types.as_record(tt).is_some() || self.ast.types.as_record(ft).is_some())
        {
            match self.unify_class_arms(CondOps { c, c2, t, f, loc }) {
                Ok(x) => x,
                Err(res) => return res,
            }
        } else {
            (t, f, [crate::written_keys::AttemptBuf::new(), crate::written_keys::AttemptBuf::new()])
        };
        let ops = CondOps { c, c2, t, f, loc };
        if let Some(res) = self.same_category_conditional(ops) {
            self.propagate_cond_arm_attempts(unify_attempts);
            return res;
        }
        // [expr.cond]/6: arms still of different types, one of class
        // type: overload resolution over the built-in `operator?:`
        // candidates converts them.
        let (tt, ft) = (self.ety(t), self.ety(f));
        let ops = if !self.ast.types.same_unqualified(tt, ft)
            && (self.ast.types.as_record(tt).is_some() || self.ast.types.as_record(ft).is_some())
        {
            let carried = std::mem::take(&mut unify_attempts);
            match self.overload_class_arms(ops, carried) {
                Ok((t, f)) => CondOps { c, c2, t, f, loc },
                Err(res) => return res,
            }
        } else {
            ops
        };
        if let Some(res) = self.arith_conditional(ops) {
            self.propagate_cond_arm_attempts(unify_attempts);
            return res;
        }
        self.propagate_cond_arm_attempts(unify_attempts);
        self.other_conditional(ops)
    }

    /// [expr.cond]/2: a `void` operand. Exactly one throw-expression gives
    /// the other operand's type and value category (/2.1); both `void`
    /// give `void` (/2.2); otherwise ill-formed.
    fn void_conditional(&mut self, o: CondOps) -> ExprId {
        let CondOps { c, c2, t, f, loc } = o;
        let (tt, ft) = (self.ety(t), self.ety(f));
        let (tv, fv) = (self.ast.types.is_void(tt), self.ast.types.is_void(ft));
        let (tthrow, fthrow) = (self.is_throw_expr(t), self.is_throw_expr(f));
        if tthrow != fthrow {
            let other = if tthrow { f } else { t };
            let ty = self.ety(other);
            let res = self.builder().conditional(c2, t, f, ty, loc);
            if self.is_bitfield(other) {
                self.ast.exprs.mark_bitfield(res);
            }
            return res;
        }
        if tv && fv {
            return self.builder().conditional(c2, t, f, QualType::VOID, loc);
        }
        let msg = self
            .diag(DiagId::sema_conditional_void_nonvoid, loc)
            .arg(if tv { "0" } else { "1" })
            .arg(self.ty_arg(if tv { ft } else { tt }));
        self.emit(msg);
        self.recover_err(&[c, t, f], loc)
    }

    /// Selection place for a single conditional-operator arm expression:
    /// prefers `arm`'s own operand row (`ExprRow`/`Expr`/`Oper`), then its
    /// type place (for temporary objects/casts). Never falls back to the other
    /// arm or the enclosing function's return type.
    fn cond_arm_place(&self, arm: ExprId) -> Option<crate::performer::Performer> {
        let p = self.ignore_paren_casts(arm);
        self.expr_row_performer(arm)
            .or_else(|| self.expr_type_performer(arm))
            .or_else(|| (p != arm).then(|| self.expr_row_performer(p)).flatten())
            .or_else(|| (p != arm).then(|| self.expr_type_performer(p)).flatten())
            .or_else(|| {
                self.pattern_node_performer(
                    kiln_ast::written_refs::PatternNode::Expr(p),
                    crate::performer::SiteKind::ExprRow,
                )
            })
    }

    /// True if `e` (unwrapping outer implicit casts) is a user-defined
    /// conversion cast (`ConstructorConversion` or `UserDefinedConversion`).
    fn is_udc_cast_expr(&self, mut e: ExprId) -> bool {
        for _ in 0..4 {
            if self.ast.exprs.get(e).kind() == ExprKind::ImplicitCastExpr {
                if matches!(
                    self.ast.exprs.cast_kind(e),
                    CastKind::UserDefinedConversion | CastKind::ConstructorConversion
                ) {
                    return true;
                }
                e = self.ast.exprs.operand(e);
            } else {
                break;
            }
        }
        false
    }

    /// Propagates any leftover per-arm conditional attempts to the enclosing
    /// collector/scope.
    fn propagate_cond_arm_attempts(&mut self, [mut a0, a1]: [crate::written_keys::AttemptBuf; 2]) {
        self.merge_attempts(&mut a0, a1);
        if !a0.is_empty() {
            self.propagate_selection_attempts(a0);
        }
    }

    /// Records a `ConditionalArm` token-less row at `?` location `loc` when
    /// `-fkiln-written-ref-keys` is enabled, arm `arm_index` (`0` = true,
    /// `1` = false) was converted without emitting a UDC or built-in
    /// conversion row, and at least one attempt will link to it; then attaches
    /// `attempts` to that arm's place. A token-less row held by an unkeyed
    /// substitution apart from the attempts' home refuses them
    /// (`unswept:spec-replay`, spec/ast.md §18.14.12) rather than being
    /// rejected by the sink.
    #[allow(clippy::too_many_arguments, reason = "conditional-arm conversion place context")]
    fn finish_cond_arm_conversion(
        &mut self,
        orig_arm: ExprId,
        conv_expr: ExprId,
        loc: Loc,
        arm_index: u32,
        has_new_tl: bool,
        arm_place: Option<crate::performer::Performer>,
        mut attempts: crate::written_keys::AttemptBuf,
        always_cond_row: bool,
    ) {
        use kiln_ast::written_refs::TokenLessRole;
        if attempts.is_empty() || !self.ast.written_refs.subst_keys_on() {
            self.recycle_attempt_vec(attempts);
            return;
        }
        let is_ctor_expr = {
            let mut inner = conv_expr;
            while self.ast.exprs.get(inner).kind() == ExprKind::CXXBindTemporaryExpr {
                inner = self.ast.exprs.operand(inner);
            }
            self.ast.exprs.get(inner).kind() == ExprKind::CXXConstructExpr
        };
        let tl_place = if !always_cond_row && !is_ctor_expr && has_new_tl {
            self.token_less_performer_of_expr(conv_expr, Some(orig_arm))
        } else if !always_cond_row && !is_ctor_expr && self.is_udc_cast_expr(conv_expr) {
            None
        } else {
            // Drop attempts already linked to an enclosing pattern/spec
            // `ConditionalArm` row before allocating a new row so no empty
            // `ConditionalArm` row is ever emitted.
            self.retain_unlinked_for_enclosing_token_less_indexed(
                loc,
                TokenLessRole::ConditionalArm,
                arm_index,
                &mut attempts,
            );
            if attempts.is_empty() {
                self.recycle_attempt_vec(attempts);
                return;
            }
            self.note_token_less_conditional_arm(conv_expr, loc, arm_index)
                .map(|id| crate::performer::Performer::hook(id, loc))
                .or_else(|| {
                    self.existing_token_less_performer_indexed(
                        loc,
                        TokenLessRole::ConditionalArm,
                        arm_index,
                    )
                })
        };
        if tl_place.is_none() {
            self.retain_unlinked_for_enclosing_token_less_indexed(
                loc,
                TokenLessRole::ConditionalArm,
                arm_index,
                &mut attempts,
            );
            if !always_cond_row && self.is_udc_cast_expr(conv_expr) {
                let expr_loc = self.ast.exprs.get(conv_expr).loc();
                self.retain_unlinked_for_enclosing_token_less(
                    expr_loc,
                    TokenLessRole::ConvertingCtor,
                    &mut attempts,
                );
                self.retain_unlinked_for_enclosing_token_less(
                    expr_loc,
                    TokenLessRole::ConversionFunction,
                    &mut attempts,
                );
            }
        }
        if attempts.is_empty() {
            self.recycle_attempt_vec(attempts);
            return;
        }
        if let Some(place) = tl_place.or(arm_place) {
            self.attach_selection_attempts_held(place, attempts);
        } else {
            self.propagate_selection_attempts(attempts);
        }
    }

    /// Converts one unified conditional-operator arm (`arm_index`: `0` = true,
    /// `1` = false) to `ty` and attaches all unification + conversion attempts
    /// to that arm's place.
    fn unify_one_arm(
        &mut self,
        arm: ExprId,
        ty: QualType,
        arm_index: u32,
        o: CondOps,
        mut try_attempts: crate::written_keys::AttemptBuf,
    ) -> Result<ExprId, ExprId> {
        let CondOps { t, f, loc, .. } = o;
        let arm_place = self.cond_arm_place(arm);
        let raw_tl_mark = if self.ast.written_refs.subst_keys_on() {
            self.ast.written_refs.token_less_len_raw()
        } else {
            0
        };
        let conv_collecting = self.push_attempt_collector();
        let res = self.with_selection_place(arm_place, |s| {
            conv::implicit_convert(s, arm, ty, ConvCtx::Initialization)
        });
        let conv_attempts = if conv_collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        self.merge_attempts(&mut try_attempts, conv_attempts);
        match res {
            Ok(x) if !self.is_err_expr(x) => {
                let has_new_tl = self.records_written_refs()
                    && self.ast.written_refs.token_less_len_raw() > raw_tl_mark;
                self.finish_cond_arm_conversion(
                    arm,
                    x,
                    loc,
                    arm_index,
                    has_new_tl,
                    arm_place,
                    try_attempts,
                    false,
                );
                Ok(self.unified_class_prvalue(x, ty))
            }
            Ok(x) => {
                self.propagate_selection_attempts(try_attempts);
                Ok(x)
            }
            Err(err) => {
                self.propagate_selection_attempts(try_attempts);
                Err(self.conv_failed(&err, t, f, loc))
            }
        }
    }

    /// [expr.cond]/4: the class-type arms converted to match each other
    /// (clang `TryClassUnification` both ways); `Err` carries the
    /// recovery expression after a diagnosed failure.
    ///
    /// Attempts are collected per source arm (`[0]` = `l2r` converting `t` to
    /// `f`'s type, `[1]` = `r2l` converting `f` to `t`'s type) so that both
    /// `[expr.cond]/4` unification and `[expr.cond]/6` overload fallback link
    /// each direction's attempts to its source arm's conversion row (or
    /// `ConditionalArm` row).
    fn unify_class_arms(
        &mut self,
        o: CondOps,
    ) -> Result<(ExprId, ExprId, [crate::written_keys::AttemptBuf; 2]), ExprId> {
        let CondOps { c, t, f, loc, .. } = o;
        let (tt, ft) = (self.ety(t), self.ety(f));
        let l2r_collecting = self.push_attempt_collector();
        let l2r = self.try_class_unification(t, f);
        let l2r_attempts = if l2r_collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        let r2l_collecting = self.push_attempt_collector();
        let r2l = self.try_class_unification(f, t);
        let r2l_attempts = if r2l_collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        let (t, f, leftover) = match (l2r, r2l) {
            (Err(()), _) | (_, Err(())) => {
                self.propagate_cond_arm_attempts([l2r_attempts, r2l_attempts]);
                return Err(self.recover_err(&[c, t, f], loc));
            }
            (Ok(Some(_)), Ok(Some(_))) => {
                self.propagate_cond_arm_attempts([l2r_attempts, r2l_attempts]);
                let msg =
                    self.diag(DiagId::sema_conditional_ambiguous, loc).diff_args(self, tt, ft);
                self.emit(msg);
                return Err(self.recover_err(&[c, t, f], loc));
            }
            (Ok(Some(ty)), Ok(None)) => {
                let t2 = match self.unify_one_arm(t, ty, 0, o, l2r_attempts) {
                    Ok(x) => x,
                    Err(err_expr) => {
                        if !r2l_attempts.is_empty() {
                            self.propagate_selection_attempts(r2l_attempts);
                        }
                        return Err(err_expr);
                    }
                };
                if !r2l_attempts.is_empty() {
                    self.finish_cond_arm_conversion(f, f, loc, 1, false, None, r2l_attempts, true);
                }
                (
                    t2,
                    f,
                    [
                        crate::written_keys::AttemptBuf::new(),
                        crate::written_keys::AttemptBuf::new(),
                    ],
                )
            }
            (Ok(None), Ok(Some(ty))) => {
                let f2 = match self.unify_one_arm(f, ty, 1, o, r2l_attempts) {
                    Ok(x) => x,
                    Err(err_expr) => {
                        if !l2r_attempts.is_empty() {
                            self.propagate_selection_attempts(l2r_attempts);
                        }
                        return Err(err_expr);
                    }
                };
                if !l2r_attempts.is_empty() {
                    self.finish_cond_arm_conversion(t, t, loc, 0, false, None, l2r_attempts, true);
                }
                (
                    t,
                    f2,
                    [
                        crate::written_keys::AttemptBuf::new(),
                        crate::written_keys::AttemptBuf::new(),
                    ],
                )
            }
            (Ok(None), Ok(None)) => (t, f, [l2r_attempts, r2l_attempts]),
        };
        if self.is_err_expr(t) || self.is_err_expr(f) {
            self.propagate_cond_arm_attempts(leftover);
            return Err(self.recover_err(&[c, t, f], loc));
        }
        Ok((t, f, leftover))
    }

    /// [expr.cond]/6: the arms converted by overload resolution over the
    /// built-in `operator?:` candidates ([over.built]/25-26; clang
    /// `FindConditionalOverload`). No viable candidate leaves the arms
    /// unchanged (the caller reports them incompatible); `Err` carries
    /// the recovery expression after a diagnosed failure.
    ///
    /// Each arm's attempts (`arm_attempts[0]` = true arm `t`, `arm_attempts[1]`
    /// = false arm `f`) link to that source arm's own conversion token-less
    /// row (or to `ConditionalArm#0`/`#1` when that arm has no conversion row
    /// of its own, never falling back to `cond_arm_place` or the opposite arm).
    fn overload_class_arms(
        &mut self,
        o: CondOps,
        mut arm_attempts: [crate::written_keys::AttemptBuf; 2],
    ) -> Result<(ExprId, ExprId), ExprId> {
        use crate::overload::{OvlOutcome, SetKind};
        let CondOps { c, t, f, loc, .. } = o;
        let collecting = self.push_attempt_collector();
        let mut set = self.begin_set(SetKind::Normal, loc);
        set.object = Some(self.arg_info(t));
        let mark = self.push_call_args(&mut set, &[f], &[]);
        let types = [self.ety(t), self.ety(f)];
        self.add_conditional_builtin_candidates(
            &mut set,
            types,
            collecting.then_some(&mut arm_attempts),
        );
        let out = self.resolve_set(&mut set);
        self.ovl.lists.truncate(mark);
        let res = match out {
            OvlOutcome::Success(b) => {
                let params = set.cand(b).builtin;
                let (conv, udc_places) =
                    self.builtin_conditional_arm_conversions(&set, b, [t, f], &mut arm_attempts);
                self.end_set(set);
                let Some(arms) = conv else {
                    let ovl_attempts = if collecting {
                        self.pop_attempt_collector()
                    } else {
                        crate::written_keys::AttemptBuf::new()
                    };
                    self.propagate_cond_arm_attempts(arm_attempts);
                    self.propagate_selection_attempts(ovl_attempts);
                    return Err(self.recover_err(&[c, t, f], loc));
                };
                return self.finish_overload_class_arms(
                    o,
                    arms,
                    params,
                    udc_places,
                    arm_attempts,
                    collecting,
                );
            }
            OvlOutcome::Ambiguous => {
                let msg = self
                    .diag(DiagId::sema_conditional_ambiguous_ovl, loc)
                    .diff_args(self, types[0], types[1]);
                self.emit(msg);
                Err(self.recover_err(&[c, t, f], loc))
            }
            OvlOutcome::NoViable | OvlOutcome::Deleted(_) => Ok((t, f)),
        };
        self.end_set(set);
        let ovl_attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        self.propagate_cond_arm_attempts(arm_attempts);
        self.propagate_selection_attempts(ovl_attempts);
        res
    }

    /// Converts the two `[expr.cond]/6` arms to `params` and attaches each
    /// source arm's attempts to that arm's conversion row (or `ConditionalArm`
    /// row when it has none).
    fn finish_overload_class_arms(
        &mut self,
        o: CondOps,
        arms: [ExprId; 2],
        params: [QualType; 2],
        mut arm_tl_places: [Option<crate::performer::Performer>; 2],
        mut arm_attempts: [crate::written_keys::AttemptBuf; 2],
        collecting: bool,
    ) -> Result<(ExprId, ExprId), ExprId> {
        let CondOps { c, t, f, loc, .. } = o;
        let orig_arms = [t, f];
        let mut out = [t, f];
        let mut arm_has_new_tl = [false; 2];
        let keys_on = self.ast.written_refs.subst_keys_on();
        for i in 0..2 {
            let conv_mark = if keys_on { self.ast.written_refs.token_less_len_raw() } else { 0 };
            let conv_collecting = self.push_attempt_collector();
            let conv_res =
                conv::implicit_convert(self, arms[i], params[i], ConvCtx::Initialization);
            let conv_attempts = if conv_collecting {
                self.pop_attempt_collector()
            } else {
                crate::written_keys::AttemptBuf::new()
            };
            self.merge_attempts(&mut arm_attempts[i], conv_attempts);
            match conv_res {
                Ok(x) if !self.is_err_expr(x) => {
                    out[i] = x;
                    let has_new_tl =
                        keys_on && self.ast.written_refs.token_less_len_raw() > conv_mark;
                    arm_has_new_tl[i] = has_new_tl;
                    if arm_tl_places[i].is_none() && has_new_tl {
                        arm_tl_places[i] = self.token_less_performer_of_expr(x, Some(orig_arms[i]));
                    }
                }
                Ok(_) => {
                    let ovl_attempts = if collecting {
                        self.pop_attempt_collector()
                    } else {
                        crate::written_keys::AttemptBuf::new()
                    };
                    self.propagate_cond_arm_attempts(arm_attempts);
                    self.propagate_selection_attempts(ovl_attempts);
                    return Err(self.recover_err(&[c, t, f], loc));
                }
                Err(err) => {
                    let ovl_attempts = if collecting {
                        self.pop_attempt_collector()
                    } else {
                        crate::written_keys::AttemptBuf::new()
                    };
                    self.propagate_cond_arm_attempts(arm_attempts);
                    self.propagate_selection_attempts(ovl_attempts);
                    return Err(self.conv_failed(&err, t, f, loc));
                }
            }
        }
        let ovl_attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        debug_assert!(
            ovl_attempts.is_empty(),
            "unexpected unattributed attempts in finish_overload_class_arms: {ovl_attempts:?}"
        );
        if ovl_attempts.is_empty() {
            self.recycle_attempt_vec(ovl_attempts);
        } else {
            // Never link unattributed attempts to the opposite arm or an
            // enclosing place; mark them unplaced so verification flags them.
            self.mark_attempts_unplaced(ovl_attempts);
        }
        for (i, attempts) in arm_attempts.into_iter().enumerate() {
            if attempts.is_empty() {
                self.recycle_attempt_vec(attempts);
                continue;
            }
            if let Some(place) = arm_tl_places[i] {
                self.attach_selection_attempts_held(place, attempts);
            } else {
                self.finish_cond_arm_conversion(
                    orig_arms[i],
                    out[i],
                    loc,
                    i as u32,
                    arm_has_new_tl[i],
                    None,
                    attempts,
                    false,
                );
            }
        }
        Ok((out[0], out[1]))
    }

    /// [expr.cond]/4.3: an arm converted to a class type `ty` (not a
    /// reference) is a prvalue of exactly `ty`, cv-qualifiers included: a
    /// `V` prvalue unified with a `const V` lvalue becomes `const V`, so
    /// the arms then have the same type and the result is a `const V`
    /// prvalue (clang's `NoOp` cast in `TryClassUnification`).
    fn unified_class_prvalue(&mut self, x: ExprId, ty: QualType) -> ExprId {
        if self.is_err_expr(x)
            || self.ast.types.is_reference(ty)
            || self.ast.types.same_type(self.ety(x), ty)
        {
            return x;
        }
        conv::raw_cast(self, CastKind::NoOp, x, ty, ValueCategory::PRValue, None)
    }

    /// [expr.cond]/4 and /5: glvalues of the same type and value category
    /// give that glvalue; an lvalue (an xvalue) of a less cv-qualified
    /// type binds directly to an lvalue (rvalue) reference to the other
    /// operand's type (/4.1, /4.2), so `b ? f() : g()` of an `int&&` and
    /// a `const int&&` call is a `const int` xvalue.
    ///
    /// Only for ordinary and bit-field objects (clang
    /// `isOrdinaryOrBitFieldObject`): a conditional of GNU vector
    /// elements (`c ? v[0] : w[1]`) is a prvalue, so it is not assignable
    /// and binds no non-const reference, as in clang 22 (GCC 16.1 makes it
    /// an lvalue; kiln accepted the store and wrote the wrong element,
    /// WP-1700).
    fn same_category_conditional(&mut self, o: CondOps) -> Option<ExprId> {
        let CondOps { c2, t, f, loc, .. } = o;
        let (tn, fnn) = (*self.ast.exprs.get(t), *self.ast.exprs.get(f));
        if tn.object_kind() == ObjectKind::VectorComponent
            || fnn.object_kind() == ObjectKind::VectorComponent
        {
            return None;
        }
        let (tt, ft) = (tn.ty(), fnn.ty());
        if tn.value_category().is_glvalue()
            && tn.value_category() == fnn.value_category()
            && self.ast.types.same_type(tt, ft)
        {
            let res = self.builder().conditional(c2, t, f, tt, loc);
            if self.is_bitfield(t) || self.is_bitfield(f) {
                self.ast.exprs.mark_bitfield(res);
            }
            return Some(res);
        }
        let lv = tn.value_category();
        if !lv.is_glvalue()
            || fnn.value_category() != lv
            || self.ast.types.as_record(tt).is_some()
            || !self.ast.types.same_unqualified(tt, ft)
        {
            return None;
        }
        let (tq, fq) = (self.ast.types.effective_quals(tt), self.ast.types.effective_quals(ft));
        let (t2, f2, ty) = if tq.contains(fq) {
            (t, conv::raw_cast(self, CastKind::NoOp, f, tt, lv, None), tt)
        } else if fq.contains(tq) {
            (conv::raw_cast(self, CastKind::NoOp, t, ft, lv, None), f, ft)
        } else {
            return None;
        };
        let res = self.builder().conditional(c2, t2, f2, ty, loc);
        if self.is_bitfield(t) || self.is_bitfield(f) {
            self.ast.exprs.mark_bitfield(res);
        }
        Some(res)
    }

    /// [expr.cond]/7.2: arithmetic or enumeration arms. After the standard
    /// conversions, operands of the same type give that type (no
    /// promotion: `b ? s1 : s2` is `short`); otherwise the usual
    /// arithmetic conversions.
    fn arith_conditional(&mut self, o: CondOps) -> Option<ExprId> {
        let CondOps { c2, t, f, loc, .. } = o;
        let (tt, ft) = (self.ety(t), self.ety(f));
        // An `_Atomic` arm is read as its value type (clang
        // `UsualUnaryConversions`: `b ? ai : 1`).
        let arith = |s: &Self, q: QualType| {
            let q = s.ast.types.as_atomic(q).unwrap_or(q);
            s.ast.types.is_arithmetic(q)
                || s.ast.types.as_enum(q).is_some()
                || s.ast.types.as_complex(q).is_some()
        };
        if !arith(self, tt) || !arith(self, ft) {
            return None;
        }
        let t2 = conv::decay(self, t);
        let f2 = conv::decay(self, f);
        let (t2ty, f2ty) = (self.ety(t2), self.ety(f2));
        if self.ast.types.same_type(t2ty, f2ty) {
            return Some(self.builder().conditional(c2, t2, f2, t2ty, loc));
        }
        Some(
            match conv::usual_arithmetic_conversions_decayed(
                self,
                t2,
                f2,
                tt,
                ft,
                ArithConvKind::Conditional,
            ) {
                Ok((t2, f2, ty)) => {
                    self.report_arith_warning(loc);
                    // clang's `PrepareScalarCast` to the result type: a
                    // real arm of a complex result becomes complex.
                    let t2 = self.real_to_complex(t2, ty);
                    let f2 = self.real_to_complex(f2, ty);
                    self.builder().conditional(c2, t2, f2, ty, loc)
                }
                Err(err) => self.conv_failed(&err, t, f, loc),
            },
        )
    }

    /// [expr.cond]/7.3-7.5 and the vector extension (clang
    /// `CheckVectorOperands`): vector arms, the composite pointer type,
    /// and same-class prvalues; otherwise the operands are incompatible.
    fn other_conditional(&mut self, o: CondOps) -> ExprId {
        let CondOps { c, c2, t, f, loc } = o;
        let (tt, ft) = (self.ety(t), self.ety(f));
        if self.is_vector_type(tt) || self.is_vector_type(ft) {
            let mut t2 = conv::decay(self, t);
            let mut f2 = conv::decay(self, f);
            return match self.scalar_cond_vector_operands(&mut t2, &mut f2, loc) {
                Some(ty) => self.builder().conditional(c2, t2, f2, ty, loc),
                None => self.recover_err(&[c, t, f], loc),
            };
        }
        let t2 = conv::decay(self, t);
        let f2 = conv::decay(self, f);
        if let Some((t3, f3, ty)) = self.completing_at(loc, |s| s.composite_pointer(t2, f2)) {
            return self.builder().conditional(c2, t3, f3, ty, loc);
        }
        // [expr.cond]/7.2 (P2996): two `std::meta::info` arms.
        let same_info = self.is_meta_info(tt) && self.is_meta_info(ft);
        if (same_info || self.ast.types.as_record(tt).is_some())
            && self.ast.types.same_unqualified(tt, ft)
        {
            // Class arms of the same type, cv-qualifiers included (after
            // the /4 unification, `c ? V() : cref` has two `const V`
            // arms), give that type: the result is a `const V` prvalue
            // (clang `hasSameType(LTy, RTy)`; duckdb binds `auto &` to
            // one, WP-799).
            let ty = if !same_info && self.ast.types.same_type(tt, ft) {
                tt
            } else {
                conv::strip_cv(self, tt)
            };
            if same_info {
                return self.builder().conditional(c2, t2, f2, ty, loc);
            }
            // [expr.cond]/7: a class glvalue arm copy-initializes the
            // result prvalue (clang `PerformCopyInitialization` of an
            // `InitializeTemporary` entity per arm): its copy or move
            // constructor runs. Before C++17 a prvalue arm does too, a
            // copy that may be elided (spec/sema-class.md §5.5).
            let mut arms = [t2, f2];
            let pre17 = self.std < kiln_lex::Std::Cxx17;
            for (i, slot) in arms.iter_mut().enumerate() {
                let a = *slot;
                let glvalue = self.ast.exprs.get(a).value_category().is_glvalue();
                if !pre17 && !glvalue {
                    continue;
                }
                let arm_place = self.cond_arm_place(a);
                let raw_tl_mark = if self.ast.written_refs.subst_keys_on() {
                    self.ast.written_refs.token_less_len_raw()
                } else {
                    0
                };
                let collecting = self.push_attempt_collector();
                let res = self.with_selection_place(arm_place, |s| {
                    conv::implicit_convert(s, a, ty, ConvCtx::Initialization)
                });
                let attempts = if collecting {
                    self.pop_attempt_collector()
                } else {
                    crate::written_keys::AttemptBuf::new()
                };
                match res {
                    // The copy is a temporary destroyed at the end of the
                    // full-expression unless it initializes an object
                    // ([class.temporary]/4; clang: a bound
                    // `InitializeTemporary`), for a glvalue arm's copy as
                    // for the elidable copy of a prvalue arm.
                    Ok(x) if !self.is_err_expr(x) => {
                        let has_new_tl = self.records_written_refs()
                            && self.ast.written_refs.token_less_len_raw() > raw_tl_mark;
                        self.finish_cond_arm_conversion(
                            a, x, loc, i as u32, has_new_tl, arm_place, attempts, true,
                        );
                        *slot = if x == a { x } else { self.maybe_bind_temporary(x) };
                    }
                    Ok(_) => {
                        self.propagate_selection_attempts(attempts);
                        return self.recover_err(&[c, t, f], loc);
                    }
                    Err(err) => {
                        self.propagate_selection_attempts(attempts);
                        return self.conv_failed(&err, t, f, loc);
                    }
                }
            }
            return self.builder().conditional(c2, arms[0], arms[1], ty, loc);
        }
        // clang names the arms' types after the /7 standard conversions
        // (an array or function arm as its pointer, WP-408).
        let (tt, ft) = (self.ety(t2), self.ety(f2));
        let msg = self.diag(DiagId::sema_incompatible_cond_operands, loc).diff_args(self, tt, ft);
        self.emit(msg);
        self.recover_err(&[c, t, f], loc)
    }

    /// [expr.cond]/4: the type operand `from` is converted to so that it
    /// matches operand `to`, if there is one (clang
    /// `TryClassUnification`); `Err` when that conversion is ambiguous
    /// (diagnosed).
    fn try_class_unification(&mut self, from: ExprId, to: ExprId) -> Result<Option<QualType>, ()> {
        use crate::conv::scs::RefBinding;
        use crate::overload::ics::{Ics, IcsOptions};
        let tn = *self.ast.exprs.get(to);
        let tty = tn.ty();
        let a = self.arg_info(from);
        let from_glvalue = a.vk.is_glvalue() && a.bit_field.is_none();
        let ambiguous = |s: &mut Self, ty: QualType| {
            if let Err(err) = conv::implicit_convert(s, from, ty, ConvCtx::Initialization) {
                let at = s.begin_loc(from);
                s.emit_conv_error(err, at);
            }
            Err(())
        };
        // /4.1, /4.2: a reference to `to`'s type that binds directly to a
        // glvalue.
        if tn.value_category().is_glvalue() {
            let r = if tn.value_category() == ValueCategory::LValue {
                self.ast.types.lvalue_ref_to(tty)
            } else {
                self.ast.types.rvalue_ref_to(tty)
            };
            match self.try_implicit_conversion(&a, r, IcsOptions::NONE) {
                Ics::Standard(scs) if scs.rb.contains(RefBinding::DIRECT) && from_glvalue => {
                    return Ok(Some(r));
                }
                Ics::UserDefined(u)
                    if u.after.rb.contains(RefBinding::DIRECT)
                        && u.func.is_some_and(|f| {
                            let ft = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
                            self.ast
                                .types
                                .proto(ft)
                                .is_some_and(|p| self.ast.types.is_reference(p.ret()))
                        }) =>
                {
                    return Ok(Some(r));
                }
                Ics::Ambiguous { .. } => return ambiguous(self, r),
                _ => {}
            }
        }
        // /4.3.1, /4.3.2: the same class or a base of it, at least as
        // cv-qualified.
        let fty = a.ty;
        if let (Some(fr), Some(tr)) = (self.ast.types.as_record(fty), self.ast.types.as_record(tty))
        {
            let same = conv::scs::class_decl(self, fty.ty())
                == conv::scs::class_decl(self, tty.ty())
                || self.ast.types.same_unqualified(fty, tty);
            let fd = self.ast.definition(fr).unwrap_or(fr);
            let td = self.ast.definition(tr).unwrap_or(tr);
            if same || (self.ast.definition(fr).is_some() && self.derived_inclusive(fd, td)) {
                let (fq, tq) =
                    (self.ast.types.effective_quals(fty), self.ast.types.effective_quals(tty));
                if tq.contains(fq & kiln_ast::types::Quals::CV) {
                    return match self.try_implicit_conversion(&a, tty, IcsOptions::NONE) {
                        Ics::Ambiguous { .. } => ambiguous(self, tty),
                        Ics::Bad(_) | Ics::Ellipsis => Ok(None),
                        _ => Ok(Some(tty)),
                    };
                }
                return Ok(None);
            }
            // A base class operand is never converted to match a derived
            // one, not even by a converting constructor (clang's
            // `TryClassUnification`, the C++11 [expr.cond]/3 rule that
            // GCC also keeps): `c ? B() : D()` has type `B` although
            // `D(B)` exists.
            if self.ast.definition(tr).is_some() && self.derived_inclusive(td, fd) {
                return Ok(None);
            }
        }
        // /4.3.3: the type `to` has as a prvalue.
        let target =
            if self.ast.types.as_record(tty).is_some() { tty } else { conv::strip_cv(self, tty) };
        match self.try_implicit_conversion(&a, target, IcsOptions::NONE) {
            Ics::Ambiguous { .. } => ambiguous(self, target),
            Ics::Bad(_) | Ics::Ellipsis => Ok(None),
            _ => Ok(Some(target)),
        }
    }

    // -- postfix -----------------------------------------------------------------

    /// The function prototype of `q` as written: sugar is looked through
    /// only down to the first function type, so parameter types keep
    /// their typedef names (clang converts arguments to them).
    pub(crate) fn sugared_proto(&self, q: QualType) -> Option<kiln_ast::types::FuncProto> {
        let mut cur = q;
        for _ in 0..256 {
            if let Some(p) = self.ast.types.proto_of(cur.ty()) {
                return Some(*p);
            }
            let next = self.ast.types.desugar_once(cur);
            if next == cur {
                break;
            }
            cur = next;
        }
        self.ast.types.proto(q).copied()
    }

    /// `e1[args]` ([expr.sub], [over.sub]): `loc` is the `[`, `end` the
    /// `]`, recorded as a built-in subscript's end location.
    pub fn act_on_subscript_args(
        &mut self,
        base: ExprId,
        args: &[ExprId],
        loc: Loc,
        end: Loc,
    ) -> ExprId {
        let r = self.subscript_args(base, args, loc, end);
        self.builder().set_subscript_end(r, end);
        r
    }

    fn subscript_args(&mut self, base: ExprId, args: &[ExprId], loc: Loc, end: Loc) -> ExprId {
        let braced: Vec<Option<InitList>> = args.iter().map(|&a| self.take_braced_arg(a)).collect();
        let mut kids = vec![base];
        kids.extend_from_slice(args);
        if kids.iter().any(|&e| self.is_err_expr(e)) {
            return self.recover_err(&kids, loc);
        }
        let single = (args.len() == 1 && braced[0].is_none()).then(|| args[0]);
        if let Some(i) = single
            && self.std >= kiln_lex::Std::Cxx20
            && self.is_comma_expr(i)
        {
            // [depr.comma.subscript]: before C++23 the index is one
            // expression (clang `warn_deprecated_comma_subscript`, at the
            // comma; C++23 parses an expression-list instead).
            let at = self.ast.exprs.get(i).loc();
            self.error(DiagId::sema_deprecated_comma_subscript, at);
        }
        if kids.iter().any(|&e| self.expr_is_type_dependent(e)) {
            if let Some(idx) =
                single.filter(|&i| self.ast.exprs.get(i).kind() != ExprKind::PackExpansionExpr)
            {
                return self.act_on_subscript(base, idx, loc);
            }
            // clang `CreateOverloadedArraySubscriptExpr`: several indices
            // or a pack expansion (`m[is...]`, [expr.sub]/1) make a
            // dependent `operator[]` call with an empty lookup set,
            // resolved when instantiated.
            let name = DeclName::operator(kiln_ast::names::OverloadedOperator::Subscript);
            let callee = self.builder().unresolved_lookup(name, &[], true, None, None, loc);
            return self.builder().operator_call(
                kiln_ast::names::OverloadedOperator::Subscript,
                callee,
                &kids,
                QualType::DEPENDENT,
                ValueCategory::PRValue,
                loc,
                end,
            );
        }
        let mut br = vec![None];
        br.extend(braced.iter().cloned());
        let collecting = self.push_attempt_collector();
        let res = self.try_overloaded_operator(OperForm::Subscript, &kids, &br, loc, end);
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        match res {
            OperResult::Done(e) => {
                if !attempts.is_unused() {
                    self.stash_expr_attempts(e, attempts);
                }
                return e;
            }
            OperResult::Converted(v) if v.len() == 2 => {
                let e = self.builtin_subscript(v[0], v[1], loc);
                if !attempts.is_unused() {
                    self.stash_expr_attempts(e, attempts);
                }
                return e;
            }
            OperResult::Builtin | OperResult::BuiltinNotes(_) | OperResult::Converted(_) => {}
        }
        let out = if let Some(idx) = single {
            self.act_on_subscript(base, idx, loc)
        } else {
            if args.len() == 1 {
                // A braced index of a built-in subscript ([expr.sub]/2).
                self.error(DiagId::sema_subscript_not_integer, self.begin_loc(args[0]));
            } else {
                let msg = self
                    .diag(DiagId::sema_no_subscript_operator, loc)
                    .arg(self.ty_arg(self.ety(base)));
                self.emit(msg);
            }
            self.recover_err(&kids, loc)
        };
        if !attempts.is_unused() {
            self.stash_expr_attempts(out, attempts);
        }
        out
    }

    /// A built-in or overloaded comma operator expression, unparenthesized.
    fn is_comma_expr(&self, e: ExprId) -> bool {
        match self.ast.exprs.get(e).kind() {
            ExprKind::BinaryOperator => self.ast.exprs.binary_op(e) == BinaryOp::Comma,
            ExprKind::CXXOperatorCallExpr => {
                self.ast.exprs.operator_call_op(e) == kiln_ast::names::OverloadedOperator::Comma
            }
            _ => false,
        }
    }

    /// `e1[e2]` ([expr.sub]).
    pub fn act_on_subscript(&mut self, base: ExprId, idx: ExprId, loc: Loc) -> ExprId {
        if self.is_err_expr(base) || self.is_err_expr(idx) {
            return self.recover_err(&[base, idx], loc);
        }
        if !self.expr_is_type_dependent(base)
            && !self.expr_is_type_dependent(idx)
            && (self.ast.types.as_record(self.non_reference(self.ety(base))).is_some()
                || self.ast.types.as_record(self.non_reference(self.ety(idx))).is_some())
        {
            return self.act_on_subscript_args_resolved(base, idx, loc);
        }
        self.builtin_subscript(base, idx, loc)
    }

    /// The built-in subscript `base[idx]` ([expr.sub]/2).
    pub(crate) fn builtin_subscript(&mut self, base: ExprId, idx: ExprId, loc: Loc) -> ExprId {
        // Either operand type-dependent: an unanalyzed lvalue with no
        // operand conversions ([temp.dep.expr]/3; clang's
        // `getDependentArraySubscriptType`).
        if self.expr_is_type_dependent(base) || self.expr_is_type_dependent(idx) {
            let ty = self.dependent_subscript_type(base, idx);
            return self.builder().subscript(base, idx, ty, loc);
        }
        if self.is_vector_type(self.ety(base)) || self.is_sve_vector(self.ety(base)) {
            return self.vector_subscript(base, idx, loc);
        }
        let b = conv::decay(self, base);
        let i = conv::decay(self, idx);
        let (bt, it) = (self.ety(b), self.ety(i));
        let (ptr, int) = if self.ast.types.is_pointer(bt) {
            (bt, it)
        } else if self.ast.types.is_pointer(it) {
            (it, bt)
        } else {
            self.error(DiagId::sema_subscript_value, loc);
            return self.recover_err(&[b, i], loc);
        };
        if !self.is_index_operand(int) {
            self.error(DiagId::sema_subscript_not_integer, loc);
            return self.recover_err(&[b, i], loc);
        }
        let elem = self.pointee_sugared(ptr).unwrap_or(QualType::ERROR);
        if self.ast.types.is_function(elem) {
            // clang `err_subscript_function_type`, at the pointer operand.
            let at = self.begin_loc(if ptr == bt { b } else { i });
            let msg = self.diag(DiagId::sema_subscript_function_type, at).arg(self.ty_arg(elem));
            self.emit(msg);
            return self.recover_err(&[b, i], loc);
        }
        if self.ast.types.is_sizeless(elem) {
            let msg = self.diag(DiagId::sema_subscript_sizeless_type, loc).arg(self.ty_arg(elem));
            self.emit(msg);
            return self.recover_err(&[b, i], loc);
        }
        if self.is_c() && self.ast.types.is_void(elem) {
            // C: the GNU `void *` subscript (clang `ext_gnu_subscript_void_type`).
            self.error(DiagId::sema_c_subscript_void_pointer, loc);
            return self.builder().subscript(b, i, elem, loc);
        }
        if !self.completing_at(loc, |s| s.require_complete(elem, loc)) {
            // clang `err_subscript_incomplete_or_sizeless_type`.
            let msg = self.diag(DiagId::sema_subscript_incomplete_type, loc).arg(self.ty_arg(elem));
            self.emit(self.incomplete_note(msg, elem));
            return self.recover_err(&[b, i], loc);
        }
        if self.is_c() {
            return self.builder().c_subscript(b, i, elem, loc);
        }
        self.builder().subscript(b, i, elem, loc)
    }

    /// `act_on_subscript` with a class base: the overloaded `operator[]`.
    fn act_on_subscript_args_resolved(&mut self, base: ExprId, idx: ExprId, loc: Loc) -> ExprId {
        let collecting = self.push_attempt_collector();
        let res =
            self.try_overloaded_operator(OperForm::Subscript, &[base, idx], &[], loc, Loc::INVALID);
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        let out = match res {
            OperResult::Done(e) => e,
            OperResult::Converted(v) => self.builtin_subscript(v[0], v[1], loc),
            OperResult::Builtin | OperResult::BuiltinNotes(_)
                if self.ast.types.as_record(self.non_reference(self.ety(base))).is_none() =>
            {
                self.builtin_subscript(base, idx, loc)
            }
            OperResult::Builtin | OperResult::BuiltinNotes(_) => {
                let msg = self
                    .diag(DiagId::sema_no_subscript_operator, loc)
                    .arg(self.ty_arg(self.ety(base)));
                self.emit(msg);
                self.recover_err(&[base, idx], loc)
            }
        };
        if !attempts.is_unused() {
            self.stash_expr_attempts(out, attempts);
        }
        out
    }

    /// Reports argument `a` (the `i`th, 0-based) of a call of `d` (a
    /// one-candidate overload set) not converting to its parameter type
    /// `pt`: clang's "no matching function" with the candidate's note.
    /// The note details the candidate's bad conversion sequence (clang
    /// `DiagnoseBadConversion`: a temporary's referent, an lvalue
    /// required, lost qualifiers).
    pub(crate) fn bad_argument(
        &mut self,
        d: DeclId,
        callee: ExprId,
        a: ExprId,
        pt: QualType,
        i: usize,
    ) {
        let msg = self
            .diag(DiagId::sema_ovl_no_viable_function_in_call, self.begin_loc(callee))
            .arg(self.decl_name(d))
            .range(self.expr_range(callee));
        let msg = self.about_callee(msg, callee, Some(d));
        let info = self.arg_info(a);
        let ics =
            self.try_implicit_conversion(&info, pt, crate::overload::IcsOptions::CANDIDATE_ARG);
        let detail = if ics.is_bad() {
            self.bad_conversion_detail(&ics, Some(i), Some(a))
        } else {
            format!(
                "no known conversion from {} to {} for {} argument",
                self.ty_arg(self.ety(a)),
                self.ty_arg(pt),
                ordinal(i + 1)
            )
        };
        let fl = self.ast.decls.get(d).loc();
        let note = self.diag(DiagId::note_ovl_candidate_not_viable, fl).arg(detail);
        self.emit(msg.with_note(note));
    }

    /// A function call `f(args)` ([expr.call]). `loc` is the callee's
    /// location; `rparen` the closing parenthesis.
    pub fn act_on_call(
        &mut self,
        callee: ExprId,
        args: &[ExprId],
        loc: Loc,
        rparen: Loc,
    ) -> ExprId {
        let parked = self.ovl.single_specs.len();
        let r = self.act_on_call_built(callee, args, loc, rparen);
        if self.ovl.single_specs.len() > parked {
            self.finish_single_written_specs(parked);
        }
        if self.records_written_refs() {
            if !self.is_err_expr(r) {
                self.note_written_direct_call(callee, args, r);
            }
            let c = self.ignore_parens(callee);
            self.written_walk_prov.exprs.remove(&c);
        }
        r
    }

    /// [`Sema::act_on_call`], a one-candidate call's parked written
    /// reference finished where its arguments are converted.
    #[allow(
        clippy::too_many_lines,
        reason = "callee checks, argument conversion and default arguments in [expr.call] order"
    )]
    fn act_on_call_built(
        &mut self,
        callee: ExprId,
        args: &[ExprId],
        loc: Loc,
        rparen: Loc,
    ) -> ExprId {
        // A callee from `act_on_call_name`: its function is referenced
        // unless the call stays dependent ([temp.dep.candidate]).
        if let Some(i) = self.deferred_call_refs.iter().position(|&(e, _)| e == callee) {
            let (_, d) = self.deferred_call_refs.swap_remove(i);
            if !args.iter().any(|&a| self.expr_is_type_dependent(a)) {
                self.ast.decls.set_flags(d, DeclFlags::REFERENCED);
            }
        }
        // [dcl.fct.def.delete]/2: a call of a deleted function by its
        // unqualified name (spec/sema-class.md §4.3).
        if self.special.has_pending() {
            let invalid = self.is_err_expr(callee) || args.iter().any(|&a| self.is_err_expr(a));
            let dependent = self.expr_is_type_dependent(callee)
                || args.iter().any(|&a| self.expr_is_type_dependent(a));
            self.act_on_deleted_callee(callee, dependent, invalid);
        }
        // [expr.call]/5: a call of a pseudo-destructor has type `void`
        // (clang's `ActOnCallExpr`). With a type-dependent object or
        // destroyed type the call is a type-dependent expression
        // ([temp.dep.expr]/1; clang's `CallExpr` takes the callee's
        // dependence), so the operators, `sizeof`, initializations and
        // calls that use it are formed at instantiation: kiln gives it the
        // dependent type, which the AST dump prints as `void`
        // (spec/sema-class.md "Dependent pseudo-destructor calls").
        if self.ast.exprs.get(self.ignore_parens(callee)).kind()
            == ExprKind::CXXPseudoDestructorExpr
        {
            if !args.is_empty() {
                let d = self.diag(DiagId::sema_pseudo_dtor_call_with_args, self.begin_loc(callee));
                self.emit(d);
            }
            let ty = if self.expr_is_type_dependent(callee) {
                QualType::DEPENDENT
            } else {
                QualType::VOID
            };
            return self.builder().call(
                callee,
                &[],
                ty,
                ValueCategory::PRValue,
                loc,
                rparen,
                ExprFlags::NONE,
            );
        }
        // An argument naming a variable template specialization or a
        // static data member of unknown bound is completed by its
        // definition, for deduction against or binding to a reference
        // parameter (clang `getCompletedType`; WP-907).
        let completed: Vec<ExprId>;
        let args = if args.iter().any(|&a| self.names_incomplete_array(a)) {
            completed = args.iter().map(|&a| self.complete_expr_array_bound(a)).collect();
            &completed[..]
        } else {
            args
        };
        let mut kids = vec![callee];
        kids.extend_from_slice(args);
        // Braced-init-list arguments (placeholders until the parameter
        // types are known, [dcl.init.list]/1).
        let mut braced: Vec<Option<InitList>> =
            args.iter().map(|&a| self.take_braced_arg(a)).collect();
        let mut invalid_member = false;
        for &arg in args {
            invalid_member |= self.reject_objectless_method(arg);
        }
        if invalid_member || self.is_err_expr(callee) || args.iter().any(|&a| self.is_err_expr(a)) {
            return self.recover_err(&kids, loc);
        }
        // [temp.dep.expr]/3: a braced-init-list argument with a
        // type-dependent initializer (at any depth) makes the call
        // dependent.
        let args_dep = args.iter().any(|&a| self.expr_is_type_dependent(a))
            || braced.iter().flatten().any(|l| self.init_list_type_dependent(l));
        // In a context that is itself a pattern, a rebuilt overload set
        // whose call stays dependent is resolved by the next instantiation
        // (spec/ast.md §18.9.4).
        if self.ast.written_refs.has_spec_pending()
            && (args_dep || self.expr_is_type_dependent(callee))
        {
            self.written_spec_call_dependent(callee);
        }
        // A callee named by a `DeclRefExpr` before the call (clang's
        // non-overloaded name), not resolved by it.
        let callee_name = self.ignore_parens(callee);
        // A dependent call keeps no candidate set for its callee
        // (spec/ast.md §18.16.7).
        if args_dep
            && !self.written_walk_prov.pending_udir_candidates.is_empty()
            && let Some(w) = self.pending_written_ref(callee_name)
        {
            self.written_call_dependent(w);
        }
        let direct = self.ast.exprs.get(callee_name).kind() == ExprKind::DeclRefExpr;
        let dependent_lookup = self.dependent_callee_lookup(callee_name);
        // The winner was found only by argument-dependent lookup: the call
        // is clang's `IsADLCandidate` (dumped `adl`; spec/sema-overload.md
        // §2.2).
        let mut adl_winner = false;
        // The reference a one-candidate overload set resolved to, whose
        // written reference waits for the argument conversions.
        let mut single = None;
        let mut kept_pack = false;
        let callee = if !self.expr_is_type_dependent(callee)
            && !args_dep
            && let Some((ule, addr)) = self.overload_operand(callee)
        {
            // `(f)(x)`, `(f<A>)(x)`, `(&f)(x)`, `(&t)(x)`: parentheses and
            // unary `&` stay around the resolved name (clang's
            // `FixOverloadedFunctionReference`).
            use crate::overload::call::UnresolvedCall;
            match self.resolve_unresolved_call(callee, args, &braced) {
                Some(UnresolvedCall::Dependent(dep)) => self.rebuild_parens(callee, dep),
                // The function's type still names the pack of its written
                // arguments: nothing substitutes the type of a resolved
                // specialization, so the call stays as written and each
                // element resolves it. Below 22, where the reference is
                // marked (`mark_written_pack`).
                Some(UnresolvedCall::Resolved(e, _))
                    if self.clang_compat < 22 && {
                        let pack = kiln_ast::types::TypeFlags::UNEXPANDED_PACK;
                        self.ast.types.qflags(self.ety(e)).contains(pack)
                    } =>
                {
                    kept_pack = true;
                    callee
                }
                Some(UnresolvedCall::Resolved(e, adl)) if !self.is_err_expr(e) => {
                    adl_winner = adl;
                    single = (!addr).then_some(e);
                    if addr {
                        // A rejected `&` (e.g. [namespace.std]/6, already
                        // reported) is an error callee: no second diagnostic.
                        let r = self.rebuild_over(callee, ule, e);
                        if self.is_err_expr(r) {
                            return self.recover_err(&kids, loc);
                        }
                        r
                    } else {
                        self.rebuild_parens(callee, e)
                    }
                }
                _ => return self.recover_err(&kids, loc),
            }
        } else if !self.expr_is_type_dependent(callee)
            && !args_dep
            && let Some((x, true)) = self.implicit_member_operand(callee)
        {
            // `(&f)(x)` inside a member function where `f` names an
            // overloaded member set: only static and explicit-object
            // members are callable through `&` ([over.call.func]).
            match self.resolve_implicit_member_addr_call(callee, x, args, &braced) {
                Some(e) if !self.is_err_expr(e) => self.rebuild_over(callee, x, e),
                _ => return self.recover_err(&kids, loc),
            }
        } else if self.member_overload(callee).is_some()
            && !args_dep
            && let Some(dep) = self.dependent_object_member_overload(callee)
        {
            if self.ast.written_refs.has_spec_pending() {
                self.written_spec_call_dependent(callee);
            }
            self.rebuild_parens(callee, dep)
        } else if self.member_overload(callee).is_some() && !args_dep {
            match self.resolve_member_call(callee, args, &braced) {
                Some(e) if !self.is_err_expr(e) => self.rebuild_parens(callee, e),
                _ => return self.recover_err(&kids, loc),
            }
        } else {
            callee
        };
        if self.expr_is_type_dependent(callee) || args_dep || kept_pack {
            // A braced-init-list argument is kept as written (nested
            // lists included) and list-initializes its parameter at
            // instantiation ([dcl.init.list]/1, [temp.dep.expr]/3).
            let args: Vec<ExprId> = args
                .iter()
                .zip(&braced)
                .map(|(&a, b)| b.as_ref().map_or(a, |l| self.dependent_init_list(l)))
                .collect();
            let c = self.ast.exprs.get(callee);
            if c.kind() == ExprKind::UnresolvedLookupExpr
                && self.ast.templates.expr_targs.contains(callee)
                && self.ast.unresolved_decls(callee).is_empty()
                && self.ovl.binding_get != Some(callee)
            {
                self.diagnose_adl_only_template_id(c.loc());
            }
            self.note_implicit_this_of_dependent_call(callee);
            let callee_place =
                (!self.has_local_attempt_sink()).then(|| self.expr_row_performer(callee)).flatten();
            return self.with_selection_place(callee_place, |s| {
                s.dependent_call(callee, &args, loc, rparen)
            });
        }
        // [over.call.object]: a call of an object of class type.
        if self.ast.types.as_record(self.ety(callee)).is_some()
            && self.member_overload(callee).is_none()
        {
            // clang `BuildCallToObjectOfClassType`'s `RequireCompleteType`.
            self.note_complete_required(self.ety(callee));
            let mut ops = vec![callee];
            ops.extend_from_slice(args);
            let mut br = vec![None];
            br.append(&mut braced);
            let collecting = self.push_attempt_collector();
            let res = self.try_overloaded_operator(OperForm::Call, &ops, &br, loc, rparen);
            let attempts = if collecting {
                self.pop_attempt_collector()
            } else {
                crate::written_keys::AttemptBuf::new()
            };
            if let OperResult::Done(e) = res {
                if !attempts.is_unused() {
                    self.stash_expr_attempts(e, attempts);
                }
                return e;
            }
            self.propagate_selection_attempts(attempts);
            braced = br.split_off(1);
        }
        if let Some(b) = self.builtin_callee(callee)
            && let Some(id) = self.ast.decls.builtin_id(b)
        {
            self.atomic_flag_order_check(id, args);
        }
        if let Some(b) = self.builtin_callee(callee)
            && let Some(id) = self.ast.decls.builtin_id(b)
            && kiln_ast::decl::builtin::is_custom(id)
        {
            // The row is the name's, also under parentheses.
            let place = self.expr_row_performer(self.ignore_parens(callee));
            return self.with_selection_place(place, |s| {
                s.builtin_custom_call(callee, b, id, args, &braced, loc, rparen)
            });
        }
        // A member function named by a member access with no overload set
        // to resolve (`x.f()`): a placeholder return type is deduced first,
        // instantiating the definition of a class template member (clang's
        // `DiagnoseUseOfDecl` -> `DeduceReturnType`).
        {
            let x = self.ignore_parens(callee);
            if self.ast.exprs.get(x).kind() == ExprKind::MemberExpr {
                let m = self.ast.exprs.decl(x);
                let at = self.ast.exprs.get(x).loc();
                if self.ast.decls.get(m).kind().is_function() && self.check_undeduced_use(m, at) {
                    return self.recover_err(&kids, loc);
                }
            }
        }
        let call_place = self.expr_row_performer(callee);
        if let Some(e) = self.with_selection_place(call_place, |s| {
            s.try_member_call(callee, args, &mut braced, loc, rparen)
        }) {
            return e;
        }
        // The function the callee names, if any (calls through pointers
        // report conversions directly, not as overload candidates): a
        // function named by its name, or a static member function named
        // by a member access (`x.f()`, `this->f()`; a non-static one is
        // a bound member, called above), whose default arguments, format
        // checks and immediate invocation are those of a direct call
        // ([expr.ref], [dcl.fct.default]/1).
        let named = {
            let x = self.unwrap_call_callee(callee);
            match self.ast.exprs.get(x).kind() {
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => Some(self.ast.exprs.decl(x)),
                _ => None,
            }
            .filter(|&d| self.ast.decls.function(d).is_some())
        };
        // A function named directly whose definition failed to
        // instantiate when this reference odr-used it (it is now invalid):
        // the call is erroneous, undiagnosed (clang builds a
        // `RecoveryExpr`; a member call is not affected). A function
        // invalid only for an invalid parameter (an erroneous default
        // argument) is still called: its arguments are checked
        // ([dcl.fct.default]; clang resolves it like any other).
        if direct
            && named.is_some_and(|d| {
                self.ast.decls.get(d).has(DeclFlags::INVALID) && !self.invalid_by_param(d)
            })
        {
            return self.recover_err(&kids, loc);
        }
        let f = match self.builtin_callee(callee) {
            Some(b) => self.builtin_fn_to_ptr(callee, b),
            // A builtin alias (WP-810) or non-addressable `std` builtin
            // ([namespace.std]/6) may be called directly: its decay is not a
            // use `check_builtin_fn_use` rejects.
            None if self.is_builtin_alias_ref(callee)
                || self.is_non_addressable_std_fn_ref(callee) =>
            {
                let t = self.ety(callee);
                let p = self.ast.types.pointer_to(t);
                conv::raw_cast(
                    self,
                    CastKind::FunctionToPointerDecay,
                    callee,
                    p,
                    ValueCategory::PRValue,
                    None,
                )
            }
            None => conv::decay(self, callee),
        };
        let ft = self.ety(f);
        // A pointer to member function is not callable by itself: it
        // needs an object (`(o.*pmf)()`, [expr.call]/1).
        let fn_ty = (!self.is_member_pointer(ft))
            .then(|| self.pointee_sugared(ft))
            .flatten()
            .filter(|p| self.ast.types.is_function(*p));
        let Some(fn_ty) = fn_ty else {
            let msg =
                self.diag(DiagId::sema_call_not_function, loc).arg(self.ty_arg(self.ety(callee)));
            self.emit(msg);
            return self.recover_err(&kids, loc);
        };
        let Some(proto) = self.sugared_proto(fn_ty) else {
            unreachable!(
                "`fn_ty` passed `is_function`, so its canonical type is a function \
                 type and `sugared_proto` falls back to its prototype"
            );
        };
        // clang `warn_call_wrong_number_of_arguments`: a call of a function
        // without a prototype whose definition has another parameter count.
        if proto.info().no_proto()
            && let Some(d) = named
            && let Some(def) = self
                .ast
                .redecls_of(d)
                .find(|&r| self.ast.decls.function(r).is_some_and(|f| f.body.is_some()))
            && let Some(f) = self.ast.decls.function(def)
            && self.ast.lists.len(f.params) != args.len()
        {
            let many = args.len() > self.ast.lists.len(f.params);
            let msg = self
                .diag(DiagId::sema_c_knr_wrong_arg_count, rparen)
                .arg(u8::from(many))
                .arg(self.decl_name(d))
                .range(self.expr_range(callee));
            self.emit(msg);
        }
        // clang `warn_strict_uses_without_prototype`, at the `(`: not for
        // an implicitly declared function, nor through a K&R definition's
        // type (clang takes its prototype).
        if proto.info().no_proto()
            && !args.is_empty()
            && self.ast.types.params(&proto).is_empty()
            && !named.is_some_and(|d| self.ast.decls.get(d).has(DeclFlags::IMPLICIT))
        {
            let name = named.map(|d| self.decl_name(d)).unwrap_or_default();
            let msg = self
                .diag(DiagId::sema_c_call_without_prototype, loc)
                .arg(u8::from(named.is_some()))
                .arg(name);
            self.emit(msg);
        }
        // A builtin is not overloadable, and its diagnostics name no
        // declaration (clang's `ConvertArgumentsForCall`).
        let adl_single = self.ovl.adl_single.take();
        let callee_info = named.map(|d| CallCallee {
            decl: d,
            overloadable: self.kind_of(d) == DeclKind::Function
                && self.ast.decls.builtin_id(d).is_none()
                && adl_single == Some(callee),
            enable_if: true,
            operator: false,
        });
        if !self.check_x86_interrupt_call(callee) {
            return self.recover_err(&kids, loc);
        }
        let callee_place =
            (!self.has_local_attempt_sink()).then(|| self.expr_row_performer(callee)).flatten();
        let conv_args = self.with_selection_place(callee_place, |s| {
            s.convert_call_args(callee_info, callee, args, &mut braced, &proto, loc, rparen)
        });
        if let Some(e) = single
            && !self.ovl.single_specs.is_empty()
        {
            self.finish_single_written_spec(e, conv_args.is_some());
        }
        let Some(conv_args) = conv_args else {
            // A one-candidate overload set: clang resolved it as a set.
            if adl_single == Some(callee) {
                self.note_call_recovery(Some(proto.ret()));
            }
            return self.recover_err(&kids, loc);
        };
        if named.and_then(|d| self.ast.decls.builtin_id(d))
            == Some(kiln_ast::decl::builtin::EXPECT_WITH_PROBABILITY)
            && !self.check_expect_probability(conv_args[2])
        {
            return self.recover_err(&kids, loc);
        }
        if let Some(id) = named.and_then(|d| self.ast.decls.builtin_id(d))
            && !self.check_builtin_ice_args(id, callee, &conv_args)
        {
            return self.recover_err(&kids, loc);
        }
        if let Some(d) = named
            && let Some(id) = self.ast.decls.builtin_id(d).or_else(|| self.ast.decls.lib_builtin(d))
        {
            self.note_dynamic_alloca(id, d, callee);
        }
        if named.and_then(|d| self.ast.decls.builtin_id(d))
            == Some(kiln_ast::decl::builtin::PREFETCH)
            && !self.check_prefetch(callee, &conv_args, rparen)
        {
            return self.recover_err(&kids, loc);
        }
        if let Some(d) = named {
            // A function invalid for an invalid parameter: its arguments
            // were checked, the call itself is erroneous and undiagnosed
            // (not constant-evaluated).
            if self.ast.decls.get(d).has(DeclFlags::INVALID) && self.invalid_by_param(d) {
                return self.recover_err(&kids, loc);
            }
            self.check_format_attr(d, &conv_args);
            self.check_absolute_value(d, callee, &conv_args);
        }
        self.check_sme_call(proto.info(), rparen);
        // A call of an SVE or SME builtin alias (WP-1792, WP-1793), after the
        // checks of the call itself (clang `CheckFunctionCall` precedes
        // `CheckBuiltinFunctionCall`).
        if let Some(d) = named
            && let Some((b, _)) = self.ast.builtin_alias(d)
            && !self.check_sve_builtin_call(d, b, callee, &conv_args)
        {
            return self.recover_err(&kids, loc);
        }
        let at = self.begin_loc(callee);
        let (ty, vk) = self
            .with_selection_place(call_place, |s| s.call_result_of(proto.ret(), loc, named, at));
        // `__builtin_assume(e)` never evaluates `e`: with possible side
        // effects the assumption is dropped (clang `-Wassume`).
        let mut flags = ExprFlags::NONE;
        if named.and_then(|d| self.ast.decls.builtin_id(d)) == Some(kiln_ast::decl::builtin::ASSUME)
            && let Some(&c) = conv_args.first()
            && self.has_possible_side_effects(c)
        {
            let msg = self.diag(DiagId::sema_assume_side_effects, self.begin_loc(c));
            self.emit(msg);
            flags = ExprFlags::ASSUME_IGNORED;
        }
        if adl_winner {
            flags = flags.with(ExprFlags::ADL);
        }
        if dependent_lookup {
            flags = flags.with(ExprFlags::DEPENDENT_CALLEE_LOOKUP);
        }
        let call = self.builder().call(f, &conv_args, ty, vk, loc, rparen, flags);
        let call = self.maybe_bind_temporary(call);
        match named {
            Some(d) => {
                self.check_immediate_invocation(call, d, Some(self.unwrap_call_callee(callee)))
            }
            None => call,
        }
    }

    /// Which part of a call's original lookup matters for mangling if
    /// Clang keeps the arguments dependent. A non-overloaded qualified
    /// function is still a direct callee in that case (WP-4413).
    fn dependent_callee_lookup(&self, e: ExprId) -> bool {
        let n = self.ast.exprs.get(e);
        if n.kind() != ExprKind::UnresolvedLookupExpr {
            return false;
        }
        let found = self.ast.unresolved_decls(e);
        n.aux() != 0
            || found.len() > 1
            || found.first().is_some_and(|&d| self.kind_of(d) == DeclKind::FunctionTemplate)
    }

    /// Converts the arguments of a call through a function of type `proto`
    /// ([expr.call]/7), appending the default arguments of the omitted
    /// trailing parameters ([dcl.fct.default]/1) when the callee is known.
    /// `braced` holds the braced-init-list arguments, parallel to `args`.
    /// Diagnoses and returns `None` on an arity or conversion error.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "one per part of the call; one step per paragraph of [expr.call]"
    )]
    pub(crate) fn convert_call_args(
        &mut self,
        named: Option<CallCallee>,
        callee: ExprId,
        args: &[ExprId],
        braced: &mut [Option<InitList>],
        proto: &kiln_ast::types::FuncProto,
        loc: Loc,
        rparen: Loc,
    ) -> Option<Vec<ExprId>> {
        let mut params: Vec<QualType> = self.ast.types.params(proto).to_vec();
        // C17 6.5.2.2p6: a call through a K&R definition's type converts
        // the arguments it has; the count is only warned about.
        if proto.info().no_proto() {
            params.truncate(args.len());
        }
        let variadic = proto.info().variadic();
        let n = params.len();
        let have = args.len();
        // Default arguments of the named function ([dcl.fct.default]/1;
        // a redeclaration holds the ones it inherits, /4).
        let pdecls: Vec<DeclId> = named
            .and_then(|c| self.ast.decls.function(c.decl))
            .map(|x| self.ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default();
        // [temp.inst]/12: the default arguments this call uses are
        // instantiated now (only when it uses one: the begin of a long
        // chain's callee is not free, WP-2201).
        if let Some(c) = named
            && n > have
        {
            // Where the instantiation is required: the call's start; at
            // clang 22 a member call's member name (`getExprLoc`).
            let poi = if self.clang_compat >= 22
                && self.ast.exprs.get(callee).kind() == ExprKind::MemberExpr
                && !self.is_static_method(c.decl)
            {
                self.eloc(callee)
            } else {
                self.begin_loc(callee)
            };
            for &p in pdecls.iter().take(n).skip(have) {
                if self.diagnose_unparsed_default_arg(c.decl, p, callee) {
                    return None;
                }
                if self.inst.lazy_defaults.contains_key(&p)
                    && !self.instantiate_lazy_default(c.decl, p, poi)
                {
                    return None;
                }
            }
        }
        let defaults: Vec<Option<ExprId>> = (0..n)
            .map(|i| {
                pdecls.get(i).and_then(|&p| self.ast.decls.param(p)).and_then(|x| x.default_arg)
            })
            .collect();
        let min = defaults.iter().rposition(Option::is_none).map_or(0, |i| i + 1);
        if have < min || (have > n && !variadic) {
            let few = have < min;
            match named {
                Some(c) if c.overloadable => {
                    let d = c.decl;
                    let msg = self
                        .diag(DiagId::sema_ovl_no_viable_function_in_call, self.begin_loc(callee))
                        .arg(self.decl_name(d))
                        .range(self.expr_range(callee));
                    let msg = self.about_callee(msg, callee, Some(d));
                    let detail = self.arity_detail(d, n, min, have, variadic);
                    let fl = self.ast.decls.get(d).loc();
                    let note = self.diag(DiagId::note_ovl_candidate_not_viable, fl).arg(detail);
                    self.emit(msg.with_note(note));
                }
                _ => {
                    let id = match (few, variadic || min != n) {
                        (true, true) => DiagId::sema_call_too_few_args_at_least,
                        (true, false) => DiagId::sema_call_too_few_args,
                        (false, _) => DiagId::sema_call_too_many_args,
                    };
                    let expected = if few { min } else { n };
                    // clang's direct-call diagnostics name the callee in a
                    // note and point at the `)` or the first extra argument.
                    let at = match named {
                        Some(_) if few => rparen,
                        Some(_) => self.begin_loc(args[n]),
                        None => loc,
                    };
                    let mut msg = self.diag(id, at).arg(expected).arg(have);
                    if let Some(c) = named.filter(|c| self.ast.decls.builtin_id(c.decl).is_none()) {
                        let d = c.decl;
                        let note = self
                            .diag(DiagId::note_entity_declared_here, self.ast.decls.get(d).loc())
                            .arg(format!("'{}'", self.decl_name(d)));
                        msg = msg.with_note(note);
                    }
                    self.emit(msg);
                }
            }
            return None;
        }
        let mut conv_args = Vec::with_capacity(have.max(n));
        for (i, &a) in args.iter().enumerate() {
            if i < n
                && named.is_none_or(|c| !c.operator)
                && !self.require_param_not_open_enum(params[i], a)
            {
                return None;
            }
            if let Some(l) = braced[i].take() {
                if i >= n {
                    let kind = self.variadic_call_kind(named.map(|c| c.decl), callee);
                    self.braced_variadic_argument(&l, kind);
                    return None;
                }
                conv_args.push(self.braced_argument(
                    named.map(|c| c.decl),
                    callee,
                    &l,
                    params[i],
                    (i, pdecls.get(i).copied()),
                )?);
                continue;
            }
            if i < n {
                let pt = conv::strip_cv(self, params[i]);
                let to = if self.ast.types.is_reference(params[i]) { params[i] } else { pt };
                // C17 6.5.2.2p7: a C structure argument is converted as if
                // by assignment ([`conv::c_assign::convert`]), a plain copy
                // with no constructor.
                let mut probe_attempts = crate::written_keys::AttemptBuf::new();
                if self.ast.types.as_record(to).is_some()
                    && !self.is_c()
                    && !self.is_err_expr(a)
                    && !self.expr_is_type_dependent(a)
                {
                    // A one-candidate overload set: a bad conversion
                    // sequence makes the candidate not viable
                    // ([over.match.viable]/4) where the direct path
                    // diagnoses the initialization.
                    if let Some(c) = named.filter(|c| c.overloadable) {
                        let collecting = self.push_attempt_collector();
                        let info = self.arg_info(a);
                        let opts = crate::overload::IcsOptions::CANDIDATE_ARG;
                        let bad = self.try_implicit_conversion(&info, to, opts).is_bad();
                        if collecting {
                            probe_attempts = self.pop_attempt_collector();
                        }
                        if bad {
                            if !probe_attempts.is_empty() {
                                if self.has_local_attempt_sink() {
                                    self.propagate_selection_attempts(probe_attempts);
                                } else if let Some(p) = self.expr_row_performer(callee) {
                                    self.attach_selection_attempts(p, probe_attempts);
                                } else {
                                    self.propagate_selection_attempts(probe_attempts);
                                }
                            }
                            self.bad_argument(c.decl, callee, a, params[i], i);
                            return None;
                        }
                    }
                    let note = match pdecls.get(i) {
                        Some(&p) => crate::class::DeletedAs::Param(self.param_decl_note(p)),
                        None => crate::class::DeletedAs::Call,
                    };
                    let at = self.begin_loc(a);
                    let callee_place = self
                        .expr_row_performer(callee)
                        .or_else(|| {
                            let c = self.ignore_paren_casts(callee);
                            self.pattern_node_performer(
                                kiln_ast::written_refs::PatternNode::Expr(c),
                                crate::performer::SiteKind::ExprRow,
                            )
                        })
                        .or_else(|| {
                            pdecls
                                .get(i)
                                .map(|&p| self.decl_type_performer(p))
                                .filter(|p| p.is_placed())
                        });
                    let built = if self.ast.types.as_record(self.ety(a)).is_some() {
                        self.with_selection_place(callee_place, |s| {
                            s.construct_from_class(a, to, ConvCtx::Argument, at, note)
                        })
                    } else {
                        self.with_selection_place(callee_place, |s| {
                            s.convert_to_class(a, to, ConvCtx::Argument, at, note)
                        })
                    };
                    if let Some(x) = built {
                        if !probe_attempts.is_empty() {
                            if let Some(place) = self.udc_performer_of_expr(x, a) {
                                self.attach_selection_attempts_held(place, probe_attempts);
                            } else if self.has_local_attempt_sink() {
                                self.propagate_selection_attempts(probe_attempts);
                            } else if let Some(p) = callee_place {
                                self.attach_selection_attempts(p, probe_attempts);
                            } else {
                                self.propagate_selection_attempts(probe_attempts);
                            }
                        }
                        // [temp.deduct.general]/8: in a SFINAE context, an
                        // argument whose copy-initialization failed (no
                        // viable or a deleted converting constructor, an
                        // inaccessible one) is a substitution failure in
                        // the immediate context, so the call fails as the
                        // class-source path's does, and no call is built
                        // over the recovered argument for a partial
                        // match's root to hold (a scoped enumeration
                        // converted through a converting constructor,
                        // WP-5119). Outside one the call is still built
                        // over the recovery (clang keeps the call after an
                        // access error).
                        if self.failed_in_sfinae(x) {
                            return None;
                        }
                        conv_args.push(x);
                        continue;
                    }
                }
                if named.is_some_and(|c| c.overloadable)
                    && matches!(self.ast.types.canonical_view(to), TypeView::LValueRef(_))
                    && self.ast.types.as_record(self.ety(a)).is_some()
                    && !self.is_err_expr(a)
                {
                    // The one-candidate set's conversion sequence: a
                    // deleted conversion function to a reference is no
                    // conversion ([over.match.ref], clang's
                    // `FindConversionForRefInit`).
                    let collecting = self.push_attempt_collector();
                    let info = self.arg_info(a);
                    let opts = crate::overload::IcsOptions::CANDIDATE_ARG;
                    let bad = self.try_implicit_conversion(&info, to, opts).is_bad();
                    if collecting {
                        let more = self.pop_attempt_collector();
                        self.merge_attempts(&mut probe_attempts, more);
                    }
                    if bad && let Some(c) = named {
                        if !probe_attempts.is_empty() {
                            if self.has_local_attempt_sink() {
                                self.propagate_selection_attempts(probe_attempts);
                            } else if let Some(p) = self.expr_row_performer(callee) {
                                self.attach_selection_attempts(p, probe_attempts);
                            } else {
                                self.propagate_selection_attempts(probe_attempts);
                            }
                        }
                        self.bad_argument(c.decl, callee, a, params[i], i);
                        return None;
                    }
                }
                // A one-candidate set's conversion sequence resolves a
                // function template-id again (clang `AddOverloadCandidate`).
                if named.is_some_and(|c| c.overloadable) {
                    self.rerun_template_id_resolution(a, to);
                }
                let arg_place = self
                    .expr_row_performer(callee)
                    .or_else(|| {
                        let c = self.ignore_paren_casts(callee);
                        self.pattern_node_performer(
                            kiln_ast::written_refs::PatternNode::Expr(c),
                            crate::performer::SiteKind::ExprRow,
                        )
                    })
                    .or_else(|| {
                        (!self.has_local_attempt_sink())
                            .then(|| {
                                pdecls
                                    .get(i)
                                    .map(|&p| self.decl_type_performer(p))
                                    .filter(|p| p.is_placed())
                            })
                            .flatten()
                    });
                let conv_res = self.with_selection_place(arg_place, |s| {
                    conv::implicit_convert(s, a, to, ConvCtx::Argument)
                });
                if !probe_attempts.is_empty() {
                    let udc = conv_res
                        .as_ref()
                        .ok()
                        .copied()
                        .and_then(|x| self.udc_performer_of_expr(x, a));
                    if let Some(place) = udc {
                        self.attach_selection_attempts_held(place, probe_attempts);
                    } else if self.has_local_attempt_sink() {
                        self.propagate_selection_attempts(probe_attempts);
                    } else if let Some(p) = arg_place {
                        self.attach_selection_attempts(p, probe_attempts);
                    } else {
                        self.propagate_selection_attempts(probe_attempts);
                    }
                }
                match conv_res {
                    Ok(x) => {
                        if self.is_c()
                            && let Some(&p) = pdecls.get(i)
                        {
                            let at = self.begin_loc(callee);
                            self.c_check_static_array_arg(at, p, x);
                        }
                        conv_args.push(x);
                    }
                    // C17 6.5.2.2p7: the argument is converted as if by
                    // assignment; clang notes the parameter.
                    Err(err) if conv::c_assign::is_c_assign_diag(err.id) => {
                        let mut d = err.diag_at(self, self.begin_loc(a));
                        if let Some(&p) = pdecls.get(i) {
                            d = d.with_note(self.param_decl_note(p));
                        }
                        self.emit(d);
                        match err.recovered {
                            Some(x) => conv_args.push(x),
                            None => return None,
                        }
                    }
                    Err(err) => {
                        // clang reports an ambiguous or deleted
                        // user-defined conversion of the selected
                        // function's argument as such, and so does a
                        // callee without overload resolution (its direct
                        // path, noting the parameter, unless a builtin);
                        // otherwise "no matching function".
                        let as_such = matches!(
                            err.id,
                            DiagId::sema_ovl_ambiguous_conversion
                                | DiagId::sema_ref_init_ambiguous
                                | DiagId::sema_conv_deleted_ctor
                                | DiagId::sema_complex_to_real_cxx
                                // [except.spec]/5 (C++14): checked once
                                // the conversion is performed.
                                | DiagId::sema_incompatible_exception_specs
                                | DiagId::sema_deep_exception_specs_differ
                        );
                        if let Some(c) = named.filter(|c| c.overloadable && !as_such) {
                            self.bad_argument(c.decl, callee, a, params[i], i);
                        } else {
                            let mut d = err.diag(self, a);
                            let builtin =
                                named.is_some_and(|c| self.ast.decls.builtin_id(c.decl).is_some());
                            if !builtin
                                && err.at.is_none()
                                && let Some(&p) = pdecls.get(i)
                            {
                                d = d.with_note(self.param_decl_note(p));
                            }
                            self.emit(d);
                        }
                        return None;
                    }
                }
            } else {
                conv_args.push(self.default_argument_promotion(a));
            }
        }
        for (i, &d) in defaults.iter().enumerate().skip(have) {
            let (Some(p), Some(e)) = (pdecls.get(i).copied(), d) else { break };
            let x = *self.ast.exprs.get(e);
            let used = self.ctx;
            let arg = self.builder().default_arg(p, used, x.ty(), x.value_category(), Loc::INVALID);
            // The call's location (clang's `Call->getExprLoc()`): since
            // clang 22 a member call's is the member name's, so a
            // `__builtin_LINE()` default argument of `x.\n f()` is `f`'s
            // line ([support.srcloc.cons]/2); before, the call's start.
            let call_begin = self.begin_loc(callee);
            let call_loc = if self.clang_compat >= 22
                && self.ast.exprs.get(callee).kind() == ExprKind::MemberExpr
            {
                self.ast.exprs.get(callee).loc()
            } else {
                call_begin
            };
            self.note_default_arg_use(arg, p, call_loc);
            self.note_default_use(arg, p, call_begin);
            conv_args.push(arg);
        }
        if have > n {
            let kind = self.variadic_call_kind(named.map(|c| c.decl), callee);
            self.check_variadic_args(&conv_args[n..have], kind);
        }
        if let Some(c) = named
            && c.enable_if
            && !self.check_enable_if_direct(c.decl, callee, &conv_args, loc)
        {
            return None;
        }
        // clang `checkCall`: also a static member function named by a
        // member access (`x.s(1)`), which is not `named` here.
        let checked = named.map(|c| c.decl).or_else(|| {
            let x = self.ignore_parens(callee);
            (self.ast.exprs.get(x).kind() == ExprKind::MemberExpr)
                .then(|| self.ast.exprs.decl(x))
                .filter(|&d| self.is_static_method(d))
        });
        if let Some(f) = checked {
            self.check_diagnose_if_call(f, &conv_args, rparen);
        }
        Some(conv_args)
    }

    /// How clang names the callee of a variadic call in its argument
    /// diagnostics (`getVariadicCallType`, the `{function|block|method|
    /// constructor}` select): 3 for a constructor, 2 for an instance
    /// member function or a call through a bound member (`(x.*pmf)(...)`),
    /// 0 otherwise.
    pub(crate) fn variadic_call_kind(&self, decl: Option<DeclId>, callee: ExprId) -> u8 {
        match decl {
            Some(d) if self.kind_of(d) == DeclKind::CXXConstructor => 3,
            Some(d) if self.is_instance_member(d) => 2,
            None if self.ety(callee) == QualType::BOUND_MEMBER => 2,
            Some(_) | None => 0,
        }
    }

    /// The checks of the promoted arguments `args` passed for the
    /// ellipsis ([expr.call]/12, clang `checkVariadicArgument`), made
    /// once the call is built (neither stops it): an argument of type
    /// `void` is an error ("cannot pass expression of type 'void' to
    /// variadic ..."); an object of class type with a non-trivial copy
    /// constructor, move constructor or destructor (conditionally-
    /// supported) is the `-Wnon-pod-varargs` error-by-default warning, a
    /// runtime-behavior diagnostic (not in an unevaluated operand or a
    /// constant-evaluated context). Both point at the argument's begin;
    /// `kind` is [`Sema::variadic_call_kind`]'s. clang skips the checks
    /// in a dependent context and makes them when the template is
    /// instantiated: an argument that would be diagnosed is recorded in
    /// `vararg_recheck`, and an instantiation that shares its call checks
    /// it then ([`Sema::mark_shared_expr_referenced`]).
    pub(crate) fn check_variadic_args(&mut self, args: &[ExprId], kind: u8) {
        let defer = self.in_template();
        for &a in args {
            if self.is_err_expr(a) || self.expr_is_type_dependent(a) {
                continue;
            }
            let t = self.ety(a);
            if defer {
                if self.ast.types.is_void(t)
                    || self.vararg_non_trivial(t)
                    || self.vararg_copies(a, t)
                {
                    let _ = self.vararg_recheck.insert(a, kind);
                }
                continue;
            }
            if self.unevaluated == 0 && self.vararg_copies(a, t) {
                // [conv.lval]/3.2: the lvalue-to-rvalue conversion of a
                // class glvalue copy-initializes a temporary, which uses
                // (and checks the access to) the copy or move constructor
                // ([class.access]/1; clang `DefaultVariadicArgumentPromotion`).
                // The temporary is not kept: the argument is passed as
                // before.
                let at = self.ast.exprs.get(a).loc();
                if self.vararg_copying == Some(a) {
                    // The copy selected a variadic constructor taking the
                    // object through its ellipsis (`S(...)` and a
                    // `volatile S` source, which no implicit copy
                    // constructor binds), whose argument is copied the same
                    // way again, without end. GCC rejects it; clang 22
                    // overflows its stack.
                    let msg = self
                        .diag(DiagId::sema_vararg_copy_recursive, self.begin_loc(a))
                        .arg(self.ty_arg(t));
                    self.emit(msg);
                    continue;
                }
                let ty = self.ast.types.canonical(t).without_quals();
                let outer = self.vararg_copying.replace(a);
                let copy = self.class_init_from_expr(ty, a, ConvCtx::Initialization, at);
                self.vararg_copying = outer;
                // One error for an argument that cannot be copied (clang).
                if copy.is_some_and(|x| self.is_err_expr(x)) {
                    continue;
                }
            }
            if self.ast.types.is_void(t) {
                let msg = self
                    .diag(DiagId::sema_cannot_pass_to_vararg, self.begin_loc(a))
                    .arg(self.ty_arg(t))
                    .arg(kind);
                self.emit(msg);
            } else if self.vararg_non_trivial(t) {
                let msg = self
                    .diag(DiagId::sema_non_pod_vararg, self.begin_loc(a))
                    .arg(self.ty_arg(t))
                    .arg(kind);
                self.diag_runtime_behavior_now(msg);
            }
        }
    }

    /// Whether the variadic argument `a` of type `t` is a glvalue of a
    /// complete class type, which the lvalue-to-rvalue conversion copies.
    fn vararg_copies(&self, a: ExprId, t: QualType) -> bool {
        !self.is_c()
            && self.ast.exprs.get(a).value_category() != ValueCategory::PRValue
            && self.ast.types.as_record(t).is_some_and(|r| self.ast.definition(r).is_some())
    }

    /// clang `isValidVarArgType` returning `VAK_Undefined` in C++11 and
    /// later: a complete class with a non-trivial copy constructor, move
    /// constructor or destructor.
    fn vararg_non_trivial(&self, t: QualType) -> bool {
        use crate::class::SpecialKind as K;
        let Some(r) = self.ast.types.as_record(t) else { return false };
        let Some(r) = self.ast.definition(r) else { return false };
        self.has_nontrivial(r, K::CopyCtor)
            || self.has_nontrivial(r, K::MoveCtor)
            || self.has_nontrivial(r, K::Dtor)
    }

    /// The type and value category of a call returning `ret`
    /// ([expr.call]/14), diagnosing an incomplete class result.
    pub(crate) fn call_result(&mut self, ret: QualType, loc: Loc) -> (QualType, ValueCategory) {
        self.call_result_of(ret, loc, None, loc)
    }

    /// [`Self::call_result`] for a call at `loc` of `callee` (the named
    /// function, if any) beginning at `at`: an incomplete class prvalue
    /// result is clang's `CheckCallReturnType` error at `at`, deferred to
    /// the end of an enclosing `decltype` operand ([dcl.type.decltype]/2).
    pub(crate) fn call_result_of(
        &mut self,
        ret: QualType,
        loc: Loc,
        callee: Option<DeclId>,
        at: Loc,
    ) -> (QualType, ValueCategory) {
        let (ty, vk) = if self.ast.types.is_reference(ret) {
            // [expr.call]/14: an rvalue reference to function is an
            // lvalue too (clang `Expr::getValueKindForType`).
            let r = self.non_reference(ret);
            let lvalue = matches!(self.ast.types.canonical_view(ret), TypeView::LValueRef(_))
                || self.ast.types.is_function(r);
            (r, if lvalue { ValueCategory::LValue } else { ValueCategory::XValue })
        } else if self.ast.types.as_record(ret).is_some() || self.ast.types.is_dependent(ret) {
            // [expr.type]/2: only a non-class prvalue loses its
            // cv-qualifiers; `const X f()` yields a `const X` prvalue
            // (clang `QualType::getNonLValueExprType`).
            (ret, ValueCategory::PRValue)
        } else {
            (conv::strip_cv(self, ret), ValueCategory::PRValue)
        };
        if vk == ValueCategory::PRValue
            && (self.ast.types.as_record(ty).is_some() || self.is_open_enum_instance(ty))
        {
            let call = crate::deduce::DeferredCall { loc, ty, callee, at };
            let unevaluated = self.unevaluated;
            if let Some((depth, calls)) = self.decltype_calls.last_mut()
                && *depth == unevaluated
            {
                calls.push(call);
            } else if !self.check_call_return(call) {
                // An invalid call (clang's `ExprError`): no follow-on
                // diagnostics.
                return (QualType::ERROR, vk);
            }
        }
        (ty, vk)
    }

    /// clang's "candidate function not viable" detail for an arity
    /// mismatch (`DiagnoseArityMismatch`): `n` parameters, `min` of them
    /// without a default argument, `have` arguments.
    pub(crate) fn arity_detail(
        &self,
        d: DeclId,
        n: usize,
        min: usize,
        have: usize,
        variadic: bool,
    ) -> String {
        // 0: at least, 1: at most, 2: exactly.
        let (mode, count) = if have < min {
            (if min != n || variadic { 0 } else { 2 }, min)
        } else {
            (if min == n { 2 } else { 1 }, n)
        };
        let pname = self
            .ast
            .decls
            .function(d)
            .and_then(|f| self.ast.lists.at::<DeclId>(f.params, 0))
            .map(|p| self.decl_name(p))
            .unwrap_or_default();
        if count == 1 && !pname.is_empty() {
            let provided = match have {
                0 => "no arguments were provided".to_owned(),
                1 => "1 argument was provided".to_owned(),
                k => format!("{k} arguments were provided"),
            };
            let how = [
                "requires at least argument",
                "allows at most single argument",
                "requires single argument",
            ][mode];
            return format!("{how} '{pname}', but {provided}");
        }
        let provided =
            if have == 1 { "1 was provided".to_owned() } else { format!("{have} were provided") };
        let need = ["at least ", "at most ", ""][mode];
        let plural = if count == 1 { "argument" } else { "arguments" };
        format!("requires {need}{count} {plural}, but {provided}")
    }

    /// The default argument promotions for a variadic argument
    /// ([expr.call]/12).
    pub(crate) fn default_argument_promotion(&mut self, a: ExprId) -> ExprId {
        let x = conv::decay(self, a);
        let t = self.ety(x);
        if self.ast.types.builtin(t) == Some(BuiltinType::Float) {
            return conv::implicit_convert(self, x, QualType::DOUBLE, ConvCtx::Argument)
                .unwrap_or(x);
        }
        if self.is_integral_or_enum(t) && !conv::is_scoped_enum(self, t) {
            return conv::integral_promotion(self, x);
        }
        // [expr.call]/12 (CWG722): a `std::nullptr_t` argument is
        // converted to `void *`; clang 22 builds the `NullToPointer` cast.
        if self.clang_compat >= 22 && self.is_nullptr_type(t) {
            let vp = self.ast.types.pointer_to(QualType::VOID);
            return conv::implicit_convert(self, x, vp, ConvCtx::Argument).unwrap_or(x);
        }
        x
    }

    /// `e.name` / `e->name` ([expr.ref]); `loc` is the name, `op_loc` the
    /// operator.
    pub fn act_on_member(
        &mut self,
        base: ExprId,
        name: Symbol,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        self.act_on_member_dn(base, DeclName::ident(name), loc, op_loc, arrow)
    }

    /// [`Sema::act_on_member`] naming any unqualified-id: an identifier,
    /// `operator@` or `operator T` (WP-121; destructor names go through
    /// [`Sema::act_on_member_destructor`]).
    pub fn act_on_member_dn(
        &mut self,
        base: ExprId,
        name: DeclName,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        self.act_on_member_q(base, None, name, loc, op_loc, arrow)
    }

    /// [`Sema::act_on_member_dn`] with an optional nested-name-specifier
    /// before the name (`e.N::m`, `p->B::f`, `e.::N::m`; [expr.ref]/4,
    /// WP-121).
    /// clang's `tryToRecoverWithCall` in `LookupMemberExpr`: a base naming
    /// a function callable with no arguments whose result is a class (for
    /// `.`) or a pointer to one (for `->`) gets "base of member reference
    /// is a function; perhaps you meant to call it with no arguments?"
    /// (fix-it `()`) and is recovered as that call ([expr.ref]/1).
    fn member_base_needs_call(&mut self, base: ExprId, arrow: bool) -> Option<ExprId> {
        let x = self.ignore_parens(base);
        if self.ast.exprs.get(x).kind() != ExprKind::DeclRefExpr {
            return None;
        }
        let d = self.ast.exprs.decl(x);
        if !matches!(self.kind_of(d), DeclKind::Function | DeclKind::CXXMethod)
            || self.is_class_member_ref(d)
        {
            return None;
        }
        let fty = self.ast.decls.get(d).ty()?;
        let TypeView::Function(p) = self.ast.types.view(self.ast.types.desugar_top(fty).ty())
        else {
            return None;
        };
        let ret = p.ret();
        let params = self.param_decls(d);
        if !params.iter().all(|&q| self.param_has_default(q)) || self.ast.types.is_dependent(ret) {
            return None;
        }
        let plausible = if arrow {
            self.ast.types.is_pointer(ret)
                && self
                    .ast
                    .types
                    .pointee(ret)
                    .is_some_and(|t| self.ast.types.as_record(t).is_some())
        } else {
            self.ast.types.as_record(ret).is_some()
        };
        if !plausible {
            return None;
        }
        let at = self.expr_loc(base);
        let end = self.expr_end_loc(base);
        let after = self.token_end(end).unwrap_or(end);
        let msg = self
            .diag(DiagId::sema_member_reference_needs_call, at)
            .fixit(kiln_diag::FixIt::insert(after, "()"));
        self.emit(msg);
        Some(self.act_on_call(base, &[], after, after))
    }

    pub fn act_on_member_q(
        &mut self,
        base: ExprId,
        qual: Option<crate::using::Qualifier>,
        name: DeclName,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        self.act_on_member_in(base, qual, None, None, name, loc, op_loc, arrow)
    }

    #[allow(clippy::too_many_arguments, reason = "the operands of a member access")]
    pub(crate) fn act_on_member_in(
        &mut self,
        base: ExprId,
        qual: Option<crate::using::Qualifier>,
        bound_base: Option<DeclId>,
        pre_found: Option<Found>,
        name: DeclName,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        self.act_on_member_in_kw(base, qual, bound_base, pre_found, name, false, loc, op_loc, arrow)
    }

    /// [`Sema::act_on_member_in`] for a member name written after `template`
    /// (`template_kw`): after the object half (`member_object`, including
    /// class completion) and before member lookup (`member_access_in`), a name
    /// that does not refer to a template is diagnosed via
    /// [`Sema::diagnose_template_kw_non_template`] (matching clang's
    /// `LookupMemberExprInRecord`: `RequireCompleteType`, then
    /// `LookupTemplateName`).
    #[allow(clippy::too_many_arguments, reason = "the operands of a member access")]
    pub(crate) fn act_on_member_in_kw(
        &mut self,
        base: ExprId,
        qual: Option<crate::using::Qualifier>,
        bound_base: Option<DeclId>,
        pre_found: Option<Found>,
        name: DeclName,
        template_kw: bool,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        if self.is_err_expr(base) {
            // An erroneous object that still carries a defined class type: at
            // parse time clang looks the name after `template` up in it (on a
            // `RecoveryExpr` base); during instantiation, stop at the base.
            if template_kw
                && qual.is_none()
                && pre_found.is_none()
                && self.inst.stack.is_empty()
                && let Some(def) = self.erroneous_object_class(base, arrow)
                && let Some(r) = self.diagnose_template_kw_non_template(base, def, None, name, loc)
            {
                return r;
            }
            return self.recover_err(&[base], loc);
        }
        let base = self.resolve_single_overload_candidate(base);
        // Before either recovery below, which calls a function named without a
        // call: the written `->` is applied to the function, not to the call.
        self.note_applied_arrow(base, arrow);
        if let Some(call) = self.member_base_needs_call(base, arrow) {
            return self.act_on_member_in_kw(
                call,
                qual,
                bound_base,
                pre_found,
                name,
                template_kw,
                loc,
                op_loc,
                arrow,
            );
        }
        // [expr.ref]/7.3.2: a bound member function base (`g.s.x` for a
        // member function `s`) is recovered by calling it, as clang's
        // `PerformMemberExprBaseConversion` does.
        if self.ety(base) == QualType::BOUND_MEMBER {
            let call = self.recover_bound_member(base);
            if self.is_err_expr(call) {
                return self.recover_err(&[call], loc);
            }
            return self.act_on_member_in_kw(
                call,
                qual,
                bound_base,
                pre_found,
                name,
                template_kw,
                loc,
                op_loc,
                arrow,
            );
        }
        if let Some(e) = self.try_dependent_member_q_in(
            base,
            qual,
            name,
            None,
            false,
            loc,
            arrow,
            pre_found.is_none(),
        ) {
            if let Some(owner) = bound_base {
                self.ast.note_dependent_using_owner(e, owner);
            }
            if let Some(ref pf) = pre_found {
                self.note_dep_member_found_from(e, pf);
            }
            if op_loc != loc {
                let _ = self.ast.templates.member_op_loc.insert(e, op_loc);
            }
            return e;
        }
        let (base, arrow) = match self.member_arrow_base(base, loc, op_loc, arrow) {
            Ok(x) => x,
            Err(e) => return e,
        };
        // clang `LookupMemberExpr`: `v.xy` / `p->xy` on an ext vector.
        if qual.is_none()
            && bound_base.is_none()
            && pre_found.is_none()
            && let Some(id) = name.as_ident()
            && let Some(vt) = self.ext_vector_base(base, arrow)
        {
            return self.ext_vector_member(base, vt, id, loc, op_loc, arrow);
        }
        let (b, obj_ty, def) = match self.member_object(base, loc, op_loc, arrow) {
            Ok(x) => x,
            Err(e) => return e,
        };
        // The object half of the access (base conversions, `operator->`, class
        // completion with its key links and debuginfo definition bit) has run;
        // diagnose a non-template name after `template` before member lookup.
        if template_kw
            && qual.is_none()
            && pre_found.is_none()
            && let Some(r) =
                self.diagnose_template_kw_non_template(base, def, bound_base, name, loc)
        {
            return r;
        }
        self.member_access_in(base, b, obj_ty, def, arrow, name, qual, bound_base, pre_found, loc)
    }

    /// The already-defined class of an erroneous object expression `base` in
    /// `base.m` / `base->m`, when its type is known; nothing is completed.
    fn erroneous_object_class(&self, base: ExprId, arrow: bool) -> Option<DeclId> {
        let bt = self.ety(base);
        let obj_ty = if !arrow {
            bt
        } else if self.ast.types.is_pointer(bt) {
            self.pointee_sugared(bt)?
        } else if self.ast.types.is_array(bt) {
            self.ast.types.element(bt)?
        } else {
            return None;
        };
        let rec = self.ast.types.as_record(obj_ty)?;
        self.ast.definition(rec)
    }

    /// [over.ref]/1: `x->m` on a class `x` is `(x.operator->())->m`;
    /// the base and whether the access is still an arrow. `Err` carries
    /// the recovery expression.
    pub(crate) fn member_arrow_base(
        &mut self,
        base: ExprId,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> Result<(ExprId, bool), ExprId> {
        if arrow && self.ast.types.as_record(self.ety(base)).is_some() {
            match self.arrow_base(base, op_loc) {
                crate::overload::arrow::ArrowBase::Arrow(e) => {
                    self.note_applied_arrow_chain(e);
                    Ok((e, true))
                }
                crate::overload::arrow::ArrowBase::Dot => Ok((base, false)),
                crate::overload::arrow::ArrowBase::Err => Err(self.recover_err(&[base], loc)),
            }
        } else {
            Ok((base, arrow))
        }
    }

    /// The object of a class member access `base.m` / `base->m`
    /// ([expr.ref]/2-4): the (decayed) base, the object type and the
    /// complete class definition. `Err` carries the recovery expression
    /// after the diagnostic.
    pub(crate) fn member_object(
        &mut self,
        base: ExprId,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> Result<(ExprId, QualType, DeclId), ExprId> {
        let (b, obj_ty) = if arrow {
            // clang `LookupMemberExpr`: the pointee or element type, or a
            // function type as written.
            let ot = self.ety(base);
            let pointee = if self.ast.types.is_pointer(ot) {
                self.pointee_sugared(ot)
            } else if self.ast.types.is_array(ot) {
                self.ast.types.element(ot)
            } else if self.ast.types.is_function(ot) {
                Some(ot)
            } else {
                None
            };
            let Some(p) = pointee else {
                let msg =
                    self.diag(DiagId::sema_operator_arrow_not_pointer, loc).arg(self.ty_arg(ot));
                self.emit(msg);
                return Err(self.recover_err(&[base], loc));
            };
            if self.ast.types.as_record(p).is_none() {
                let msg = self
                    .diag(DiagId::sema_member_reference_struct_union, op_loc)
                    .arg(self.ty_arg(p));
                self.emit(msg);
                return Err(self.recover_err(&[base], loc));
            }
            (conv::decay(self, base), p)
        } else {
            let bt = self.ety(base);
            if self.ast.types.as_record(bt).is_none() {
                let ptr_rec = self
                    .ast
                    .types
                    .pointee(bt)
                    .is_some_and(|p| self.ast.types.as_record(p).is_some())
                    && self.ast.types.is_pointer(bt);
                let msg = if ptr_rec {
                    self.diag(DiagId::sema_member_reference_suggestion, op_loc)
                        .arg(self.ty_arg(bt))
                        .arg("0")
                } else {
                    self.diag(DiagId::sema_member_reference_struct_union, op_loc)
                        .arg(self.ty_arg(bt))
                };
                self.emit(msg);
                return Err(self.recover_err(&[base], loc));
            }
            (base, bt)
        };
        let rec = self.ast.types.as_record(obj_ty).expect("checked above");
        // [expr.ref]/4 (clang diagnoses at the operator). A class being
        // defined is complete enough only where `this` may appear outside
        // a function body: its members declared so far are found (a
        // trailing return type naming `this->m`, [class.mem]/7).
        let collecting = self.push_attempt_collector();
        if self.instantiation_fails_no_base_read(obj_ty, op_loc) {
            if collecting {
                let attempts = self.pop_attempt_collector();
                self.propagate_selection_attempts(attempts);
            }
            return Err(self.recover_err(&[base], loc));
        }
        // A member access the pattern resolved into the current
        // instantiation (either a `MemberExpr` or a
        // `CXXDependentScopeMemberExpr` carrying its definition-time found
        // set, WP-4869 / WP-4921) is formed again with the member(s) it
        // found, without a completeness check (clang
        // `TreeTransform::RebuildMemberExpr`): a friend's trailing
        // `decltype(l.base())` or a member's declared
        // `decltype(((X*)nullptr)->fn(1))` on the class being
        // instantiated. Also where the class's definition is set aside by
        // an instantiation it triggered ([expr.ref]/4: the access appears
        // in the definition of that class; a member template's trailing
        // `decltype(m_)` deduced from a member declaration of the class
        // being instantiated, WP-1571).
        let resolved = std::mem::take(&mut self.pattern_member_access)
            && self
                .defining
                .iter()
                .chain(&self.suspended_defining)
                .any(|&d| self.ast.first(d) == self.ast.first(rec));
        // A lookup-only completion (rule B, spec/ast.md §18.14.11).
        let complete = resolved
            || self.this_outside_member_body(rec)
            || self.require_complete_no_base_read(obj_ty, op_loc);
        if collecting {
            let attempts = self.pop_attempt_collector();
            if !attempts.is_empty() {
                if self.has_local_attempt_sink() {
                    self.propagate_selection_attempts(attempts);
                } else if let Some(p) = self.expr_row_performer(base) {
                    self.attach_selection_attempts(p, attempts);
                } else {
                    self.propagate_selection_attempts(attempts);
                }
            }
        }
        let Some(def) = self.ast.definition(rec).filter(|_| complete) else {
            let msg = self
                .diag(DiagId::sema_member_reference_incomplete, op_loc)
                .arg(self.ty_arg(obj_ty));
            self.emit(self.incomplete_note(msg, obj_ty));
            return Err(self.recover_err(&[base], loc));
        };
        Ok((b, obj_ty, def))
    }

    /// A name declared by an anonymous union outside a class
    /// ([class.union.anon]/1): a member access chain rooted at the
    /// union's implicit variable.
    fn anonymous_member_ref(&mut self, d: DeclId, loc: Loc) -> ExprId {
        let chain: Vec<DeclId> =
            self.ast.lists.iter::<DeclId>(self.ast.indirect_field_chain(d)).collect();
        self.ast.decls.set_flags(d, DeclFlags::REFERENCED);
        let mut cur = self.build_decl_ref(chain[0], loc);
        for &f in &chain[1..] {
            let q = self.ast.types.effective_quals(self.ety(cur));
            cur = self.field_access(cur, f, q, false, loc);
        }
        cur
    }

    pub(crate) fn field_access(
        &mut self,
        base: ExprId,
        f: DeclId,
        quals: kiln_ast::types::Quals,
        arrow: bool,
        loc: Loc,
    ) -> ExprId {
        self.field_access_extra(base, f, quals, arrow, loc, None)
    }

    /// [`Self::field_access`] recording `extra` (the qualifier of
    /// `this->B::m`, which instantiation looks up in again: [class.qual]).
    pub(crate) fn field_access_extra(
        &mut self,
        base: ExprId,
        f: DeclId,
        quals: kiln_ast::types::Quals,
        arrow: bool,
        loc: Loc,
        extra: Option<kiln_ast::expr::DeclRefExtra>,
    ) -> ExprId {
        self.ast.decls.set_flags(f, DeclFlags::REFERENCED);
        let declared = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        let mutable = self.ast.decls.field(f).is_some_and(kiln_ast::decl::FieldData::is_mutable);
        let ty = if self.ast.types.is_reference(declared) {
            self.non_reference(declared)
        } else {
            let mut q = quals;
            if mutable {
                q = q - kiln_ast::types::Quals::CONST;
            }
            let t = if q.is_empty() { declared } else { self.ast.types.qualify(declared, q) };
            // The member of an object in an address space is in it (clang
            // `BuildFieldReferenceExpr`).
            let obj = self.ast.exprs.get(base).ty();
            let obj = if arrow { self.ast.types.pointee(obj).unwrap_or(obj) } else { obj };
            let space = self.ast.types.addr_space(obj);
            self.ast.types.with_addr_space(t, space)
        };
        self.build_member_expr(base, f, ty, arrow, loc, extra)
    }

    /// Marks the reference or member access `e` as containing an unexpanded
    /// pack when its written template arguments or its qualifier do, below
    /// clang compat 22 (WP-6382).
    pub(crate) fn mark_written_pack(
        &mut self,
        e: ExprId,
        extra: Option<kiln_ast::expr::DeclRefExtra>,
    ) {
        let Some(x) = extra.filter(|_| self.clang_compat < 22) else { return };
        let types = &self.ast.types;
        let args = x.template_args.map(|l| types.arg_list_flags(l));
        let scope = x.qualifier.map(|q| types.nns_flags(q));
        let pack = kiln_ast::types::TypeFlags::UNEXPANDED_PACK;
        if args.into_iter().chain(scope).any(|f| f.contains(pack)) {
            self.ast.exprs.mark_unexpanded_pack(e);
        }
    }

    /// Builds the `MemberExpr` `base.m`; one built in an unevaluated operand
    /// is not an odr-use (clang's `getNonOdrUseReasonInCurrentContext` in
    /// `BuildMemberExpr`).
    pub(crate) fn build_member_expr(
        &mut self,
        base: ExprId,
        m: DeclId,
        ty: QualType,
        arrow: bool,
        loc: Loc,
        extra: Option<kiln_ast::expr::DeclRefExtra>,
    ) -> ExprId {
        let e = self.builder().member(base, m, ty, arrow, loc, extra);
        self.mark_written_pack(e, extra);
        if self.unevaluated > 0 {
            let _ = self.ast.exprs.set_non_odr_use(e, NonOdrUse::Unevaluated);
        } else if self.reflection {
            self.note_consteval_only_member(e, m, ty);
        }
        e
    }

    // -- sizeof / alignof --------------------------------------------------------

    /// Enters an unevaluated operand ([expr.context]/1).
    pub fn enter_unevaluated(&mut self) {
        self.unevaluated += 1;
        self.push_cleanups();
    }

    /// Leaves an unevaluated operand: its temporaries are never created,
    /// so they add no cleanups to the enclosing full-expression (clang
    /// restores the parent's `CleanupInfo`).
    pub fn exit_unevaluated(&mut self) {
        self.unevaluated = self.unevaluated.saturating_sub(1);
        self.pop_cleanups();
    }

    fn trait_name(kind: TraitKind) -> &'static str {
        match kind {
            TraitKind::AlignOf => "alignof",
            TraitKind::PreferredAlignOf => "__alignof",
            TraitKind::DataSizeOf => "__datasizeof",
            _ => "sizeof",
        }
    }

    /// Checks the operand type of `sizeof`/`alignof` ([expr.sizeof]/1,
    /// [expr.alignof]/1). As clang `CheckUnaryExprOrTypeTraitOperand`,
    /// the diagnostics point at `loc` with `range`: an expression operand
    /// at its expression location with its range, a type operand at the
    /// keyword with the parenthesized type-id's range.
    fn check_trait_operand(
        &mut self,
        kind: TraitKind,
        ty: QualType,
        loc: Loc,
        range: Option<kiln_source::Span>,
    ) -> bool {
        // The layout read is a variable initialization's read (WP-5058).
        self.note_var_init_type_read(ty);
        self.check_trait_operand_named(kind, Self::trait_name(kind), ty, loc, range, false)
    }

    /// [dcl.align]/3: `alignas(type-id)` uses the type's alignment after
    /// validating it as an alignof operand (clang `CheckAlignasTypeArgument`).
    pub(crate) fn check_alignas_type_operand(&mut self, ty: QualType, loc: Loc) -> bool {
        self.check_trait_operand_named(TraitKind::AlignOf, "alignas", ty, loc, None, true)
    }

    fn check_trait_operand_named(
        &mut self,
        kind: TraitKind,
        name: &'static str,
        ty: QualType,
        loc: Loc,
        range: Option<kiln_source::Span>,
        reads_alignment: bool,
    ) -> bool {
        if self.is_error_type(ty) {
            return false;
        }
        // A dependent operand type is checked when it is substituted
        // ([temp.res.general]/6): `sizeof(void(T))` is a function type in
        // every instantiation, but clang `CreateUnaryExprOrTypeTraitExpr`
        // checks only a non-dependent type, so the uninstantiated
        // template is accepted.
        if self.is_dependent_type(ty) {
            return true;
        }
        let size_like = matches!(kind, TraitKind::SizeOf | TraitKind::DataSizeOf);
        let t = if size_like { self.non_reference(ty) } else { ty };
        // [expr.sizeof]/1, [expr.alignof]/1: in C++ a function type is an
        // error and `void` is an incomplete type; clang's GNU extensions
        // for both are C-only ("hard errors for SFINAE"; clang
        // `CheckExtensionTraitOperandType`, size and alignment 1).
        if self.is_c()
            && matches!(kind, TraitKind::SizeOf | TraitKind::AlignOf | TraitKind::PreferredAlignOf)
            && (self.ast.types.is_function(t) || self.ast.types.is_void(t))
        {
            let id = if self.ast.types.is_void(t) {
                DiagId::sema_sizeof_void
            } else {
                DiagId::sema_sizeof_function
            };
            let msg = self.diag(id, loc).arg(name);
            self.emit(Self::with_range(msg, range));
            return true;
        }
        if self.ast.types.is_function(t) {
            let msg = self.diag(DiagId::sema_sizeof_function_expr, loc).arg(name);
            self.emit(Self::with_range(msg, range));
            return false;
        }
        let check = if size_like {
            t
        } else {
            let mut x = self.non_reference(t);
            while let Some(e) = self.ast.types.element(x).filter(|_| self.ast.types.is_array(x)) {
                x = e;
            }
            x
        };
        if !self.require_complete(check, loc) {
            // clang names the checked type (`alignof`: the element type).
            let shown = if size_like { ty } else { check };
            let msg =
                self.diag(DiagId::sema_sizeof_incomplete, loc).arg(name).arg(self.ty_arg(shown));
            let msg = Self::with_range(msg, range);
            self.emit(self.incomplete_note(msg, shown));
            return false;
        }
        // clang `err_sizeof_alignof_typeof_sizeless`.
        if self.ast.types.is_sizeless(check) {
            let msg = self.diag(DiagId::sema_sizeof_sizeless, loc).arg(name).arg(self.ty_arg(ty));
            self.emit(Self::with_range(msg, range));
            return false;
        }
        if !size_like || self.ast.types.as_record(check).is_some() {
            self.note_opaque_enum_use(check);
        }
        if reads_alignment {
            let _ = self.query_type_size_align(check);
        } else {
            self.record_trait_operand_layout(check);
        }
        true
    }

    fn with_range(d: Diag, range: Option<kiln_source::Span>) -> Diag {
        match range {
            Some(r) => d.range(r),
            None => d,
        }
    }

    /// The range `( type-id )` of the type operand of the keyword at
    /// `kw` closed by `rparen`: the `(` is the first non-blank after the
    /// keyword (none in a macro expansion, whose text is not at hand).
    fn paren_type_range(&self, kw: Loc, rparen: Loc) -> Option<kiln_source::Span> {
        let sm = self.diags.sm();
        let (file, pos) = sm.offset_of(kw)?;
        let text = sm.text(file).as_bytes();
        let mut i = pos as usize;
        while text.get(i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
            i += 1;
        }
        while text.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if text.get(i) != Some(&b'(') {
            return None;
        }
        let open = sm.loc_in_range_of(kw, u32::try_from(i).ok()?)?;
        Some(kiln_source::Span::new(open, self.token_end(rparen).unwrap_or(rparen)))
    }

    /// `sizeof(T)` / `alignof(T)`.
    pub fn act_on_trait_type(
        &mut self,
        kind: TraitKind,
        ty: QualType,
        loc: Loc,
        rparen: Loc,
    ) -> ExprId {
        self.act_on_trait_type_with_place(kind, ty, loc, rparen, None)
    }

    /// [`Self::act_on_trait_type`] with an explicit selection performer for
    /// type-headed operands (`None` emits an on-demand `TypeQuery` row).
    pub fn act_on_trait_type_with_place(
        &mut self,
        kind: TraitKind,
        ty: QualType,
        loc: Loc,
        rparen: Loc,
        performer: Option<crate::performer::Performer>,
    ) -> ExprId {
        let range = self.paren_type_range(loc, rparen);
        self.trait_type_in(kind, ty, loc, rparen, range, performer)
    }

    /// [`Self::act_on_trait_type`] rebuilt by template instantiation:
    /// clang `RebuildUnaryExprOrTypeTrait` underlines the whole pattern
    /// expression, keyword to `)`.
    pub(crate) fn rebuild_trait_type(
        &mut self,
        kind: TraitKind,
        ty: QualType,
        loc: Loc,
        rparen: Loc,
        performer: Option<crate::performer::Performer>,
    ) -> ExprId {
        let range = kiln_source::Span::new(loc, self.token_end(rparen).unwrap_or(rparen));
        self.trait_type_in(kind, ty, loc, rparen, Some(range), performer)
    }

    fn trait_type_in(
        &mut self,
        kind: TraitKind,
        ty: QualType,
        loc: Loc,
        rparen: Loc,
        range: Option<kiln_source::Span>,
        performer: Option<crate::performer::Performer>,
    ) -> ExprId {
        if performer.is_some() {
            return self.with_collected_selection_place(performer, |s| {
                if s.check_trait_operand(kind, ty, loc, range) {
                    s.note_vla_type_use(ty);
                    let st = s.size_type();
                    let e = s.builder().trait_of_type(kind, ty, st, loc, rparen);
                    s.fix_opaque_enum_alignof(e, ty);
                    e
                } else {
                    s.recover_err(&[], loc)
                }
            });
        }
        let collecting = self.push_attempt_collector();
        let res = self.with_selection_place(None, |s| {
            if s.check_trait_operand(kind, ty, loc, range) {
                s.note_vla_type_use(ty);
                let st = s.size_type();
                let e = s.builder().trait_of_type(kind, ty, st, loc, rparen);
                s.fix_opaque_enum_alignof(e, ty);
                e
            } else {
                s.recover_err(&[], loc)
            }
        });
        if collecting {
            let attempts = self.pop_attempt_collector();
            if !attempts.is_empty() {
                self.finish_token_less_site_attempts(
                    loc,
                    kiln_ast::written_refs::TokenLessRole::TypeQuery,
                    attempts,
                );
            }
        }
        res
    }

    /// `sizeof e` (and the `alignof e` extension). The operand was parsed
    /// between [`Self::enter_unevaluated`] and [`Self::exit_unevaluated`].
    /// `sizeof...(name)` ([expr.sizeof]/5): `name` must name a pack. M2
    /// declares no packs, so this always fails (clang's wording).
    pub fn act_on_sizeof_pack(&mut self, name: Symbol, name_loc: Loc, loc: Loc) -> ExprId {
        let text = format!("'{}'", self.ast.symbols().as_str(name));
        let msg = self.diag(DiagId::sema_sizeof_pack_no_pack, name_loc).arg(text);
        self.emit(msg);
        self.recover_err(&[], loc)
    }

    pub fn act_on_trait_expr(&mut self, kind: TraitKind, e: ExprId, loc: Loc) -> ExprId {
        let collecting = self.push_attempt_collector();
        let res = self.with_selection_place(None, |s| s.build_trait_expr(kind, e, loc));
        if collecting {
            let attempts = self.pop_attempt_collector();
            if !attempts.is_empty() {
                self.finish_token_less_site_attempts(
                    loc,
                    kiln_ast::written_refs::TokenLessRole::TypeQuery,
                    attempts,
                );
            }
        }
        res
    }

    fn build_trait_expr(&mut self, kind: TraitKind, e: ExprId, loc: Loc) -> ExprId {
        // clang's `CreateUnaryExprOrTypeTraitExpr` checks placeholders
        // first: a bound member function is recovered by calling it.
        let e = self.recover_bound_member(e);
        if self.is_err_expr(e) {
            return self.recover_err(&[e], loc);
        }
        if self.is_bitfield(e) {
            // clang: at the operand's expression location, no range.
            let at = self.expr_loc(e);
            let msg = self.diag(DiagId::sema_sizeof_bitfield, at).arg(Self::trait_name(kind));
            self.emit(msg);
            return self.recover_err(&[e], loc);
        }
        if matches!(kind, TraitKind::AlignOf | TraitKind::PreferredAlignOf)
            && self.alignof_member_of_incomplete_class(e)
        {
            return self.recover_err(&[e], loc);
        }
        let e = self.resolve_single_overload_candidate(e);
        if self.reject_objectless_method(e) || self.check_overload_use(e) {
            return self.recover_err(&[e], loc);
        }
        if self.is_non_addressable_std_fn_ref(e) {
            let _ = self.diagnose_non_addressable_std_fn(e);
        }
        self.check_unevaluated_side_effects(e);
        // A type-dependent operand whose type is not itself dependent (a
        // static data member of the current instantiation declared as an
        // array of unknown bound, [temp.dep.expr]/3) is checked at
        // instantiation (clang `CreateUnaryExprOrTypeTraitExpr`).
        if self.ast.exprs.get(e).is_type_dependent() && !self.is_dependent_type(self.ety(e)) {
            let st = self.size_type();
            return self.builder().trait_of_expr(kind, e, st, loc);
        }
        let e = self.complete_expr_array_bound(e);
        let ty = self.ety(e);
        // [expr.sizeof]/1: in C++ an expression of function type is an
        // error, not the GNU extension the type form gets (a dependent
        // one when it is substituted). C gives it the type form's GNU
        // extension (clang `CheckUnaryExprOrTypeTraitOperand`).
        if !self.is_c() && self.ast.types.is_function(ty) && !self.is_dependent_type(ty) {
            let msg = self.diag(DiagId::sema_sizeof_function_expr, self.eloc(e));
            self.emit(msg.arg(Self::trait_name(kind)));
            return self.recover_err(&[e], loc);
        }
        if !self.check_trait_operand(kind, ty, self.expr_loc(e), Some(self.expr_range(e))) {
            return self.recover_err(&[e], loc);
        }
        if kind == TraitKind::SizeOf {
            self.warn_sizeof_array_decay(e);
            self.capture_vla_operand(e, ty);
            // An operand of variably modified type is evaluated (a GNU
            // extension; clang's `TransformToPotentiallyEvaluated`).
            let flags = self.ast.types.qflags(ty);
            if self.unevaluated == 0
                && flags.contains(kiln_ast::types::TypeFlags::VARIABLY_MODIFIED)
            {
                self.mark_operand_evaluated(e);
            }
        }
        let st = self.size_type();
        let x = self.builder().trait_of_expr(kind, e, st, loc);
        self.fix_opaque_enum_alignof(x, ty);
        x
    }

    /// clang `CheckUnaryExprOrTypeTraitOperand`'s `sizeof` warnings
    /// (WP-1312): a (parenthesized) array parameter, which is a pointer
    /// (`-Wsizeof-array-argument`, noting the parameter), and an operand
    /// of a binary operator whose array operand decays to the result's
    /// type (`-Wsizeof-array-decay`, at the operator).
    fn warn_sizeof_array_decay(&mut self, e: ExprId) {
        let x = self.ignore_parens(e);
        let n = *self.ast.exprs.get(x);
        if n.kind() == ExprKind::DeclRefExpr {
            let p = self.ast.exprs.decl(x);
            if self.kind_of(p) == DeclKind::ParmVar
                && self.ast.types.is_pointer(n.ty())
                && !self.is_dependent_type(n.ty())
                && let Some(o) = self.ast.decls.param(p).and_then(|d| d.original_ty)
                && self.ast.types.is_array(o)
            {
                let msg = self
                    .diag(DiagId::sema_sizeof_array_param, self.expr_loc(e))
                    .arg(self.ty_arg(n.ty()))
                    .arg(self.ty_arg(o))
                    .range(self.expr_range(e));
                let note = self.diag(DiagId::note_declared_at, self.ast.decls.get(p).loc());
                self.emit(msg.with_note(note));
            }
            return;
        }
        if n.kind() != ExprKind::BinaryOperator {
            return;
        }
        let ops = self.ast.exprs.operands(x);
        let (l, r) = (ops[0], ops[1]);
        for side in [l, r] {
            let s = *self.ast.exprs.get(side);
            if s.kind() == ExprKind::ImplicitCastExpr
                && self.ast.exprs.cast_kind(side) == CastKind::ArrayToPointerDecay
                && self.ast.types.same_type(s.ty(), n.ty())
            {
                let from = self.ety(self.ast.exprs.operand(side));
                let msg = self
                    .diag(DiagId::sema_sizeof_array_decay, n.loc())
                    .arg(self.ty_arg(s.ty()))
                    .arg(self.ty_arg(from))
                    .range(self.expr_range(side));
                self.emit(msg);
            }
        }
    }

    /// Whether `e` is a (parenthesized) non-dependent `DeclRefExpr` of
    /// array-of-unknown-bound type ([`Self::complete_expr_array_bound`]).
    fn names_incomplete_array(&self, e: ExprId) -> bool {
        let n = self.ast.exprs.get(self.ignore_parens(e));
        n.kind() == ExprKind::DeclRefExpr
            && !n.is_type_dependent()
            && matches!(self.ast.types.canonical_view(n.ty()), TypeView::IncompleteArray(_))
    }

    /// clang `completeExprArrayBound`: a (parenthesized) reference to a
    /// static data member of a class template specialization, or to an
    /// implicit variable template specialization (WP-907), declared as
    /// an array of unknown bound instantiates the member's definition,
    /// whose initializer or declarator gives the bound ([temp.inst]/4,
    /// [dcl.array]/3), and names that definition with its type, so that
    /// `sizeof(Ops)` sees the complete array. Anything else is returned
    /// unchanged. clang's other `getCompletedType` sites are a call
    /// argument (deduced against a reference parameter, or bound to
    /// one) and a reference or placeholder variable's initializer,
    /// the range of a range-based `for` included (WP-907).
    pub(crate) fn complete_expr_array_bound(&mut self, e: ExprId) -> ExprId {
        if !self.names_incomplete_array(e) {
            return e;
        }
        let inner = self.ignore_parens(e);
        let n = *self.ast.exprs.get(inner);
        let v = self.ast.exprs.decl(inner);
        let first = self.ast.first(v);
        let member =
            self.ast.instantiated_from(first).is_some() && self.inst_owner(first).is_some();
        let implicit_var = self.is_implicit_var_spec(first);
        if self.kind_of(v) != DeclKind::Var || !(member || implicit_var) {
            return e;
        }
        // The point of instantiation is the operand's location, an outer
        // parenthesis included (clang `E->getExprLoc()`).
        let loc = self.expr_loc(e);
        if implicit_var && !self.inst.member_defs.contains(&first) {
            // The specialization may have been declared before the template's
            // definition was seen. Find that definition at this use, where
            // the expression needs its bound ([temp.inst]/9).
            self.instantiate_late_var_spec(first, loc);
        } else {
            self.instantiate_static_member_def(first, loc);
        }
        // The latest declaration that knows the bound: the instantiated
        // definition (clang names `getDefinition()`).
        let complete = |s: &Self, x: DeclId| {
            s.ast.decls.get(x).ty().filter(|&t| {
                !s.is_error_type(t)
                    && !matches!(s.ast.types.canonical_view(t), TypeView::IncompleteArray(_))
            })
        };
        let Some((def, dty)) =
            self.ast.redecls_of(v).find_map(|x| complete(self, x).map(|t| (x, t)))
        else {
            return e;
        };
        let extra = self.ast.exprs.decl_ref_extra(inner).copied();
        let odr = self.ast.exprs.non_odr_use(inner);
        let r = self.builder().decl_ref(def, dty, n.loc(), extra, odr, ExprFlags::NONE);
        self.mark_written_pack(r, extra);
        if let Some(end) = self.ast.exprs.end_loc(inner) {
            let _ = self.ast.exprs.cold.end_loc.insert(r, end);
        }
        // Rewrap the parentheses around the new reference.
        let mut parens = Vec::new();
        let mut x = e;
        while x != inner && self.ast.exprs.get(x).kind() == ExprKind::ParenExpr {
            parens.push(x);
            x = self.ast.exprs.operand(x);
        }
        if x != inner {
            return e;
        }
        let mut out = r;
        for &p in parens.iter().rev() {
            let pn = *self.ast.exprs.get(p);
            let rparen = self.ast.exprs.end_loc(p).unwrap_or(pn.loc());
            out = self.builder().paren(out, pn.loc(), rparen);
        }
        out
    }

    /// clang `CheckAlignOfExpr`: `alignof` of a data member (named,
    /// ignoring parentheses) needs its class's layout, so the class must
    /// be complete (`struct U { int i; static_assert(alignof(i) == 4); }`
    /// is an error at the operand; [class.mem.general]/8: a
    /// `static_assert` is not a complete-class context).
    fn alignof_member_of_incomplete_class(&mut self, e: ExprId) -> bool {
        // clang reports at the operand's own exprLoc (a ParenExpr: its `(`).
        let inner = self.ignore_parens(e);
        let n = *self.ast.exprs.get(inner);
        if n.is_type_dependent()
            || !matches!(n.kind(), ExprKind::DeclRefExpr | ExprKind::MemberExpr)
        {
            return false;
        }
        let d = self.ast.exprs.decl(inner);
        if self.ast.decls.get(d).kind() != DeclKind::Field {
            return false;
        }
        let Some(parent) = self.ast.decls.get(d).ctx() else { return false };
        let incomplete = self
            .ast
            .decls
            .record(parent)
            .is_some_and(|r| !r.defn.contains(kiln_ast::decl::DefinitionBits::COMPLETE));
        if incomplete {
            let msg = self.diag(DiagId::sema_alignof_member_of_incomplete_class, self.eloc(e));
            self.emit(msg);
        }
        incomplete
    }

    // -- casts -------------------------------------------------------------------

    /// Marks the implicit conversions applied on top of `orig` (down to
    /// it) as part of an explicit cast.
    pub(crate) fn mark_explicit(&mut self, top: ExprId, orig: ExprId) {
        let mut cur = top;
        for _ in 0..64 {
            if cur == orig || self.ast.exprs.get(cur).kind() != ExprKind::ImplicitCastExpr {
                break;
            }
            self.ast.exprs.mark_part_of_explicit_cast(cur);
            cur = self.ast.exprs.operand(cur);
        }
    }

    /// [over.over]/1: the operand of a cast to `ty` that names an overload
    /// set resolves to the function `ty` selects; `None` after
    /// diagnosing.
    #[inline(never)]
    fn cast_overload_set(
        &mut self,
        style: CastStyle,
        ty: QualType,
        e: ExprId,
        loc: Loc,
    ) -> Option<ExprId> {
        use crate::overload::address::AddrCtx;
        let ctx = match style {
            CastStyle::Reinterpret => AddrCtx::Reinterpret,
            CastStyle::Static => AddrCtx::Cast(1),
            _ if self.ast.types.is_void(ty) => AddrCtx::Cast(0),
            _ => AddrCtx::Convert,
        };
        // clang reports a C-style cast at its type, just after the `(`.
        let at = if style == CastStyle::CStyle { loc.with_offset(1) } else { loc };
        // A deferred function template-id ([temp.deduct.funcaddr]/2,
        // WP-4841): `reinterpret_cast` and `const_cast` are not [over.over]
        // targets; `static_cast` to `void` or to a non-function type with an
        // implicit conversion resolves by explicit arguments alone; C-style
        // and functional casts try a function target first and fall back to
        // single-specialization resolution for their `reinterpret_cast` path.
        let is_ref = self.ast.types.is_reference(ty);
        let is_void = self.ast.types.is_void(ty);
        let check_before_perform =
            style.allows_static() && !is_ref && !is_void && self.overload_has_template_candidate(e);
        if self.overload_operand(e).is_some_and(|(u, _)| self.ast.templates.expr_targs.contains(u))
        {
            match style {
                CastStyle::Reinterpret | CastStyle::Const => {
                    if let Some(r) = self.resolve_single_template_id_at_use(e) {
                        self.forget_template_id(r);
                        return Some(r);
                    }
                }
                CastStyle::CStyle | CastStyle::Functional => {
                    if self.ast.types.is_function(self.address_target(ty).0) {
                        if check_before_perform {
                            self.holding_pending_uses(|s| {
                                let _ = s.address_match(e, ty);
                            });
                        }
                        if let Some(r) =
                            self.resolve_address_of_overloaded(e, ty, false, AddrCtx::Convert, at)
                        {
                            self.forget_template_id(r);
                            return Some(r);
                        }
                    }
                    if check_before_perform {
                        self.holding_pending_uses(|s| {
                            let _ = s.try_implicit_conversion(
                                &s.arg_info(e),
                                ty,
                                crate::overload::IcsOptions::NONE,
                            );
                        });
                    }
                    if let Some(r) = self.resolve_single_template_id_at_use(e) {
                        self.forget_template_id(r);
                        return Some(r);
                    }
                }
                CastStyle::Static => {
                    if is_void {
                        if let Some(r) = self.resolve_single_template_id_at_use(e) {
                            self.forget_template_id(r);
                            return Some(r);
                        }
                    } else if !self.ast.types.is_function(self.address_target(ty).0)
                        && !self
                            .try_implicit_conversion(
                                &self.arg_info(e),
                                ty,
                                crate::overload::IcsOptions::NONE,
                            )
                            .is_bad()
                        && let Some(r) = self.resolve_single_template_id_at_use(e)
                    {
                        self.forget_template_id(r);
                        return Some(r);
                    }
                }
                CastStyle::Dynamic => {}
            }
        }
        if check_before_perform {
            self.holding_pending_uses(|s| {
                let _ = s.address_match(e, ty);
            });
        }
        let r = self.resolve_address_of_overloaded(e, ty, true, ctx, at);
        if let Some(x) = r {
            self.forget_template_id(x);
        }
        r
    }

    /// An explicit type conversion `style<ty>(e)` ([expr.cast],
    /// [expr.static.cast], [expr.reinterpret.cast], [expr.const.cast],
    /// [expr.type.conv]). `loc` is the cast's start, `rparen` its closing
    /// `)`.
    pub fn act_on_cast(
        &mut self,
        style: CastStyle,
        ty: QualType,
        e: ExprId,
        loc: Loc,
        rparen: Loc,
    ) -> ExprId {
        // A misaligned `&m` converted here is dropped now, as clang
        // `BuildCStyleCastExpr` / `BuildCXXNamedCast` /
        // `BuildCXXFunctionalCastExpr` do, before the rest of the
        // enclosing full-expression is parsed: a nested full-expression
        // after it (a template argument, a lambda body, an instantiated
        // body) reports what is still pending (WP-659).
        if !self.misaligned.is_empty() && style != CastStyle::Dynamic {
            self.discard_misaligned_member_address(ty, e);
        }
        let r = if matches!(style, CastStyle::CStyle | CastStyle::Functional)
            && self.expr_is_value_dependent(e)
        {
            self.checking_dependent_cast(|s| s.build_explicit_cast(style, ty, e, loc, rparen))
        } else {
            self.build_explicit_cast(style, ty, e, loc, rparen)
        };
        if !self.is_err_expr(r) && !self.expr_is_type_dependent(r) {
            self.commit_template_id_use(e);
        }
        self.note_cast_written_type(r, ty);
        self.note_vla_type_use(ty);
        // A named cast ends at its `)` (clang `CXXNamedCastExpr::
        // getEndLoc`; coverage regions measure it, WP-1003).
        // For a C-style cast the `)` marks the end of the type-id,
        // before the operand. Substitution can supply the opening
        // location as a fallback when the source has no closing token.
        if matches!(
            self.ast.exprs.get(r).kind(),
            ExprKind::CStyleCastExpr
                | ExprKind::CXXStaticCastExpr
                | ExprKind::CXXConstCastExpr
                | ExprKind::CXXReinterpretCastExpr
        ) && self.ast.exprs.get(r).loc() == loc
            && rparen != Loc::INVALID
            && (style != CastStyle::CStyle || rparen != loc)
            && !self.ast.exprs.cold.end_loc.contains(r)
        {
            let _ = self.ast.exprs.cold.end_loc.insert(r, rparen);
        }
        r
    }

    /// Records the type as written `ty` of explicit cast `r` when the
    /// dump cannot rebuild it from the node (clang prints
    /// `getTypeAsWritten` for named and functional casts): the prvalue of
    /// a non-class cast drops the qualifiers and sugar of `CI` in `CI{1}`
    /// and `static_cast<CI>(x)`; a reference named by an alias.
    pub(crate) fn note_cast_written_type(&mut self, r: ExprId, ty: QualType) {
        let n = *self.ast.exprs.get(r);
        if !matches!(
            n.kind(),
            ExprKind::CXXFunctionalCastExpr
                | ExprKind::CXXStaticCastExpr
                | ExprKind::CXXConstCastExpr
                | ExprKind::CXXReinterpretCastExpr
                | ExprKind::CXXDynamicCastExpr
        ) || self.is_error_type(ty)
        {
            return;
        }
        // `const R` for a reference alias `R` is `R` ([dcl.ref]/1).
        let ty = if self.ast.types.is_reference(ty) { ty.without_quals() } else { ty };
        let rebuilt = match (self.ast.types.view(ty.ty()), n.value_category()) {
            (TypeView::LValueRef(p), ValueCategory::LValue)
            | (TypeView::RValueRef(p), ValueCategory::XValue) => p == n.ty(),
            (_, ValueCategory::PRValue) => ty == n.ty(),
            _ => false,
        };
        if !rebuilt {
            self.builder().set_cast_written_type(r, ty);
        }
    }

    /// Records the instantiation-dependent target type as written `ty` of
    /// conversion-function-id expression `r`
    /// ([`kiln_ast::expr::ColdExprData::conv_written_type`], spec/ast.md
    /// §5.11, WP-4704), keeping `DeclNameView::Conversion` canonical
    /// (spec/ast.md §3) while propagating instantiation-dependence and
    /// unexpanded-pack bits onto `r`.
    pub fn note_conv_written_type(&mut self, r: ExprId, ty: QualType) {
        if self.is_error_type(ty) {
            return;
        }
        let kind = self.ast.exprs.get(r).kind();
        let target = if kind == ExprKind::CXXReflectExpr {
            self.ast.exprs.reflect_dependent_name(r).unwrap_or(r)
        } else {
            r
        };
        let target_kind = self.ast.exprs.get(target).kind();
        if !matches!(
            target_kind,
            ExprKind::MemberExpr
                | ExprKind::DeclRefExpr
                | ExprKind::CXXDependentScopeMemberExpr
                | ExprKind::DependentScopeDeclRefExpr
                | ExprKind::UnresolvedLookupExpr
                | ExprKind::CXXReflectExpr
        ) {
            return;
        }
        self.builder().set_conv_written_type(target, ty);
        let flags = self.ast.types.qflags(ty);
        if flags.contains(kiln_ast::types::TypeFlags::INSTANTIATION_DEPENDENT) {
            self.ast.exprs.mark_instantiation_dependent(target);
            if target != r {
                self.ast.exprs.mark_instantiation_dependent(r);
            }
        }
        if flags.contains(kiln_ast::types::TypeFlags::UNEXPANDED_PACK) {
            self.ast.exprs.mark_unexpanded_pack(target);
            if target != r {
                self.ast.exprs.mark_unexpanded_pack(r);
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "one step per paragraph of [expr.cast]/4")]
    fn build_explicit_cast(
        &mut self,
        style: CastStyle,
        ty: QualType,
        e: ExprId,
        loc: Loc,
        rparen: Loc,
    ) -> ExprId {
        // `C(e)` ([dcl.type.class.deduct]/2, WP-071b).
        let ty = if style == CastStyle::Functional && !self.is_err_expr(e) {
            let ty = self.auto_cast_type(ty, &[e], None, loc);
            self.ctad_cast_type(ty, &[e], loc)
        } else {
            ty
        };
        let is_err = self.is_err_expr(e) || self.is_error_type(ty);
        if !is_err && (self.ast.types.is_dependent(ty) || self.expr_is_type_dependent(e)) {
            return self.dependent_cast(style, ty, e, loc, rparen);
        }
        // [expr.ref]/7.3.2: clang's `checkNonOverloadPlaceholders` recovers
        // a bound member function operand before any cast is checked.
        let (e, is_err) = if !is_err && self.ety(e) == QualType::BOUND_MEMBER {
            let e = self.recover_bound_member(e);
            (e, self.is_err_expr(e))
        } else {
            (e, is_err)
        };
        if style == CastStyle::Dynamic {
            return self.act_on_dynamic_cast(ty, e, loc, rparen);
        }
        if is_err {
            return self.recover(ty, &[e], loc);
        }
        // A class type is no [over.over] target: the cast
        // direct-initializes it through a constructor taking the set.
        let mut cast_ovl_src: Option<ExprId> = None;
        let e = if self.ety(e) == QualType::OVERLOAD
            && !self.overload_set_converts_to_class(
                e,
                ty,
                crate::overload::ics::IcsOptions::ALLOW_EXPLICIT,
            ) {
            if self.overload_has_template_candidate(e) {
                cast_ovl_src = Some(e);
            }
            match self.cast_overload_set(style, ty, e, loc) {
                Some(x) => x,
                None => return self.recover(ty, &[e], loc),
            }
        } else if style.allows_static() {
            self.retarget_cast_operand(e, ty)
        } else {
            e
        };
        if self.ast.types.is_reference(ty) {
            let res = self.ref_cast(style, ty, e, loc, rparen);
            if let Some(orig) = cast_ovl_src
                && style.allows_static()
                && !self.is_err_expr(res)
            {
                let referee = self.non_reference(ty);
                let r_un = self.ast.types.unqualified(self.ast.types.canonical(referee));
                if !self.ast.types.is_function(r_un) {
                    self.holding_pending_uses(|s| {
                        let _ = s.address_match(orig, r_un);
                    });
                }
            }
            return res;
        }
        // [expr.static.cast]/6: any expression can be converted to cv void.
        if self.ast.types.is_void(ty) {
            if style.allows_static() {
                if self.check_builtin_fn_use(e) {
                    return self.recover(ty, &[e], loc);
                }
                self.commit_template_id_use(e);
                self.discard_assignment_ref(e);
                // [expr.static.cast]/6: the operand is a discarded-value
                // expression (clang `CastOperation::CheckToVoid`).
                let e = self.ignored_value_conversions(e);
                let e = self.materialize_discarded(e);
                return self.explicit_cast(style, CastKind::ToVoid, e, ty, loc, rparen);
            }
            if style == CastStyle::Const {
                // clang `err_bad_const_cast_dest`: `void` is not a pointer.
                let msg = self
                    .diag(DiagId::sema_bad_const_cast_dest, loc)
                    .arg(style.select())
                    .arg(self.ty_arg(ty));
                self.emit(msg);
                return self.recover(ty, &[e], loc);
            }
            return self.bad_cast(style, e, ty, loc);
        }
        // A function template-id resolved early: the static_cast a cast
        // tries initializes the target (clang `TryStaticImplicitCast`,
        // its `InitializationSequence` and then its `Perform`, which
        // resolves it again; the early resolution is the first).
        if style.allows_static() {
            self.rerun_template_id_resolution(e, ty);
        }
        // clang `TryStaticImplicitCast`: a class target must be complete;
        // the use whose instantiation fails (a failed `static_assert` in
        // the class, [temp.inst]/2) fails quietly.
        if style.allows_static()
            && self.ast.types.as_record(ty).is_some()
            && self.instantiation_fails(ty, loc)
        {
            return self.recover(ty, &[e], loc);
        }
        // C: a cast of an `_Atomic` structure to its structure type casts
        // its value (clang's `DefaultLvalueConversion`, `AtomicToNonAtomic`).
        let e = if self.is_c() && self.ast.types.as_record(ty).is_some() {
            conv::c_atomic_record_value(self, e)
        } else {
            e
        };
        if self.is_c()
            && style == CastStyle::CStyle
            && self.ast.types.as_record(ty).is_some()
            && let Some(r) = self.c_record_self_cast(e, ty, loc, rparen)
        {
            return r;
        }
        // GNU cast to union (C only; C++ has no such cast, clang
        // `CheckCXXCStyleCast`).
        if self.is_c()
            && style == CastStyle::CStyle
            && let Some(r) = self.c_union_cast(e, ty, loc, rparen)
        {
            return r;
        }
        // [expr.static.cast]/4 with a class target: direct-initialization
        // of a temporary from an object of the same or a derived class
        // ([dcl.init.general]/16.6.2; clang's `ConstructorConversion`).
        if style.allows_static()
            && self.ast.types.as_record(ty).is_some()
            && let Some(x) = {
                let d = self
                    .diag(DiagId::sema_ovl_deleted_conversion_in_cast, loc)
                    .arg(style.select())
                    .arg(self.ty_arg(self.ety(e)))
                    .arg(self.ty_arg(ty));
                self.construct_from_class(
                    e,
                    ty,
                    ConvCtx::Cast,
                    loc,
                    crate::class::DeletedAs::Cast(d, style.select()),
                )
            }
        {
            if self.is_err_expr(x) {
                return x;
            }
            if x == e {
                // [class.abstract]/3: `T(f())` creates an object of `T`
                // like any other cast to it, though from C++17 on no
                // constructor is called for it (clang
                // `TryStaticImplicitCast`).
                if self.require_non_abstract_alloc(loc, ty) {
                    return self.recover(ty, &[x], loc);
                }
                return self.explicit_cast(style, CastKind::NoOp, x, ty, loc, rparen);
            }
            let x = self.maybe_bind_temporary(x);
            return self.explicit_cast(style, CastKind::ConstructorConversion, x, ty, loc, rparen);
        }
        // [expr.static.cast]/4: `T(e)`, `(T)e`, `static_cast<T>(e)` for
        // a class `T` direct-initialize a temporary by a constructor.
        if style.allows_static() && self.ast.types.as_record(ty).is_some() {
            let d = self
                .diag(DiagId::sema_ovl_deleted_conversion_in_cast, loc)
                .arg(style.select())
                .arg(self.ty_arg(self.ety(e)))
                .arg(self.ty_arg(ty));
            let site = crate::class::ConstructSite {
                loc,
                temp_end: None,
                rparen: None,
                // clang `InitializationKind::CreateFunctionalCast` /
                // `CreateCast`: the `)`; a C-style cast's range ends at its
                // operand's last token (WP-182).
                agg_end: Some(if style == CastStyle::CStyle {
                    self.expr_end_loc(e)
                } else {
                    rparen
                }),
                sites: crate::class::DiagSites {
                    access: loc,
                    deleted: loc,
                    deleted_as: crate::class::DeletedAs::Cast(d, style.select()),
                },
            };
            // The temporary has the written type, qualifiers and sugar
            // included ([expr.type.conv]/1, clang: `CV(1)` constructs a
            // `'CV':'const V'`).
            if let Some(x) = self.construct_class(ty, &[e], crate::class::InitStyle::Direct, site) {
                if self.is_err_expr(x) {
                    return x;
                }
                // A parenthesized aggregate initialization (P0960) is a
                // no-op cast of the initialized prvalue, as is the result
                // of a conversion function (CWG2327).
                if self.ast.exprs.get(x).kind() == ExprKind::ImplicitCastExpr {
                    self.keep_paren_list_begin(x, loc);
                    self.mark_explicit(x, e);
                    return self.explicit_cast(style, CastKind::NoOp, x, ty, loc, rparen);
                }
                let kind = if self.ast.exprs.get(x).kind() == ExprKind::CXXParenListInitExpr {
                    // The cast of one operand begins it, `T(a)` too, as
                    // clang (spec/ast.md §21).
                    self.keep_paren_list_begin(x, loc);
                    CastKind::NoOp
                } else {
                    CastKind::ConstructorConversion
                };
                let x = self.maybe_bind_temporary(x);
                return self.explicit_cast(style, kind, x, ty, loc, rparen);
            }
        }
        // [expr.static.cast]/4 with an array target: `T t(e);`, a
        // parenthesized aggregate initialization from C++20 (P0960,
        // P1975); `int[]` gets the bound 1 ([dcl.init.general]/16.5).
        // An initialization that fails is "static_cast from 'P' to
        // 'int[2]' is not allowed" (clang `TryStaticImplicitCast` fails
        // quietly).
        if style == CastStyle::Static
            && self.ast.types.is_array(ty)
            && self.std >= kiln_lex::Std::Cxx20
            && !self.expr_is_type_dependent(e)
        {
            let init = crate::init::Initializer::Paren(vec![e], loc, rparen);
            let tl = self.token_less_rollback_mark();
            let (x, stash) = self.capturing(|s| s.perform_init(ty, init, loc, false));
            if self.is_err_expr(x) || stash.has_error() {
                self.rollback_token_less(tl);
                return self.bad_cast(style, e, ty, loc);
            }
            self.release(stash, vec![]);
            let xt = self.ety(x);
            return self.explicit_cast(style, CastKind::NoOp, x, xt, loc, rparen);
        }
        if style.allows_static()
            && self.ast.types.as_record(ty).is_none()
            && self.ast.types.as_record(self.ety(e)).is_some()
        {
            return self.cast_user_conversion(style, e, ty, loc, rparen);
        }
        if style.allows_static() && self.ast.types.as_record(ty).is_some() {
            // The constructors were not considered: the class is
            // incomplete ([expr.static.cast]/4 initializes an object of it;
            // clang `TryStaticImplicitCast`'s `RequireCompleteType` with
            // `err_bad_cast_incomplete` at the cast). An undefined class
            // template specialization was reported by its instantiation.
            let reported = self.undefined_spec(ty).is_some_and(|r| {
                !self.ast.spec_info(r).is_some_and(|(_, s)| {
                    s.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization
                })
            });
            if !reported && !self.require_complete(ty, loc) {
                let msg = self.diag(DiagId::sema_bad_cast_incomplete, loc).arg(self.ty_arg(ty));
                self.emit(self.incomplete_note(msg, ty));
            }
            return self.recover(ty, &[e], loc);
        }
        // A `const_cast` or `reinterpret_cast` to a class type is none of
        // their conversions ([expr.const.cast], [expr.reinterpret.cast]):
        // rejected below as for any other type they cannot reach.
        let to = conv::strip_cv(self, ty);
        // clang `TryStaticCast`: the same for an enumeration that is still
        // incomplete ([expr.static.cast]/10, WP-5944), unless the operand
        // has that type already: nothing is converted then.
        if style.allows_static()
            && self.is_open_enum_instance(to)
            && !self.ast.types.same_unqualified(self.ety(e), to)
        {
            let msg = self.diag(DiagId::sema_bad_cast_incomplete, loc).arg(self.ty_arg(ty));
            self.emit(msg);
            return self.recover(ty, &[e], loc);
        }
        // Builtin functions and `__clang_arm_builtin_alias` / `clang_builtin_alias`
        // declarations can only be directly called (matches clang across
        // C-style, functional, `static_cast`, `const_cast`, and `reinterpret_cast`).
        let et_pre = self.ety(e);
        if (self.ast.types.is_function(et_pre) || et_pre == QualType::BUILTIN_FN)
            && self.check_builtin_fn_use(e)
        {
            return self.recover(ty, &[e], loc);
        }
        // const_cast part (and the qualification-only C-style cast).
        if style.allows_const() {
            // [expr.const.cast]/3: pointers and pointers to data members.
            let data_mp = |s: &Self, q| s.member_pointer_to_fn(q) == Some(false);
            let to_ptr = self.ast.types.is_pointer(to);
            let to_dmp = !to_ptr && data_mp(self, to);
            if style == CastStyle::Const && !to_ptr && !to_dmp {
                let msg = self
                    .diag(DiagId::sema_bad_const_cast_dest, loc)
                    .arg(style.select())
                    .arg(self.ty_arg(ty));
                self.emit(msg);
                return self.recover(ty, &[e], loc);
            }
            if to_ptr || to_dmp {
                let et0 = self.ety(e);
                let maybe_similar = if self.ast.types.is_array(et0) {
                    to_ptr && {
                        let dec = conv::array_decayed(self, et0);
                        self.similar_pointers(dec, to)
                    }
                } else if self.ast.types.is_function(et0) {
                    to_ptr && {
                        let dec = self.ast.types.pointer_to(et0);
                        self.similar_pointers(dec, to)
                    }
                } else if et0 == QualType::OVERLOAD || et0 == QualType::BOUND_MEMBER {
                    true
                } else {
                    let dec = conv::strip_cv(self, self.ast.types.as_atomic(et0).unwrap_or(et0));
                    ((to_ptr && self.ast.types.is_pointer(dec)) || (to_dmp && data_mp(self, dec)))
                        && self.similar_pointers(dec, to)
                };
                if maybe_similar {
                    let x = conv::decay(self, e);
                    let xt = self.ety(x);
                    if ((to_ptr && self.ast.types.is_pointer(xt)) || (to_dmp && data_mp(self, xt)))
                        && self.similar_pointers(xt, to)
                    {
                        self.mark_explicit(x, e);
                        return self.explicit_cast(style, CastKind::NoOp, x, to, loc, rparen);
                    }
                }
            }
            if style == CastStyle::Const {
                return self.bad_cast(style, e, ty, loc);
            }
        }
        // static_cast: an implicit conversion sequence ([expr.static.cast]/4).
        let cctx = if style.allows_const() { ConvCtx::CStyleCast } else { ConvCtx::Cast };
        if style.allows_static()
            && let Some(scs) = conv::standard_conversion(self, e, to, cctx)
        {
            let was = std::mem::replace(&mut self.explicit_conv, true);
            let was_access =
                std::mem::replace(&mut self.cast_ignores_base_access, style.ignores_base_access());
            let r = conv::apply_standard_conversion(self, e, &scs, to);
            self.explicit_conv = was;
            self.cast_ignores_base_access = was_access;
            match r {
                Ok(x) => {
                    self.mark_explicit(x, e);
                    return self.explicit_cast(style, CastKind::NoOp, x, to, loc, rparen);
                }
                Err(err) => {
                    self.emit_conv_error(err, loc);
                    return self.recover(ty, &[e], loc);
                }
            }
        }
        let x = conv::decay(self, e);
        self.mark_explicit(x, e);
        let xt = self.ety(x);
        // static_cast: inverses of standard conversions ([expr.static.cast]/7-14).
        if style.allows_static()
            && let Some(ck) = self.static_inverse(xt, to, style)
        {
            return self.explicit_cast(style, ck, x, to, loc, rparen);
        }
        // static_cast: a pointer to a base class as a pointer to a derived
        // class ([expr.static.cast]/11).
        if style.allows_static()
            && let Some(c) = self.static_downcast(style, x, to, loc, rparen)
        {
            return c;
        }
        // static_cast: a pointer to member of a derived class as a pointer
        // to member of a base class ([expr.static.cast]/12).
        if style.allows_static()
            && let Some(c) = self.static_mp_upcast(style, x, to, loc, rparen)
        {
            return c;
        }
        // C: a pointer to or from an integer (C17 6.5.4, WP-1285).
        if style == CastStyle::CStyle
            && self.is_c()
            && let Some(r) = self.c_pointer_int_cast(x, e, to, loc, rparen)
        {
            return r;
        }
        // reinterpret_cast ([expr.reinterpret.cast]).
        if style.allows_reinterpret() {
            match self.reinterpret(xt, to, style, loc) {
                Ok(Some(ck)) => return self.explicit_cast(style, ck, x, to, loc, rparen),
                // Diagnosed (clang's `TC_Failed` with its own message): the
                // cast is erroneous, so a default argument or initializer
                // it appears in is invalid, with no follow-on diagnostic.
                Err(()) => return self.recover(ty, &[e], loc),
                Ok(None) => {}
            }
        }
        self.bad_cast(style, e, ty, loc)
    }

    /// The node of an explicit cast `style` that succeeded with kind `ck`:
    /// a prvalue of `to`. A functional cast records its `)` (`rparen`).
    fn explicit_cast(
        &mut self,
        style: CastStyle,
        ck: CastKind,
        sub: ExprId,
        to: QualType,
        loc: Loc,
        rparen: Loc,
    ) -> ExprId {
        conv::note_enum_cast_fact_reads(self, ck, self.ety(sub), to);
        let vk = ValueCategory::PRValue;
        let flags = ExprFlags::NONE;
        if style == CastStyle::Functional {
            self.builder().functional_cast(ck, sub, to, vk, None, loc, rparen, flags)
        } else {
            self.builder().cast(style.kind(), ck, sub, to, vk, None, loc, flags)
        }
    }

    /// [expr.static.cast]/4 from a class to a non-class type `ty`: the
    /// user-defined conversion of the direct-initialization `ty t(e);`
    /// (explicit conversion functions are candidates), with clang's
    /// `tryDiagnoseOverloadedCast` errors.
    #[inline(never)]
    fn cast_user_conversion(
        &mut self,
        style: CastStyle,
        e: ExprId,
        ty: QualType,
        loc: Loc,
        rparen: Loc,
    ) -> ExprId {
        use crate::overload::{Ics, IcsOptions};
        let to = conv::strip_cv(self, ty);
        let from = self.ety(e);
        let collecting = self.push_attempt_collector();
        let a = self.arg_info(e);
        let ics = self.try_implicit_conversion(&a, to, IcsOptions::ALLOW_EXPLICIT);
        let cast_attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        let id = match ics {
            Ics::UserDefined(u) if !u.func.is_some_and(|f| self.ovl_deleted(f)) => {
                let res = self.user_convert(e, to, ConvCtx::Cast, loc);
                if !cast_attempts.is_empty() {
                    let udc = res
                        .as_ref()
                        .and_then(|r| r.as_ref().ok().copied())
                        .and_then(|x| self.udc_performer_of_expr(x, e));
                    if let Some(place) = udc {
                        self.attach_selection_attempts_held(place, cast_attempts);
                    } else {
                        self.propagate_selection_attempts(cast_attempts);
                    }
                }
                return match res {
                    Some(Ok(x)) if !self.is_err_expr(x) => {
                        self.mark_explicit(x, e);
                        self.explicit_cast(style, CastKind::NoOp, x, to, loc, rparen)
                    }
                    Some(Ok(_)) => self.recover(ty, &[e], loc),
                    Some(Err(err)) => {
                        self.emit_conv_error(err, loc);
                        self.recover(ty, &[e], loc)
                    }
                    // The sequence is no longer user-defined (the
                    // conversion nests past `MAX_UDC_DEPTH`): no conversion.
                    None => self.bad_cast(style, e, ty, loc),
                };
            }
            Ics::UserDefined(_) => {
                self.propagate_selection_attempts(cast_attempts);
                DiagId::sema_ovl_deleted_conversion_in_cast
            }
            Ics::Ambiguous { .. } => {
                self.propagate_selection_attempts(cast_attempts);
                DiagId::sema_ovl_ambiguous_conversion_in_cast
            }
            // clang's `TryStaticPointerDowncast` / `TryStaticMemberPointerUpcast`
            // diagnose a class operand of a cast to a pointer first.
            _ if self.ast.types.is_pointer(to) || self.is_member_pointer(to) => {
                self.propagate_selection_attempts(cast_attempts);
                let id = if self.ast.types.is_pointer(to) {
                    DiagId::sema_bad_static_cast_pointer_nonpointer
                } else {
                    DiagId::sema_bad_static_cast_member_pointer_nonmp
                };
                let msg = self.diag(id, loc).arg(self.ty_arg(from)).arg(self.ty_arg(ty));
                self.emit(msg);
                return self.recover(ty, &[e], loc);
            }
            _ if conv::has_conversion_functions(self, from) => {
                self.propagate_selection_attempts(cast_attempts);
                DiagId::sema_ovl_no_conversion_in_cast
            }
            _ => {
                self.propagate_selection_attempts(cast_attempts);
                let msg = self
                    .diag(DiagId::sema_nonviable_condition_no_candidates, loc)
                    .arg(self.ty_arg(from))
                    .arg(self.ty_arg(ty));
                self.emit(msg);
                return self.recover(ty, &[e], loc);
            }
        };
        let mut msg =
            self.diag(id, loc).arg(style.select()).arg(self.ty_arg(from)).arg(self.ty_arg(ty));
        let notes = self.udc_cast_notes(&a, to, id != DiagId::sema_ovl_no_conversion_in_cast);
        for n in notes {
            msg = msg.with_note(n);
        }
        self.emit(msg);
        self.recover(ty, &[e], loc)
    }

    /// clang `err_bad_cxx_cast_generic`. The target is not a reference, so
    /// the operand went through `DefaultFunctionArrayLvalueConversion`
    /// first and the message names the decayed type (`'int *'` for an
    /// `int[3]` lvalue, `'void (*)(int)'` for a function; [expr.cast]/4).
    fn bad_cast(&mut self, style: CastStyle, e: ExprId, ty: QualType, loc: Loc) -> ExprId {
        let from = self.ety(e);
        let from = if self.ast.types.is_array(from) {
            conv::array_decayed(self, from)
        } else if self.ast.types.is_function(from) {
            self.ast.types.pointer_to(from)
        } else {
            from
        };
        // [expr.static.cast]/11, /12: no static_cast gives a pointer from
        // a non-pointer or a pointer to member from a non-member-pointer;
        // the message of clang's `TryStaticPointerDowncast` /
        // `TryStaticMemberPointerUpcast` stands when no other rule applies
        // (a C-style or functional cast's reinterpret_cast included).
        if style.allows_static() && !self.is_c() {
            let to = conv::strip_cv(self, ty);
            let id = if self.ast.types.is_pointer(to) && !self.ast.types.is_pointer(from) {
                Some(DiagId::sema_bad_static_cast_pointer_nonpointer)
            } else if self.is_member_pointer(to) && !self.is_member_pointer(from) {
                Some(DiagId::sema_bad_static_cast_member_pointer_nonmp)
            } else {
                None
            };
            if let Some(id) = id {
                let msg = self.diag(id, loc).arg(self.ty_arg(from)).arg(self.ty_arg(ty));
                self.emit(msg);
                return self.recover(ty, &[e], loc);
            }
        }
        let msg = self
            .diag(DiagId::sema_bad_cxx_cast, loc)
            .arg(style.select())
            .arg(self.ty_arg(from))
            .arg(self.ty_arg(ty));
        self.emit(msg);
        self.recover(ty, &[e], loc)
    }

    /// Pointer types differing only in cv-qualification at any level
    /// ([conv.qual]/2 "similar", [expr.const.cast]/3): the levels below
    /// the first may be pointers, pointers to members of the same class
    /// or arrays of the same bound (`int A::**` and `const int A::**`).
    fn similar_pointers(&self, a: QualType, b: QualType) -> bool {
        conv::similar_same_levels(self, a, b)
    }

    /// True if converting pointer `from` to pointer `to` casts away
    /// constness ([expr.const.cast]/8), one level deep.
    fn casts_away_quals(&self, from: QualType, to: QualType) -> bool {
        match (self.ast.types.pointee(from), self.ast.types.pointee(to)) {
            (Some(f), Some(t)) => {
                let (fq, tq) =
                    (self.ast.types.effective_quals(f), self.ast.types.effective_quals(t));
                !tq.contains(fq)
            }
            _ => false,
        }
    }

    fn static_inverse(
        &mut self,
        from: QualType,
        to: QualType,
        style: CastStyle,
    ) -> Option<CastKind> {
        let types = &self.ast.types;
        // void* -> T* ([expr.static.cast]/13).
        if types.is_pointer(from) && types.is_pointer(to) {
            let fp = types.pointee(from)?;
            let tp = types.pointee(to)?;
            if types.is_void(fp) && !types.is_function(tp) {
                if !style.allows_const() && self.casts_away_quals(from, to) {
                    return None;
                }
                return Some(CastKind::BitCast);
            }
            return None;
        }
        let to_enum = types.as_enum(to).is_some();
        // One that is still incomplete converts to no other enumeration.
        let from_enum = types.as_enum(from).is_some() && !self.is_open_enum_instance(from);
        // integral/enum/floating -> enum ([expr.static.cast]/10).
        if to_enum {
            if types.is_integral(from) || from_enum {
                // The value is first converted to a fixed underlying type,
                // so one of `bool` is a boolean conversion (clang
                // `TryStaticCast`: `CK_IntegralToBoolean`).
                let to_bool = conv::rank::enum_data(self, to).is_some_and(|d| {
                    d.is_fixed()
                        && d.int_type.is_some_and(|i| types.builtin(i) == Some(BuiltinType::Bool))
                });
                return Some(if to_bool {
                    CastKind::IntegralToBoolean
                } else {
                    CastKind::IntegralCast
                });
            }
            if types.is_floating(from) {
                return Some(CastKind::FloatingToIntegral);
            }
        }
        // scoped enum -> arithmetic ([expr.static.cast]/9).
        if from_enum {
            if types.builtin(to) == Some(BuiltinType::Bool) {
                return Some(CastKind::IntegralToBoolean);
            }
            if types.is_integral(to) {
                return Some(CastKind::IntegralCast);
            }
            if types.is_floating(to) {
                return Some(CastKind::IntegralToFloating);
            }
        }
        None
    }

    /// clang `TryReinterpretCast` `IsAddressSpaceConversion` for the
    /// pointers `from` and `to`: the cast kind, `AddressSpaceConversion`
    /// when the pointee's address space changes; `None` when a
    /// `reinterpret_cast` may not change it (only into a superset of the
    /// pointee's space; a C-style cast between any two).
    fn reinterpret_space(
        &self,
        from: QualType,
        to: QualType,
        style: CastStyle,
    ) -> Option<CastKind> {
        let fs = self.ast.types.pointee_addr_space(from);
        let ts = self.ast.types.pointee_addr_space(to);
        if fs == ts {
            return Some(CastKind::BitCast);
        }
        if style == CastStyle::Reinterpret && !ts.is_superset_of(fs) {
            return None;
        }
        Some(CastKind::AddressSpaceConversion)
    }

    /// Qualifier loss under similar levels is ill-formed. For incoherent
    /// levels Clang builds the extension and lets the diagnostic's SFINAE
    /// response reject a substitution. Reference casts supply the written
    /// types here after computing the loss on their equivalent pointers.
    fn check_reinterpret_qualifiers(
        &mut self,
        loss: conv::CastAway,
        from: QualType,
        to: QualType,
        loc: Loc,
    ) -> Result<(), ()> {
        let id = match loss {
            conv::CastAway::None => return Ok(()),
            conv::CastAway::Similar | conv::CastAway::SimilarKind => {
                DiagId::sema_bad_cast_qualifiers_away
            }
            conv::CastAway::Incoherent => DiagId::ext_bad_cxx_cast_qualifiers_away_incoherent,
        };
        self.emit(
            self.diag(id, loc)
                .arg(CastStyle::Reinterpret.select())
                .arg(self.ty_arg(from))
                .arg(self.ty_arg(to)),
        );
        if loss == conv::CastAway::Incoherent { Ok(()) } else { Err(()) }
    }

    /// The `reinterpret_cast` part of cast `style` from `from` to `to`
    /// ([expr.reinterpret.cast]; clang `TryReinterpretCast`): the cast
    /// kind, `Ok(None)` when it does not apply (the caller reports the
    /// generic bad cast), or `Err(())` after a specific error (a pointer
    /// to a smaller integer, a vector of a different size: clang's
    /// `TC_Failed`), when the cast is erroneous.
    fn reinterpret(
        &mut self,
        from: QualType,
        to: QualType,
        style: CastStyle,
        loc: Loc,
    ) -> Result<Option<CastKind>, ()> {
        // clang `TryReinterpretCast`: a vector and a vector or integer of
        // the same data size (`areLaxCompatibleVectorTypes`) bit-cast.
        let (fv, tv) = (self.is_vector_type(from), self.is_vector_type(to));
        if fv || tv {
            if (!tv && !self.ast.types.is_integral(to))
                || (!fv && !self.ast.types.is_integral(from))
            {
                return Ok(None);
            }
            // `areLaxCompatibleVectorTypes`: never between a scalar and an
            // ext vector.
            let ext = |q| self.vector_parts(q).is_some_and(VecParts::is_ext);
            let scalar_ext = (!fv && ext(to)) || (!tv && ext(from));
            if !scalar_ext
                && self.lax_size(from).is_some()
                && self.lax_size(from) == self.lax_size(to)
            {
                return Ok(Some(CastKind::BitCast));
            }
            let id = if !tv {
                DiagId::sema_bad_cxx_cast_vector_to_scalar_different_size
            } else if !fv {
                DiagId::sema_bad_cxx_cast_scalar_to_vector_different_size
            } else {
                DiagId::sema_bad_cxx_cast_vector_to_vector_different_size
            };
            let msg =
                self.diag(id, loc).arg(style.select()).arg(self.ty_arg(from)).arg(self.ty_arg(to));
            self.emit(msg);
            return Err(());
        }
        // An enumeration in its own list, also to itself: it is incomplete
        // (clang's `isIntegralOrEnumerationType` is false for it).
        if self.is_open_enum_instance(from) || self.is_open_enum_instance(to) {
            return Ok(None);
        }
        let (fp, tp) = (self.ast.types.is_pointer(from), self.ast.types.is_pointer(to));
        if fp && tp {
            let Some(kind) = self.reinterpret_space(from, to, style) else {
                return Ok(None);
            };
            // [expr.reinterpret.cast]/2, [expr.const.cast]/8. A C-style
            // cast already permits a const_cast after reinterpretation.
            if style == CastStyle::Reinterpret {
                let loss = conv::casts_away_constness(self, from, to);
                self.check_reinterpret_qualifiers(loss, from, to, loc)?;
            }
            return Ok(Some(kind));
        }
        // [expr.reinterpret.cast]/10: a pointer to member of `X` of type
        // `T1` to a pointer to member of `Y` of type `T2` when both are
        // function types or both object types; the bits are kept, so a
        // null member pointer stays null (clang `TryReinterpretCast`,
        // `CK_ReinterpretMemberPointer`; the Itanium ABI gives every data
        // member pointer one size and every member function pointer one).
        if let (Some(ff), Some(tf)) =
            (self.member_pointer_to_fn(from), self.member_pointer_to_fn(to))
        {
            if ff != tf {
                return Ok(None);
            }
            if style == CastStyle::Reinterpret {
                let loss = conv::casts_away_constness(self, from, to);
                self.check_reinterpret_qualifiers(loss, from, to, loc)?;
            }
            return Ok(Some(CastKind::ReinterpretMemberPointer));
        }
        if tp && self.is_integral_or_enum(from) {
            return Ok(Some(CastKind::IntegralToPointer));
        }
        if fp && self.is_integral_or_enum(to) {
            let pw = u32::try_from(self.abi.pointer_size * 8).unwrap_or(64);
            if conv::int_width(self, to).is_some_and(|w| w < pw) {
                let msg =
                    self.diag(DiagId::sema_reinterpret_cast_small_int, loc).arg(self.ty_arg(to));
                self.emit(msg);
                return Err(());
            }
            return Ok(Some(CastKind::PointerToIntegral));
        }
        // [expr.reinterpret.cast]/4: a value of type `std::nullptr_t`
        // converts to an integral type (not an enumeration) with the
        // meaning and validity of `(void*)0`'s conversion (clang
        // `TryReinterpretCast`).
        if self.is_nullptr_type(from) && self.ast.types.is_integral(to) {
            let pw = u32::try_from(self.abi.pointer_size * 8).unwrap_or(64);
            if conv::int_width(self, to).is_some_and(|w| w < pw) {
                let msg =
                    self.diag(DiagId::sema_reinterpret_cast_small_int, loc).arg(self.ty_arg(to));
                self.emit(msg);
                return Err(());
            }
            return Ok(Some(CastKind::PointerToIntegral));
        }
        if style == CastStyle::Reinterpret
            && self.is_integral_or_enum(from)
            && self.ast.types.same_unqualified(from, to)
        {
            return Ok(Some(CastKind::NoOp));
        }
        Ok(None)
    }
}

/// "1st", "2nd", "3rd", "4th", ...
pub(crate) fn ordinal(n: usize) -> String {
    let suffix = match (n % 10, n % 100) {
        (1, x) if x != 11 => "st",
        (2, x) if x != 12 => "nd",
        (3, x) if x != 13 => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// The operand kind of a rejected user-defined literal, which selects
/// The AST form of a literal's base.
pub(crate) const fn ast_radix(r: kiln_lex::literal::Radix) -> Radix {
    match r {
        kiln_lex::literal::Radix::Binary => Radix::Binary,
        kiln_lex::literal::Radix::Octal => Radix::Octal,
        kiln_lex::literal::Radix::Decimal => Radix::Decimal,
        kiln_lex::literal::Radix::Hex => Radix::Hex,
    }
}

/// clang's wording for the failed literal-operator lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UdOperand {
    Integer,
    Float,
    /// A character literal of the given type.
    Char(QualType),
    /// A string literal of the given element type.
    String(QualType),
}

/// The function a call names, for default arguments and diagnostics.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CallCallee {
    /// The function.
    pub(crate) decl: DeclId,
    /// A non-member function named by an id-expression: clang reports
    /// arity errors through overload resolution ("no matching function").
    pub(crate) overloadable: bool,
    /// Whether the call checks the function's `enable_if` conditions
    /// itself: not when overload resolution chose the function (it
    /// checked them, binding an explicit object member function's
    /// arguments as clang does, [`Sema::check_enable_if`]).
    pub(crate) enable_if: bool,
    /// Whether the call is written in operator notation (`a + b`, `a(b)`
    /// for a class object `a`), not as a call of a named function.
    pub(crate) operator: bool,
}

impl CallCallee {
    /// The method `decl`, called by its name or through an object.
    pub(crate) fn method(decl: DeclId, enable_if: bool) -> Self {
        Self { decl, overloadable: false, enable_if, operator: false }
    }
}

/// An overload set in the order clang lists it: an unqualified lookup
/// newest first, as for a non-template set (spec/sema-overload.md §2.1).
fn lookup_set_order(decls: &[DeclId], unqualified: bool) -> Vec<DeclId> {
    if unqualified { decls.iter().rev().copied().collect() } else { decls.to_vec() }
}

/// The operands of a non-dependent conditional expression being checked
/// ([expr.cond]): the original condition `c`, its converted form `c2`,
/// the arms and the location.
#[derive(Clone, Copy, Debug)]
struct CondOps {
    c: ExprId,
    c2: ExprId,
    t: ExprId,
    f: ExprId,
    loc: Loc,
}

/// The `DeclRefExpr`s of a full-expression that are potential results of
/// an lvalue-to-rvalue operand (the constant non-odr-use candidates of
/// [basic.def.odr]/5.2), sorted for a logarithmic membership test.
/// [`Sema::act_on_full_expr_at`] tests every pending reference of the
/// full-expression against them: with a linear search a braced
/// initializer of N elements naming constant variables (`{a[0], a[1],
/// ...}`) was O(N^2), 1.2 s for an 8,000-element constant table
/// (WP-1335). The only query is [`Self::contains`].
pub(crate) struct ConstantCandidates(Vec<ExprId>);

impl ConstantCandidates {
    /// The candidates `v`, in any order, with repeats.
    pub(crate) fn new(mut v: Vec<ExprId>) -> Self {
        v.sort_unstable();
        v.dedup();
        Self(v)
    }

    /// Whether `r` is a candidate (a binary search).
    pub(crate) fn contains(&self, r: ExprId) -> bool {
        self.0.binary_search(&r).is_ok()
    }
}

/// The operands calls receive in one full-expression, for
/// [`Sema::closure_copy_reads_variable`]: walked lazily.
pub(crate) struct CallOperands {
    /// The variable the full-expression initializes, if any.
    pub(crate) var_init: Option<DeclId>,
    /// [`Sema::call_operand_names`] of the full-expression, once walked.
    names: Option<Vec<ExprId>>,
}

impl CallOperands {
    /// For a full-expression initializing `var_init`, not yet walked.
    pub(crate) const fn new(var_init: Option<DeclId>) -> Self {
        CallOperands { var_init, names: None }
    }
}

#[cfg(test)]
mod constant_candidates_tests {
    use super::ConstantCandidates;
    use kiln_ast::ExprId;
    use kiln_ast::ids::RawId;

    fn id(i: u32) -> ExprId {
        ExprId::from_raw(i).expect("a non-zero id")
    }

    /// WP-1335: the candidates are kept sorted and unique, whatever order
    /// the walk found them in, so membership is a binary search.
    #[test]
    fn sorted_unique_membership() {
        let c = ConstantCandidates::new(vec![id(9), id(3), id(9), id(5), id(1)]);
        assert_eq!(c.0, vec![id(1), id(3), id(5), id(9)]);
        assert!(c.contains(id(5)) && c.contains(id(1)) && c.contains(id(9)));
        assert!(!c.contains(id(2)) && !c.contains(id(10)));
        assert!(!ConstantCandidates::new(Vec::new()).contains(id(1)));
    }
}

/// How many answers [`Sema::begin_loc`] remembers.
const BEGIN_MEMO: usize = 4;

/// The last answers of [`Sema::begin_loc`] ([`Sema::begin_memo`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct BeginMemo {
    /// The expressions and where they begin, `len` of them, the oldest
    /// replaced first (`next`).
    known: [(ExprId, Loc); BEGIN_MEMO],
    len: usize,
    next: usize,
    /// The size of `expr_begin` when they were found: an expression
    /// given its own begin since makes them stale.
    stamp: usize,
}

impl Default for BeginMemo {
    fn default() -> Self {
        // The slots past `len` are never read.
        let unused = (ExprId::new(1), Loc::default());
        BeginMemo { known: [unused; BEGIN_MEMO], len: 0, next: 0, stamp: 0 }
    }
}
