//! Standard conversion sequences ([over.ics.scs]) and their ranking
//! ([over.ics.rank]/3.2, /4), following clang's `IsStandardConversion`
//! and `CompareStandardConversionSequences`.

use kiln_ast::expr::ValueCategory;
use kiln_ast::types::{BuiltinType, FloatFormat, TypeView};
use kiln_ast::{ExprId, QualType, TypeId};
use kiln_source::Loc;

use super::bases::is_derived_from;
use super::qual::{QualRelation, is_function_pointer_conversion, qualification_relation};
use super::rank::{
    FloatOrder, enum_data, float_format, float_order, format_subset, is_integral_or_unscoped_enum,
    is_scoped_enum, is_unscoped_enum, promoted_type,
};
use super::{ConvCtx, array_decayed, bit_field_width, is_null_pointer_constant, strip_cv};
use crate::Sema;

/// The first conversion of a standard conversion sequence ([conv.lval],
/// [conv.array], [conv.func]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub enum FirstStep {
    /// None.
    Identity,
    /// Lvalue-to-rvalue conversion.
    LValueToRValue,
    /// Array-to-pointer conversion.
    ArrayToPointer,
    /// Function-to-pointer conversion.
    FunctionToPointer,
}

/// The second conversion: a promotion or conversion ([over.ics.scs]
/// table 19).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub enum SecondStep {
    /// None.
    Identity,
    /// [conv.prom].
    IntegralPromotion,
    /// [conv.fpprom].
    FloatingPromotion,
    /// [conv.integral].
    IntegralConversion,
    /// [conv.double].
    FloatingConversion,
    /// [conv.fpint].
    FloatingIntegral,
    /// [conv.ptr], including null pointer conversions.
    PointerConversion,
    /// [conv.mem], including null member pointer conversions.
    MemberPointerConversion,
    /// [conv.bool].
    BooleanConversion,
    /// A class argument for a parameter (or reference) of a base class
    /// type ([over.best.ics]/6, [over.ics.ref]/1): Conversion rank.
    DerivedToBase,
    /// A scalar splatted to an ext vector (clang `ICK_Vector_Splat`; an
    /// extension).
    VectorSplat,
    /// A bitcast between vectors of compatible types or (lax) the same
    /// size (clang `ICK_Vector_Conversion`; an extension).
    VectorConversion,
    /// `_Complex float` to `_Complex double` (clang `ICK_Complex_Promotion`;
    /// Promotion rank).
    ComplexPromotion,
    /// Between complex types (clang `ICK_Complex_Conversion`).
    ComplexConversion,
    /// Between a complex and a real type (clang `ICK_Complex_Real`; a rank
    /// worse than Conversion).
    ComplexReal,
}

/// The third conversion ([conv.fctptr], [conv.qual]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub enum ThirdStep {
    /// None.
    Identity,
    /// Function pointer conversion.
    FunctionPointer,
    /// Qualification conversion.
    Qualification,
}

/// The rank of a standard conversion sequence ([over.ics.scs]/3),
/// ordered best first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum ConvRank {
    /// Exact Match.
    ExactMatch,
    /// Promotion.
    Promotion,
    /// Conversion.
    Conversion,
    /// clang's `ICR_Complex_Real_Conversion` (a complex-real conversion).
    ComplexReal,
}

/// How an unscoped enumeration with a fixed underlying type was promoted
/// ([over.ics.rank]/4.2).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub enum FixedEnumPromotion {
    /// Not such a promotion.
    None,
    /// To the underlying type.
    ToUnderlying,
    /// To the promoted underlying type.
    ToPromotedUnderlying,
}

/// How a standard conversion sequence binds a reference
/// ([over.ics.ref]; clang's `StandardConversionSequence` binding bits).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash, kiln_snap::Snap)]
pub struct RefBinding(u8);

impl RefBinding {
    /// Not a reference binding.
    pub const NONE: RefBinding = RefBinding(0);
    /// The sequence binds a reference.
    pub const IS_REF: RefBinding = RefBinding(1);
    /// The reference binds directly ([dcl.init.ref]/5.1, /5.3).
    pub const DIRECT: RefBinding = RefBinding(2);
    /// The reference is an lvalue reference.
    pub const LVALUE_REF: RefBinding = RefBinding(4);
    /// The reference binds an rvalue (or a temporary).
    pub const BINDS_RVALUE: RefBinding = RefBinding(8);
    /// The reference binds a function lvalue.
    pub const BINDS_FUNCTION_LVALUE: RefBinding = RefBinding(16);
    /// The implicit object parameter of a member function declared
    /// without a ref-qualifier ([over.ics.rank]/3.2.3).
    pub const OBJECT_NO_REF_QUAL: RefBinding = RefBinding(32);
    /// The implicit object parameter of a static member function: never
    /// compared ([over.match.best.general]/1).
    pub const IGNORED: RefBinding = RefBinding(64);

    /// All of `o`'s bits are set.
    pub fn contains(self, o: RefBinding) -> bool {
        self.0 & o.0 == o.0
    }

    /// The union.
    #[must_use]
    pub fn with(self, o: RefBinding) -> RefBinding {
        RefBinding(self.0 | o.0)
    }
}

/// A standard conversion sequence ([over.ics.scs]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct StandardConversion {
    /// The first conversion.
    pub first: FirstStep,
    /// The second conversion.
    pub second: SecondStep,
    /// The third conversion.
    pub third: ThirdStep,
    /// The source expression's type.
    pub from: QualType,
    /// The type after each conversion (clang's `getToType(0..3)`).
    pub to_types: [QualType; 3],
    /// The source is a null pointer constant and the second conversion a
    /// null (member) pointer conversion.
    pub null_pointer: bool,
    /// See [`FixedEnumPromotion`].
    pub fixed_enum: FixedEnumPromotion,
    /// The reference binding this sequence performs, if any.
    pub rb: RefBinding,
    /// A list-initialization sequence converting to
    /// `std::initializer_list<X>` ([over.ics.rank]/3.1.1).
    pub std_init_list: bool,
    /// A list-initialization sequence converting to an array
    /// ([over.ics.rank]/3.1.2; clang's `InitializerListContainerType`).
    pub list_array: Option<ListArray>,
    /// The deprecated conversion of a string literal to a pointer to
    /// non-const ([depr.string], C++03 [conv.array]/2; clang's
    /// `DeprecatedStringLiteralToCharPtr`): array-to-pointer, then a
    /// qualification step dropping the `const`.
    pub deprecated_string: bool,
}

/// The array a list-initialization sequence converts to: its element
/// type, the number of elements it initializes (an array of unknown bound
/// gets one per initializer) and whether the bound was unknown.
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct ListArray {
    /// The element type.
    pub elem: QualType,
    /// The number of elements.
    pub len: u64,
    /// The target was an array of unknown bound.
    pub unbounded: bool,
}

impl StandardConversion {
    /// The rank ([over.ics.scs]/3): that of the second conversion.
    pub fn rank(&self) -> ConvRank {
        match self.second {
            SecondStep::Identity => ConvRank::ExactMatch,
            SecondStep::IntegralPromotion
            | SecondStep::FloatingPromotion
            | SecondStep::ComplexPromotion => ConvRank::Promotion,
            SecondStep::ComplexReal => ConvRank::ComplexReal,
            _ => ConvRank::Conversion,
        }
    }

    /// True if no conversion other than an lvalue transformation is made.
    pub fn is_identity(&self) -> bool {
        self.second == SecondStep::Identity && self.third == ThirdStep::Identity
    }

    /// The identity conversion of a value of type `from` (to `to` for a
    /// reference binding: the referenced type), binding as `rb`.
    pub fn identity(from: QualType, to: QualType, rb: RefBinding) -> StandardConversion {
        StandardConversion {
            first: FirstStep::Identity,
            second: SecondStep::Identity,
            third: ThirdStep::Identity,
            from,
            to_types: [from, from, to],
            null_pointer: false,
            fixed_enum: FixedEnumPromotion::None,
            rb,
            std_init_list: false,
            list_array: None,
            deprecated_string: false,
        }
    }
}

/// The class of a canonical member pointer type: `(pointee, class)`.
pub(crate) fn member_pointer_parts(s: &Sema<'_, '_>, q: QualType) -> Option<(QualType, TypeId)> {
    match s.ast.types.canonical_view(q) {
        TypeView::MemberPointer { pointee, class } => Some((pointee, class)),
        _ => None,
    }
}

pub(crate) fn class_decl(s: &Sema<'_, '_>, t: TypeId) -> Option<kiln_ast::DeclId> {
    s.ast.types.as_record(QualType::unqual(t))
}

fn is_nullptr_t(s: &Sema<'_, '_>, q: QualType) -> bool {
    s.ast.types.builtin(q) == Some(BuiltinType::NullPtr)
}

fn is_member_pointer(s: &Sema<'_, '_>, q: QualType) -> bool {
    member_pointer_parts(s, q).is_some()
}

/// clang's `BuildSimilarlyQualifiedPointerType`: a pointer to `to`'s
/// pointee carrying `from`'s pointee qualifiers.
fn similarly_qualified_pointer(
    s: &mut Sema<'_, '_>,
    from_pointee: QualType,
    to: QualType,
) -> QualType {
    let to_pointee = s.ast.types.pointee(to).unwrap_or(QualType::ERROR);
    // An array type is as cv-qualified as its elements
    // ([basic.type.qualifier]/3): `const int (*)[2]` converts to
    // `const void *`, not `void *` ([conv.ptr]/2).
    // The address space of the pointee is kept as well (clang
    // `BuildSimilarlyQualifiedPointerType`): `AS1 int *` converts to `AS1
    // void *`, which the qualification step then checks against the
    // target's space.
    let fq = s.ast.types.effective_quals(from_pointee);
    let fs = s.ast.types.addr_space(from_pointee);
    let ct = s.ast.types.canonical(to_pointee);
    if fq == ct.quals() && fs == s.ast.types.addr_space(ct) {
        return strip_cv(s, to);
    }
    let base = s.ast.types.without_addr_space(ct).without_quals();
    let p = s.ast.types.qualify(base, fq);
    let p = s.ast.types.with_addr_space(p, fs);
    s.ast.types.pointer_to(p)
}

fn integral_promotion_kind(
    s: &Sema<'_, '_>,
    from: QualType,
    to: QualType,
    bit_field: Option<u32>,
) -> Option<FixedEnumPromotion> {
    // The target is a (non-enumeration) integral type.
    let TypeView::Builtin(tb) = s.ast.types.canonical_view(to) else { return None };
    if !tb.is_integral() {
        return None;
    }
    let to_c = s.ast.types.canonical(to).without_quals();
    let same = |q: QualType| s.ast.types.canonical(q).without_quals() == to_c;
    if s.ast.types.as_enum(from).is_some() {
        if is_scoped_enum(s, from) {
            return None;
        }
        let e = enum_data(s, from)?;
        if e.is_fixed() {
            let u = e.int_type?;
            if same(u) {
                return Some(FixedEnumPromotion::ToUnderlying);
            }
            let p = promoted_type(s, u, None)?;
            return same(p).then_some(FixedEnumPromotion::ToPromotedUnderlying);
        }
        let p = e.promotion_type?;
        return same(p).then_some(FixedEnumPromotion::None);
    }
    let p = promoted_type(s, from, bit_field)?;
    same(p).then_some(FixedEnumPromotion::None)
}

fn is_floating_promotion(s: &Sema<'_, '_>, from: QualType, to: QualType) -> bool {
    matches!(
        (s.ast.types.builtin(from), s.ast.types.builtin(to)),
        (Some(BuiltinType::Float), Some(BuiltinType::Double))
            | (Some(BuiltinType::Half), Some(BuiltinType::Float))
    )
}

fn is_floating_conversion(s: &Sema<'_, '_>, from: QualType, to: QualType) -> bool {
    let (Some(f), Some(t)) = (s.ast.types.builtin(from), s.ast.types.builtin(to)) else {
        return false;
    };
    if !f.is_floating() || !t.is_floating() {
        return false;
    }
    // clang: no conversion between `__bf16` and the half types. P1467
    // ([conv.double], [expr.static.cast]/11) converts `__bf16` and
    // `_Float16` (unordered ranks): explicitly, or implicitly with the
    // rank diagnostic of `fp_rank_violation`. `__fp16` keeps clang's rule.
    if (f == BuiltinType::BFloat16 && t == BuiltinType::Half)
        || (t == BuiltinType::BFloat16 && f == BuiltinType::Half)
    {
        return false;
    }
    let (ff, tf) = (float_format(s, f), float_format(s, t));
    !matches!(
        (ff, tf),
        (Some(FloatFormat::PpcDoubleDouble), Some(FloatFormat::IeeeQuad))
            | (Some(FloatFormat::IeeeQuad), Some(FloatFormat::PpcDoubleDouble))
    )
}

/// The standard conversion sequence converting `e` to `to` in `ctx`
/// ([over.ics.scs]), or `None` if there is none. Class types never
/// have one.
pub fn standard_conversion(
    s: &mut Sema<'_, '_>,
    e: ExprId,
    to: QualType,
    ctx: ConvCtx,
) -> Option<StandardConversion> {
    let n = *s.ast.exprs.get(e);
    let bw = bit_field_width(s, e);
    let npc = is_null_pointer_constant(s, e) || super::cxx98_zero_constant(s, e, to);
    let at = s.begin_loc(e);
    let r = standard_conversion_from(s, n.ty(), n.value_category(), npc, bw, to, ctx, at);
    if r.is_some()
        || matches!(
            ctx,
            ConvCtx::Comparison | ConvCtx::Condition | ConvCtx::Cast | ConvCtx::CStyleCast
        )
    {
        return r;
    }
    deprecated_string_conversion(s, e, to)
}

/// The deprecated conversion of string literal `e` (possibly
/// parenthesized) to `to` ([depr.string]; clang
/// `IsStringLiteralToNonConstPointerConversion`): an ordinary literal to
/// a pointer to unqualified plain `char`, a wide one to a pointer to
/// unqualified `wchar_t`. C++ only (a C literal is not `const`).
pub fn deprecated_string_conversion(
    s: &mut Sema<'_, '_>,
    e: ExprId,
    to: QualType,
) -> Option<StandardConversion> {
    use kiln_ast::expr::{ExprKind, StringKind};
    if s.is_c() || !s.ast.types.is_pointer(to) {
        return None;
    }
    let lit = s.ignore_parens(e);
    if s.ast.exprs.get(lit).kind() != ExprKind::StringLiteral
        || !matches!(s.ast.exprs.string_kind(lit), StringKind::Ordinary | StringKind::Wide)
    {
        return None;
    }
    let pointee = s.ast.types.canonical(s.ast.types.pointee(to)?);
    if !pointee.quals().is_empty() {
        return None;
    }
    let from = s.ety(e);
    let cur = array_decayed(s, from);
    let elem = s.ast.types.canonical(s.ast.types.pointee(cur)?).without_quals();
    if elem != pointee.without_quals() {
        return None;
    }
    let mut scs = StandardConversion::identity(from, to, RefBinding::NONE);
    scs.first = FirstStep::ArrayToPointer;
    scs.third = ThirdStep::Qualification;
    scs.to_types = [cur, cur, to];
    scs.deprecated_string = true;
    Some(scs)
}

/// [`standard_conversion`] from an expression described by its type,
/// value category, whether it is a null pointer constant, and the width
/// of the bit-field it designates, beginning at `at` (where a class a
/// derived-to-base pointer or pointer-to-member conversion needs is
/// instantiated, [`Sema::derived_from_at`]).
#[allow(clippy::too_many_arguments, reason = "the expression's properties, one each")]
pub fn standard_conversion_from(
    s: &mut Sema<'_, '_>,
    from: QualType,
    vk: ValueCategory,
    npc: bool,
    bit_field: Option<u32>,
    to: QualType,
    ctx: ConvCtx,
    at: Loc,
) -> Option<StandardConversion> {
    let r = standard_conversion_non_atomic(s, from, vk, npc, bit_field, to, ctx, at);
    if r.is_some() {
        return r;
    }
    // clang's `tryAtomicConversion`: a conversion to `_Atomic(T)` is the
    // conversion to `T`, then `NonAtomicToAtomic` (applied by
    // `apply_standard_conversion` when the sequence ends at `T`).
    let v = s.ast.types.as_atomic(to)?;
    standard_conversion_non_atomic(s, from, vk, npc, bit_field, v, ctx, at)
}

#[allow(clippy::too_many_arguments, reason = "as standard_conversion_from")]
fn standard_conversion_non_atomic(
    s: &mut Sema<'_, '_>,
    from: QualType,
    vk: ValueCategory,
    npc: bool,
    bit_field: Option<u32>,
    to: QualType,
    ctx: ConvCtx,
    at: Loc,
) -> Option<StandardConversion> {
    let types = &s.ast.types;
    if types.as_record(from).is_some() || types.as_record(to).is_some() {
        return None;
    }
    if types.is_reference(to) || types.is_array(to) || types.is_function(to) {
        return None;
    }
    // First step.
    let (first, cur) = if types.is_function(from) {
        if vk != ValueCategory::LValue {
            return None;
        }
        (FirstStep::FunctionToPointer, s.ast.types.pointer_to(from))
    } else if types.is_array(from) {
        (FirstStep::ArrayToPointer, array_decayed(s, from))
    } else if vk.is_glvalue() && !types.is_void(from) {
        // C11 6.3.2.1p2: the value of an `_Atomic(T)` lvalue is a `T`
        // (clang's `DefaultLvalueConversion` adds `AtomicToNonAtomic`).
        let cur = types.as_atomic(from).unwrap_or(from);
        (FirstStep::LValueToRValue, strip_cv(s, cur))
    } else {
        (FirstStep::Identity, from)
    };
    let mut scs = StandardConversion {
        first,
        second: SecondStep::Identity,
        third: ThirdStep::Identity,
        from,
        to_types: [cur, cur, cur],
        null_pointer: false,
        fixed_enum: FixedEnumPromotion::None,
        rb: RefBinding::NONE,
        std_init_list: false,
        list_array: None,
        deprecated_string: false,
    };
    // A bit-field width only matters before the lvalue transformation
    // drops it; it stays attached to the value.
    let bw = bit_field.filter(|_| matches!(first, FirstStep::LValueToRValue | FirstStep::Identity));
    let types = &s.ast.types;
    let (second, conv) = if types.same_unqualified(cur, to) {
        (SecondStep::Identity, cur)
    } else if let Some(fe) = integral_promotion_kind(s, cur, to, bw) {
        scs.fixed_enum = fe;
        (SecondStep::IntegralPromotion, to)
    } else if is_floating_promotion(s, cur, to) {
        (SecondStep::FloatingPromotion, to)
    } else if is_complex_promotion(s, cur, to) {
        (SecondStep::ComplexPromotion, to)
    } else if types.builtin(to) == Some(BuiltinType::Bool)
        && (super::rank::is_arithmetic_or_unscoped_enum(s, cur)
            || types.as_complex(cur).is_some()
            || types.is_pointer(cur)
            || is_member_pointer(s, cur)
            || (is_nullptr_t(s, cur) && ctx.is_direct()))
    {
        (SecondStep::BooleanConversion, to)
    } else if is_integral_or_unscoped_enum(s, cur)
        && (types.is_integral(to) || (s.is_c() && types.as_enum(to).is_some()))
    {
        // C17 6.5.16.1p1: in C an enumeration is an integer type.
        (SecondStep::IntegralConversion, to)
    } else if types.as_complex(cur).is_some() && types.as_complex(to).is_some() {
        (SecondStep::ComplexConversion, to)
    } else if is_complex_real(s, cur, to) {
        (SecondStep::ComplexReal, to)
    } else if is_floating_conversion(s, cur, to) {
        (SecondStep::FloatingConversion, to)
    } else if (types.is_floating(cur)
        && (types.is_integral(to) || (s.is_c() && types.as_enum(to).is_some())))
        || (is_integral_or_unscoped_enum(s, cur) && types.is_floating(to))
    {
        (SecondStep::FloatingIntegral, to)
    } else if let Some(t) = pointer_conversion(s, cur, to, npc, at) {
        scs.null_pointer = npc && !types_pointer_like(s, cur);
        (SecondStep::PointerConversion, t)
    } else if let Some(t) = member_pointer_conversion(s, cur, to, npc, at) {
        scs.null_pointer = npc && !is_member_pointer(s, cur);
        (SecondStep::MemberPointerConversion, t)
    } else if let Some(step) = vector_conversion(s, cur, to) {
        (step, to)
    } else {
        (SecondStep::Identity, cur)
    };
    scs.second = second;
    scs.to_types[1] = conv;
    let third = third_step(s, conv, to, ctx)?;
    if third == ThirdStep::Identity && !s.ast.types.same_unqualified(conv, to) {
        return None;
    }
    scs.third = third;
    scs.to_types[2] = to;
    Some(scs)
}

/// The third step of a standard conversion sequence from `conv` (the type
/// after the second step) to `to`; `None` when there is none.
fn third_step(
    s: &mut Sema<'_, '_>,
    conv: QualType,
    to: QualType,
    ctx: ConvCtx,
) -> Option<ThirdStep> {
    if is_function_pointer_conversion(s, conv, to) {
        return Some(ThirdStep::FunctionPointer);
    }
    match qualification_relation(s, conv, to) {
        QualRelation::Similar { identical: true, .. } => Some(ThirdStep::Identity),
        QualRelation::Similar { convertible: true, .. } => Some(ThirdStep::Qualification),
        // [expr.cast]/4.3: the `const_cast` after the `static_cast`.
        QualRelation::Similar { .. }
            if ctx == ConvCtx::CStyleCast && super::qual::similar_same_levels(s, conv, to) =>
        {
            Some(ThirdStep::Qualification)
        }
        _ if s.ast.types.same_unqualified(conv, to) => Some(ThirdStep::Identity),
        // GNU: a plain function pointer to one whose function type adds
        // `noreturn` (GCC accepts it; kiln warns when applying it,
        // `conv::apply`). Ranked as the [conv.fctptr] conversion, so the
        // identity still wins an overload between the two pointer types.
        // Implicit conversions only: an explicit cast keeps clang's
        // rules (`static_cast` rejects it, a C-style cast reinterprets),
        // and a composite pointer type ([expr.type]/4) stays clang's,
        // the type without `noreturn`.
        _ if !s.is_c()
            && !matches!(ctx, ConvCtx::Comparison | ConvCtx::Cast | ConvCtx::CStyleCast)
            && super::qual::adds_gnu_noreturn(s, conv, to) =>
        {
            Some(ThirdStep::FunctionPointer)
        }
        _ => None,
    }
}

/// clang's `IsComplexPromotion`: `_Complex T` to `_Complex U` where `T`
/// to `U` is a floating-point promotion.
fn is_complex_promotion(s: &Sema<'_, '_>, from: QualType, to: QualType) -> bool {
    match (s.ast.types.as_complex(from), s.ast.types.as_complex(to)) {
        (Some(f), Some(t)) => is_floating_promotion(s, f, t),
        _ => false,
    }
}

/// clang's `ICK_Complex_Real` test: one side complex, the other an
/// arithmetic (or unscoped enumeration) type.
fn is_complex_real(s: &Sema<'_, '_>, from: QualType, to: QualType) -> bool {
    let types = &s.ast.types;
    let arith = |t: QualType| super::rank::is_arithmetic_or_unscoped_enum(s, t);
    (types.as_complex(from).is_some() && arith(to))
        || (types.as_complex(to).is_some() && arith(from))
}

/// clang's `IsVectorConversion`: a splat of an arithmetic value to an ext
/// vector, or a bitcast between compatible or same-size vectors. Between
/// two distinct ext vector types the only conversion is clang 20+'s
/// integer ext vector to a `bool` ext vector of the same lane count
/// (`ICK_Boolean_Conversion`, Conversion rank; the result of a vector
/// comparison initializing a `bool` vector). clang 19 has none.
fn vector_conversion(s: &Sema<'_, '_>, from: QualType, to: QualType) -> Option<SecondStep> {
    let (fv, tv) = (s.vector_parts(from), s.vector_parts(to));
    if fv.is_none() && tv.is_none() {
        return None;
    }
    if s.ast.types.same_unqualified(from, to) {
        return None;
    }
    // `ICK_SVE_Vector_Conversion`: a sizeless SVE vector to or from a
    // vector it is (laxly) compatible with.
    if (s.is_sve_vector(from) || s.is_sve_vector(to))
        && (s.sve_compatible(from, to) || s.sve_lax_compatible(from, to))
    {
        return Some(SecondStep::VectorConversion);
    }
    if let Some(t) = tv
        && t.is_ext()
    {
        if let Some(f) = fv.filter(|f| f.is_ext()) {
            let int_to_bool = s.clang_compat >= 22
                && f.count == t.count
                && t.elem == QualType::BOOL
                && s.ast.types.is_integral(f.elem);
            return int_to_bool.then_some(SecondStep::BooleanConversion);
        }
        if super::rank::is_arithmetic_or_unscoped_enum(s, from) {
            return Some(SecondStep::VectorSplat);
        }
    }
    if fv.is_some()
        && tv.is_some()
        && (s.compatible_vectors(from, to) || s.lax_vector_conversion(from, to))
    {
        return Some(SecondStep::VectorConversion);
    }
    None
}

fn types_pointer_like(s: &Sema<'_, '_>, q: QualType) -> bool {
    s.ast.types.is_pointer(q)
}

/// [conv.ptr]: the type after a pointer conversion of a `from` value
/// (`npc`: a null pointer constant) towards `to`.
fn pointer_conversion(
    s: &mut Sema<'_, '_>,
    from: QualType,
    to: QualType,
    npc: bool,
    at: Loc,
) -> Option<QualType> {
    if is_nullptr_t(s, to) {
        return npc.then_some(to);
    }
    let TypeView::Pointer(to_pointee) = s.ast.types.canonical_view(to) else { return None };
    if npc {
        return Some(to);
    }
    let TypeView::Pointer(from_pointee) = s.ast.types.canonical_view(from) else { return None };
    if s.ast.types.same_unqualified(from_pointee, to_pointee) {
        return None;
    }
    if s.ast.types.is_void(to_pointee) && !s.ast.types.is_function(from_pointee) {
        return Some(similarly_qualified_pointer(s, from_pointee, to));
    }
    // clang `IsDerivedFrom` (in `IsPointerConversion`): the derived class
    // is completed first, instantiating a class template specialization
    // ([temp.inst]/2).
    if s.derived_from_at(from_pointee, to_pointee, at) {
        return Some(similarly_qualified_pointer(s, from_pointee, to));
    }
    None
}

/// [conv.mem]: the type after a pointer-to-member conversion.
fn member_pointer_conversion(
    s: &mut Sema<'_, '_>,
    from: QualType,
    to: QualType,
    npc: bool,
    at: Loc,
) -> Option<QualType> {
    let (_, to_class) = member_pointer_parts(s, to)?;
    if npc {
        return Some(to);
    }
    let (from_pointee, from_class) = member_pointer_parts(s, from)?;
    let (fc, tc) = (QualType::unqual(from_class), QualType::unqual(to_class));
    if s.ast.types.same_unqualified(fc, tc) {
        return None;
    }
    // [conv.mem]/2: the TO class must be derived from the FROM class, so
    // it is the one instantiated (clang `IsMemberPointerConversion`'s
    // `IsDerivedFrom`), at the expression.
    if !s.derived_from_at(tc, fc, at) {
        return None;
    }
    Some(s.ast.types.member_pointer(from_pointee, to_class))
}

/// The result of comparing two conversion sequences ([over.ics.rank]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IcsCompare {
    /// The first is better.
    Better,
    /// Neither is better.
    Indistinguishable,
    /// The first is worse.
    Worse,
}

fn same(s: &Sema<'_, '_>, a: QualType, b: QualType) -> bool {
    s.ast.types.same_type(a, b)
}

/// [over.ics.rank]/3.2.1: a proper subsequence is better (clang's
/// `compareStandardConversionSubsets`; lvalue transformations are
/// excluded).
fn compare_subsets(s: &Sema<'_, '_>, a: &StandardConversion, b: &StandardConversion) -> IcsCompare {
    if a.is_identity() && !b.is_identity() {
        return IcsCompare::Better;
    }
    if b.is_identity() && !a.is_identity() {
        return IcsCompare::Worse;
    }
    let mut result = IcsCompare::Indistinguishable;
    if a.second != b.second {
        if a.second == SecondStep::Identity {
            result = IcsCompare::Better;
        } else if b.second == SecondStep::Identity {
            result = IcsCompare::Worse;
        } else {
            return IcsCompare::Indistinguishable;
        }
    } else if !super::qual::similar(s, a.to_types[1], b.to_types[1]) {
        return IcsCompare::Indistinguishable;
    }
    if a.third == b.third {
        return if same(s, a.to_types[2], b.to_types[2]) {
            result
        } else {
            IcsCompare::Indistinguishable
        };
    }
    if a.third == ThirdStep::Identity {
        return if result == IcsCompare::Worse {
            IcsCompare::Indistinguishable
        } else {
            IcsCompare::Better
        };
    }
    if b.third == ThirdStep::Identity {
        return if result == IcsCompare::Better {
            IcsCompare::Indistinguishable
        } else {
            IcsCompare::Worse
        };
    }
    IcsCompare::Indistinguishable
}

/// [over.ics.rank]/4.1: a conversion of a pointer, pointer to member or
/// `std::nullptr_t` to `bool`.
fn is_pointer_to_bool(s: &Sema<'_, '_>, c: &StandardConversion) -> bool {
    if s.ast.types.builtin(c.to_types[1]) != Some(BuiltinType::Bool) {
        return false;
    }
    let f = c.to_types[0];
    s.ast.types.is_pointer(f)
        || is_member_pointer(s, f)
        || is_nullptr_t(s, f)
        || matches!(c.first, FirstStep::ArrayToPointer | FirstStep::FunctionToPointer)
}

/// A pointer conversion of a pointer to non-void to a pointer to `void`.
fn is_pointer_to_void(s: &Sema<'_, '_>, c: &StandardConversion) -> bool {
    if c.second != SecondStep::PointerConversion || c.null_pointer {
        return false;
    }
    let (Some(fp), Some(tp)) =
        (s.ast.types.pointee(c.to_types[0]), s.ast.types.pointee(c.to_types[1]))
    else {
        return false;
    };
    s.ast.types.is_pointer(c.to_types[0]) && s.ast.types.is_void(tp) && !s.ast.types.is_void(fp)
}

/// True if class type `d` is a proper derived class of class type `b`.
fn derived_q(s: &Sema<'_, '_>, d: QualType, b: QualType) -> bool {
    if s.ast.types.same_unqualified(d, b) {
        return false;
    }
    match (s.ast.types.as_record(d), s.ast.types.as_record(b)) {
        (Some(d), Some(b)) => is_derived_from(s, d, b),
        _ => false,
    }
}

/// [over.ics.rank]/4.4: conversions between pointers to classes and
/// pointers to members ordered by derivation (clang's
/// `CompareDerivedToBaseConversions`).
fn compare_derived_to_base(
    s: &Sema<'_, '_>,
    a: &StandardConversion,
    b: &StandardConversion,
) -> IcsCompare {
    let (f1, t1, f2, t2) = (a.to_types[0], a.to_types[1], b.to_types[0], b.to_types[1]);
    let t = &s.ast.types;
    if a.second == SecondStep::PointerConversion
        && b.second == SecondStep::PointerConversion
        && t.is_pointer(f1)
        && t.is_pointer(t1)
        && t.is_pointer(f2)
        && t.is_pointer(t2)
    {
        let p = |q: QualType| t.canonical(t.pointee(q).unwrap_or(QualType::ERROR)).without_quals();
        let (fp1, tp1, fp2, tp2) = (p(f1), p(t1), p(f2), p(t2));
        if t.as_record(fp1).is_some()
            && t.as_record(tp1).is_some()
            && t.as_record(fp2).is_some()
            && t.as_record(tp2).is_some()
        {
            if fp1 == fp2 && tp1 != tp2 {
                // A -> B is better than A -> C if B derives from C.
                if derived_q(s, tp1, tp2) {
                    return IcsCompare::Better;
                }
                if derived_q(s, tp2, tp1) {
                    return IcsCompare::Worse;
                }
            }
            if tp1 == tp2 && fp1 != fp2 {
                // B -> A is better than C -> A if C derives from B.
                if derived_q(s, fp2, fp1) {
                    return IcsCompare::Better;
                }
                if derived_q(s, fp1, fp2) {
                    return IcsCompare::Worse;
                }
            }
        }
    }
    if a.second == SecondStep::MemberPointerConversion
        && b.second == SecondStep::MemberPointerConversion
        && !a.null_pointer
        && !b.null_pointer
    {
        let c = |q: QualType| {
            member_pointer_parts(s, q)
                .map(|(_, c)| s.ast.types.canonical(QualType::unqual(c)).without_quals())
        };
        if let (Some(fc1), Some(tc1), Some(fc2), Some(tc2)) = (c(f1), c(t1), c(f2), c(t2)) {
            if fc1 == fc2 && tc1 != tc2 {
                // A::* -> B::* is better than A::* -> C::* if C derives
                // from B.
                if derived_q(s, tc1, tc2) {
                    return IcsCompare::Worse;
                }
                if derived_q(s, tc2, tc1) {
                    return IcsCompare::Better;
                }
            }
            if tc1 == tc2 && fc1 != fc2 {
                // B::* -> C::* is better than A::* -> C::* if B derives
                // from A.
                if derived_q(s, fc1, fc2) {
                    return IcsCompare::Better;
                }
                if derived_q(s, fc2, fc1) {
                    return IcsCompare::Worse;
                }
            }
        }
    }
    if a.second == SecondStep::DerivedToBase && b.second == SecondStep::DerivedToBase {
        // [over.ics.rank]/4.4.3-4.4.4, /4.4.7-4.4.8: class conversions and
        // bindings of class expressions to base references.
        let c = |q: QualType| s.ast.types.canonical(q).without_quals();
        let (fc1, tc1, fc2, tc2) = (c(f1), c(t1), c(f2), c(t2));
        if fc1 == fc2 && tc1 != tc2 {
            if derived_q(s, tc1, tc2) {
                return IcsCompare::Better;
            }
            if derived_q(s, tc2, tc1) {
                return IcsCompare::Worse;
            }
        }
        if tc1 == tc2 && fc1 != fc2 {
            if derived_q(s, fc2, fc1) {
                return IcsCompare::Better;
            }
            if derived_q(s, fc1, fc2) {
                return IcsCompare::Worse;
            }
        }
    }
    IcsCompare::Indistinguishable
}

fn float_builtin(s: &Sema<'_, '_>, q: QualType) -> Option<BuiltinType> {
    s.ast.types.builtin(q).filter(|b| b.is_floating())
}

fn same_fp_rank(s: &Sema<'_, '_>, x: BuiltinType, y: BuiltinType) -> bool {
    match (float_format(s, x), float_format(s, y)) {
        (Some(p), Some(q)) => format_subset(p, q) && format_subset(q, p),
        _ => false,
    }
}

/// True if `scs`'s second conversion is a floating-point conversion that
/// breaks P1467's rank rule (`fp_rank_violation`).
pub(crate) fn fp_rank_violating(s: &Sema<'_, '_>, scs: &StandardConversion) -> bool {
    scs.second == SecondStep::FloatingConversion
        && matches!(
            (float_builtin(s, scs.to_types[0]), float_builtin(s, scs.to_types[1])),
            (Some(f), Some(t)) if super::rank::fp_rank_violation(s, f, t).is_some()
        )
}

/// [over.ics.rank]/4.3: a conversion between `fp1` and `fp2` beats one
/// between `fp1` and `t3` when `fp2` has the rank of `fp1` and `t3` is
/// not a floating-point type, has another rank, or a lesser subrank
/// than `fp2`.
fn fp_better(s: &Sema<'_, '_>, fp1: BuiltinType, fp2: QualType, t3: QualType) -> bool {
    let Some(fp2) = float_builtin(s, fp2) else { return false };
    if !same_fp_rank(s, fp1, fp2) {
        return false;
    }
    match float_builtin(s, t3) {
        None => s.ast.types.is_arithmetic(t3) || is_unscoped_enum(s, t3),
        Some(t3) => !same_fp_rank(s, t3, fp1) || float_order(s, fp2, t3) == FloatOrder::Greater,
    }
}

/// [over.ics.rank]/4.3 (C++23, extended floating-point types), in both
/// directions: from one floating-point type, or to one.
fn compare_fp(s: &Sema<'_, '_>, a: &StandardConversion, b: &StandardConversion) -> IcsCompare {
    if a.second == SecondStep::Identity || b.second == SecondStep::Identity {
        return IcsCompare::Indistinguishable;
    }
    let c = |q: QualType| s.ast.types.canonical(q).without_quals();
    let (f1, t1, f2, t2) = (a.to_types[0], a.to_types[1], b.to_types[0], b.to_types[1]);
    if c(f1) == c(f2)
        && c(t1) != c(t2)
        && let Some(fp1) = float_builtin(s, f1)
    {
        if fp_better(s, fp1, t1, t2) {
            return IcsCompare::Better;
        }
        if fp_better(s, fp1, t2, t1) {
            return IcsCompare::Worse;
        }
    }
    if c(t1) == c(t2)
        && c(f1) != c(f2)
        && let Some(fp1) = float_builtin(s, t1)
    {
        if fp_better(s, fp1, f1, f2) {
            return IcsCompare::Better;
        }
        if fp_better(s, fp1, f2, f1) {
            return IcsCompare::Worse;
        }
    }
    IcsCompare::Indistinguishable
}

/// [over.ics.rank]/3.2.3-3.2.4 (clang `isBetterReferenceBindingKind`):
/// neither binds the implicit object parameter of a member function
/// without a ref-qualifier, and `a` binds an rvalue reference to an
/// rvalue where `b` binds an lvalue reference, or `a` binds an lvalue
/// reference to a function lvalue where `b` binds an rvalue reference.
fn better_binding_kind(a: RefBinding, b: RefBinding) -> bool {
    if a.contains(RefBinding::OBJECT_NO_REF_QUAL) || b.contains(RefBinding::OBJECT_NO_REF_QUAL) {
        return false;
    }
    let (al, bl) = (a.contains(RefBinding::LVALUE_REF), b.contains(RefBinding::LVALUE_REF));
    (!al && a.contains(RefBinding::BINDS_RVALUE) && bl)
        || (al
            && a.contains(RefBinding::BINDS_FUNCTION_LVALUE)
            && !bl
            && b.contains(RefBinding::BINDS_FUNCTION_LVALUE))
}

/// True if canonical `a` and `b` are the same type but for their
/// cv-qualifiers, an array's element qualifiers included.
fn same_but_cv(s: &Sema<'_, '_>, a: QualType, b: QualType) -> bool {
    let t = &s.ast.types;
    let (mut a, mut b) = (a, b);
    for _ in 0..4096 {
        match (t.view(a.ty()), t.view(b.ty())) {
            (TypeView::ConstantArray(x), TypeView::ConstantArray(y)) if x.size == y.size => {
                (a, b) = (t.canonical(x.elem), t.canonical(y.elem));
            }
            (TypeView::IncompleteArray(x), TypeView::IncompleteArray(y)) => {
                (a, b) = (t.canonical(x), t.canonical(y));
            }
            _ => break,
        }
    }
    a.without_quals() == b.without_quals()
}

/// Records a read when competing sequences can distinguish an enum's
/// arithmetic promotion from another conversion. A lone conversion to
/// an already chosen arithmetic target does not use this ordering.
pub(crate) fn note_enum_rank_reads(
    s: &mut Sema<'_, '_>,
    a: &StandardConversion,
    b: &StandardConversion,
) {
    let (at, bt) = (a.to_types[1], b.to_types[1]);
    let types = &s.ast.types;
    if is_unscoped_enum(s, a.from)
        && types.same_unqualified(a.from, b.from)
        && !types.same_unqualified(at, bt)
        && (types.is_integral(at) || types.is_integral(bt))
        && types.is_arithmetic(at)
        && types.is_arithmetic(bt)
    {
        s.note_enum_fact_read(a.from);
    }
}

/// Compares two standard conversion sequences ([over.ics.rank]/3.2,
/// /4), in clang's `CompareStandardConversionSequences` order.
pub fn compare_standard_conversions(
    s: &Sema<'_, '_>,
    a: &StandardConversion,
    b: &StandardConversion,
) -> IcsCompare {
    // P1467 [conv.double]/1: a floating-point conversion to an extended
    // type of lesser or unordered rank (or from one, to a type of lesser
    // or unordered rank) is not a standard conversion; kiln, like GCC,
    // accepts it with a warning and ranks it below every other standard
    // conversion sequence (spec/sema-conv.md §6).
    match (fp_rank_violating(s, a), fp_rank_violating(s, b)) {
        (false, true) => return IcsCompare::Better,
        (true, false) => return IcsCompare::Worse,
        _ => {}
    }
    // /3.2.1.
    let sub = compare_subsets(s, a, b);
    if sub != IcsCompare::Indistinguishable {
        return sub;
    }
    // /3.2.2.
    match a.rank().cmp(&b.rank()) {
        std::cmp::Ordering::Less => return IcsCompare::Better,
        std::cmp::Ordering::Greater => return IcsCompare::Worse,
        std::cmp::Ordering::Equal => {}
    }
    // /4.1: a conversion not converting a pointer to bool is better.
    match (is_pointer_to_bool(s, a), is_pointer_to_bool(s, b)) {
        (false, true) => return IcsCompare::Better,
        (true, false) => return IcsCompare::Worse,
        _ => {}
    }
    // /4.2: promotion of a fixed-underlying enum to its underlying type.
    match (a.fixed_enum, b.fixed_enum) {
        (FixedEnumPromotion::ToUnderlying, FixedEnumPromotion::ToPromotedUnderlying) => {
            return IcsCompare::Better;
        }
        (FixedEnumPromotion::ToPromotedUnderlying, FixedEnumPromotion::ToUnderlying) => {
            return IcsCompare::Worse;
        }
        _ => {}
    }
    // /4.4.1-2: conversions to void* are worse than other pointer
    // conversions; then derived-to-base orderings.
    let (v1, v2) = (is_pointer_to_void(s, a), is_pointer_to_void(s, b));
    if v1 != v2 {
        return if v2 { IcsCompare::Better } else { IcsCompare::Worse };
    }
    if v1 {
        // Both to void*: B* -> void* is better than A* -> void* if B
        // derives from A.
        let p = |q: QualType| {
            let t = &s.ast.types;
            t.canonical(t.pointee(q).unwrap_or(QualType::ERROR)).without_quals()
        };
        let (fp1, fp2) = (p(a.to_types[0]), p(b.to_types[0]));
        if fp1 != fp2 {
            if derived_q(s, fp1, fp2) {
                return IcsCompare::Better;
            }
            if derived_q(s, fp2, fp1) {
                return IcsCompare::Worse;
            }
        }
    } else {
        let d = compare_derived_to_base(s, a, b);
        if d != IcsCompare::Indistinguishable {
            return d;
        }
    }
    // /3.2.5: qualification conversions differing only in qualifiers.
    if a.first == b.first
        && a.second == b.second
        && a.third == ThirdStep::Qualification
        && b.third == ThirdStep::Qualification
    {
        let c = |q: QualType| s.ast.types.canonical(q).without_quals();
        let (t1, t2) = (c(a.to_types[2]), c(b.to_types[2]));
        if t1 != t2 && super::qual::similar(s, t1, t2) {
            let (x, y) = (
                super::qual::is_qualification_convertible(s, t1, t2),
                super::qual::is_qualification_convertible(s, t2, t1),
            );
            if x && !y {
                return IcsCompare::Better;
            }
            if y && !x {
                return IcsCompare::Worse;
            }
        }
    }
    // /3.2.3, /3.2.4: the kinds of two reference bindings.
    if a.rb.contains(RefBinding::IS_REF) && b.rb.contains(RefBinding::IS_REF) {
        if better_binding_kind(a.rb, b.rb) {
            return IcsCompare::Better;
        }
        if better_binding_kind(b.rb, a.rb) {
            return IcsCompare::Worse;
        }
        // /3.2.6: the same type but for top-level cv-qualifiers; the
        // less qualified referent is better. An array is qualified as
        // its elements are ([basic.type.qualifier]/3; clang
        // `getUnqualifiedArrayType`).
        let t = &s.ast.types;
        let (t1, t2) = (t.canonical(a.to_types[2]), t.canonical(b.to_types[2]));
        if same_but_cv(s, t1, t2) && t.effective_quals(t1) != t.effective_quals(t2) {
            let (q1, q2) = (t.effective_quals(t1), t.effective_quals(t2));
            if q2.contains(q1) && q1 != q2 {
                return IcsCompare::Better;
            }
            if q1.contains(q2) && q1 != q2 {
                return IcsCompare::Worse;
            }
        }
    }
    // /4.3: floating-point conversions of equal rank.
    let f = compare_fp(s, a, b);
    if f != IcsCompare::Indistinguishable {
        return f;
    }
    IcsCompare::Indistinguishable
}
