//! Type constructors: hash-consing plus the canonical-type rules of
//! spec/types.md §5 and §7. Every constructor returns the existing node
//! for an equal key, so `TypeId` equality is structural equality and
//! canonical equality is type identity.

use super::context::{
    AUX_PROFILE, TYPEOF_TYPE, TYPEOF_UNQUAL, TypeContext, TypeOfOperand, TypeView,
};
use super::func::{ExcSpec, FuncInfo, FuncProto, NoexceptValue};
use super::kinds::{
    AddrSpace, AutoKeyword, BuiltinType, Quals, RefQual, TagKeyword, TypeAttrKind, TypeFlags,
    TypeKind, UnaryTransformKind, VectorKind,
};
use super::names::TemplateName;
use super::node::{ConstArray, ExcKey, Key};
use crate::ids::{
    ArgListId, DeclId, ExprId, NnsId, ProfileId, QualType, RawId, TemplateNameId, TypeId,
};
use kiln_source::symbol::Symbol;

/// clang's `toSemanticDependence`: an instantiation-dependent expression
/// inside a type makes the type dependent.
fn sem(f: TypeFlags) -> TypeFlags {
    let f = f.without(TypeFlags::SUGAR);
    if f.intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
        f | TypeFlags::DEPENDENT_INSTANTIATION
    } else {
        f
    }
}

#[inline]
fn raw(q: QualType) -> u32 {
    q.to_raw()
}

#[inline]
fn raw_opt(q: Option<QualType>) -> u32 {
    q.map_or(0, QualType::to_raw)
}

impl TypeContext {
    fn uq(t: impl Into<QualType>) -> QualType {
        t.into()
    }

    /// `canonical(q)` if it differs from `q`, for canonical closures.
    fn canon_if(&self, q: QualType) -> Option<QualType> {
        let c = self.canonical(q);
        (c != q).then_some(c)
    }

    /// A node with one `QualType` operand stored inline whose canonical
    /// form is the same kind over the canonical operand.
    fn derived1(&mut self, kind: TypeKind, aux: u16, op: QualType, extra: TypeFlags) -> TypeId {
        let flags = self.qflags(op) | extra;
        self.intern_with(Key::inline(kind, aux, raw(op)), flags, |ctx| {
            let c = ctx.canon_if(op)?;
            Some(Self::uq(ctx.derived1(kind, aux, c, extra)))
        })
    }

    // ----- qualifiers ---------------------------------------------------

    /// Adds `cv` to `q` (§2.1): ignored on function and reference types,
    /// pushed into the element type of arrays (through `QualifiedArray`
    /// when `q` is array sugar).
    pub fn qualify(&mut self, q: QualType, cv: Quals) -> QualType {
        if cv.is_empty() {
            return q;
        }
        let k = self.canonical_kind(q);
        if k == TypeKind::Function || k.is_reference() {
            q
        } else if k.is_array() {
            Self::uq(self.qualify_array(q, cv | q.quals()))
        } else {
            QualType::new(q.ty(), q.quals_bits() | cv.bits())
        }
    }

    fn qualify_array(&mut self, q: QualType, cv: Quals) -> TypeId {
        match self.view(q.ty()) {
            TypeView::ConstantArray(a) => {
                let e = self.qualify(a.elem, cv);
                self.constant_array(e, a.size, a.size_expr).ty()
            }
            TypeView::IncompleteArray(e) => {
                let e = self.qualify(e, cv);
                self.incomplete_array(e).ty()
            }
            TypeView::VariableArray { elem, size } => {
                let e = self.qualify(elem, cv);
                self.variable_array(e, size).ty()
            }
            TypeView::DependentSizedArray { elem, size } => {
                let e = self.qualify(elem, cv);
                self.dsa_rebuild(q.ty(), e, size)
            }
            TypeView::QualifiedArray { quals, base } => self.qualified_array(base, quals | cv),
            _ => self.qualified_array(q.ty(), cv),
        }
    }

    fn dsa_rebuild(
        &mut self,
        t: TypeId,
        elem: QualType,
        size: super::context::ExprOperand,
    ) -> TypeId {
        use super::context::ExprOperand;
        match size {
            ExprOperand::Profile(p) => self.dsa_canonical(elem, p),
            ExprOperand::Expr(e) => match self.canonical_view(Self::uq(t)) {
                TypeView::DependentSizedArray { size: ExprOperand::Profile(p), .. } => {
                    self.dependent_sized_array(elem, e, p).ty()
                }
                _ => self.exhaust(),
            },
        }
    }

    fn qualified_array(&mut self, base: TypeId, cv: Quals) -> TypeId {
        let flags = self.qflags(Self::uq(base));
        self.intern_with(
            Key::inline(TypeKind::QualifiedArray, u16::from(cv.bits()), base.index()),
            flags,
            |ctx| {
                let c = ctx.canonical(Self::uq(base));
                Some(Self::uq(ctx.qualify_array(c, cv)))
            },
        )
    }

    /// `q` without its top-level qualifiers, including those an array
    /// type carries on its element type (§2.1).
    pub fn unqualified(&mut self, q: QualType) -> QualType {
        let mut q = q.without_quals();
        if self.effective_quals(q).is_empty() {
            return q;
        }
        if !self.canonical_kind(q).is_array() {
            // Qualifiers buried in sugar (a substituted `const int`, a
            // `const`-qualified typedef): peel sugar until they surface.
            loop {
                let d = self.desugar_once(q);
                if d == q {
                    let c = self.canonical(q);
                    return c.without_quals();
                }
                q = d.without_quals();
                if self.effective_quals(q).is_empty() {
                    return q;
                }
            }
        }
        let t = match self.view(q.ty()) {
            TypeView::ConstantArray(a) => {
                let e = self.unqualified(a.elem);
                self.constant_array(e, a.size, a.size_expr).ty()
            }
            TypeView::IncompleteArray(e) => {
                let e = self.unqualified(e);
                self.incomplete_array(e).ty()
            }
            TypeView::VariableArray { elem, size } => {
                let e = self.unqualified(elem);
                self.variable_array(e, size).ty()
            }
            TypeView::DependentSizedArray { elem, size } => {
                let e = self.unqualified(elem);
                self.dsa_rebuild(q.ty(), e, size)
            }
            TypeView::QualifiedArray { base, .. } => return self.unqualified(Self::uq(base)),
            _ => {
                let c = self.canonical(q);
                return self.unqualified(c);
            }
        };
        Self::uq(t)
    }

    /// `q` with every top-level qualifier removed for C23/GNU
    /// `typeof_unqual` (C23 6.7.3.6): cv, `restrict`, address spaces
    /// (`ExtQual`), and `_Atomic` (`Atomic`). On an array type, cv,
    /// `restrict`, and address spaces are stripped from the element type
    /// recursively (`_Atomic` on an array element is kept, matching clang
    /// 19/22's `getUnqualifiedArrayType` + `getAtomicUnqualifiedType`).
    /// Expects a canonical, non-dependent `c`.
    pub fn typeof_unqual_strip(&mut self, mut c: QualType) -> QualType {
        loop {
            c = c.without_quals();
            match self.view(c.ty()) {
                TypeView::ExtQual { base, .. } => c = self.canonical(base),
                TypeView::Atomic(inner) => c = self.canonical(inner),
                _ => break,
            }
        }
        if !self.kind(c.ty()).is_array() {
            return c;
        }
        self.strip_array_quals(c)
    }

    fn strip_array_quals(&mut self, c: QualType) -> QualType {
        let mut cur = c.without_quals();
        while let TypeView::ExtQual { base, .. } = self.view(cur.ty()) {
            cur = self.canonical(base).without_quals();
        }
        match self.view(cur.ty()) {
            TypeView::ConstantArray(a) => {
                let e = self.strip_array_quals(self.canonical(a.elem));
                if e == a.elem { cur } else { self.constant_array(e, a.size, a.size_expr) }
            }
            TypeView::IncompleteArray(e) => {
                let ue = self.strip_array_quals(self.canonical(e));
                if ue == e { cur } else { self.incomplete_array(ue) }
            }
            TypeView::VariableArray { elem, size } => {
                let ue = self.strip_array_quals(self.canonical(elem));
                if ue == elem { cur } else { self.variable_array(ue, size) }
            }
            TypeView::DependentSizedArray { elem, size } => {
                let ue = self.strip_array_quals(self.canonical(elem));
                if ue == elem { cur } else { Self::uq(self.dsa_rebuild(cur.ty(), ue, size)) }
            }
            _ => cur,
        }
    }

    // ----- pointers and references ------------------------------------

    /// `T*`.
    pub fn pointer_to(&mut self, pointee: QualType) -> QualType {
        let t: TypeId = { self.derived1(TypeKind::Pointer, 0, pointee, TypeFlags::NONE) };
        t.into()
    }

    /// `T&`, with reference collapsing ([dcl.ref]/6).
    pub fn lvalue_ref_to(&mut self, t: QualType) -> QualType {
        let t: TypeId = {
            match self.ref_node(t) {
                Some((TypeKind::LValueRef, _)) => t.without_quals().ty(),
                Some((_, p)) => self.derived1(TypeKind::LValueRef, 0, p, TypeFlags::NONE),
                None => self.derived1(TypeKind::LValueRef, 0, t, TypeFlags::NONE),
            }
        };
        t.into()
    }

    /// `T&&`, with reference collapsing ([dcl.ref]/6).
    pub fn rvalue_ref_to(&mut self, t: QualType) -> QualType {
        let t: TypeId = {
            match self.ref_node(t) {
                Some(_) => t.ty(),
                None => self.derived1(TypeKind::RValueRef, 0, t, TypeFlags::NONE),
            }
        };
        t.into()
    }

    /// The already-interned `T&` (`rvalue == false`) or `T&&` node over
    /// exactly `t`, if any: a read-only lookup for printers that hold
    /// only `&TypeContext` (the type of an explicit cast to a reference,
    /// WP-145). `None` when no such node was created.
    pub(crate) fn find_reference_to(&self, t: QualType, rvalue: bool) -> Option<QualType> {
        let kind = if rvalue { TypeKind::RValueRef } else { TypeKind::LValueRef };
        self.lookup(&Key::inline(kind, 0, raw(t))).ok().map(QualType::from)
    }

    /// If `t` is a reference type: the kind of the reference and its
    /// referenced type (through sugar).
    fn ref_node(&self, t: QualType) -> Option<(TypeKind, QualType)> {
        if !self.canonical_kind(t).is_reference() {
            return None;
        }
        let mut q = t;
        loop {
            match self.view(q.ty()) {
                TypeView::LValueRef(p) => return Some((TypeKind::LValueRef, p)),
                TypeView::RValueRef(p) => return Some((TypeKind::RValueRef, p)),
                _ => {
                    let n = self.desugar_once(q);
                    if n == q {
                        q = self.canonical(q);
                    } else {
                        q = n;
                    }
                }
            }
        }
    }

    /// `T C::*`.
    pub fn member_pointer(&mut self, pointee: QualType, class: TypeId) -> QualType {
        let t: TypeId = {
            let flags = self.qflags(pointee) | self.flags(class).without(TypeFlags::SUGAR);
            let key = Key::pair(TypeKind::MemberPointer, 0, raw(pointee), class.index());
            self.intern_with(key, flags, |ctx| {
                let cp = ctx.canonical(pointee);
                let cc = ctx.canonical(Self::uq(class)).ty();
                (cp != pointee || cc != class).then(|| Self::uq(ctx.member_pointer(cp, cc)))
            })
        };
        t.into()
    }

    // ----- arrays --------------------------------------------------------

    /// `T[N]`; `size_expr` is the bound as written (sugar; spec/types.md
    /// §7.2 "Written bounds", WP-3015). A bound recorded as
    /// instantiation-dependent ([`Self::note_inst_bound`]; clang
    /// `getConstantArrayType` keeps only those, WP-2720) makes the node
    /// instantiation-dependent, so substitution checks the bound
    /// ([temp.deduct.general]/7), and carries an unexpanded pack when the
    /// bound does ([`Self::note_pack_bound`]); any other adds no flag.
    /// The canonical type has no expression: two spellings of one value
    /// are one type, as in clang (spec/types.md §7.2).
    pub fn constant_array(
        &mut self,
        elem: QualType,
        size: u64,
        size_expr: Option<ExprId>,
    ) -> QualType {
        let t: TypeId = {
            let mut flags = self.qflags(elem);
            if let Some(e) = size_expr
                && self.inst_bounds.contains(&e)
            {
                flags |= TypeFlags::INSTANTIATION_DEPENDENT;
                if self.pack_bounds.contains(&e) {
                    flags |= TypeFlags::UNEXPANDED_PACK;
                }
            }
            let a = ConstArray { elem, size, size_expr };
            self.intern_with(Key::Array(a), flags, |ctx| {
                let ce = ctx.canonical(elem);
                (ce != elem || size_expr.is_some())
                    .then(|| Self::uq(ctx.constant_array(ce, size, None)))
            })
        };
        t.into()
    }

    /// `T[]`.
    pub fn incomplete_array(&mut self, elem: QualType) -> QualType {
        let t: TypeId = { self.derived1(TypeKind::IncompleteArray, 0, elem, TypeFlags::NONE) };
        t.into()
    }

    /// `T[n]` with a runtime bound (a VLA, GNU extension): a `D/O` node,
    /// never interned, except `T[*]` (the shared bound
    /// [`TypeContext::vla_star_bound`]), so that two `[*]` parameter types
    /// in function types are the same type (C17 6.7.6.3p15).
    pub fn variable_array(&mut self, elem: QualType, size: ExprId) -> QualType {
        let t: TypeId = {
            let flags = self.qflags(elem) | TypeFlags::VARIABLY_MODIFIED;
            let key = Key::pair(TypeKind::VariableArray, 0, raw(elem), size.raw());
            if self.vla_star_bound == Some(size) {
                let t = self.intern_with(key, flags, |ctx| {
                    let ce = ctx.canon_if(elem)?;
                    Some(Self::uq(ctx.variable_array(ce, size)))
                });
                return t.into();
            }
            let canon = self.canon_if(elem).map(|ce| Self::uq(self.variable_array(ce, size)));
            self.create(&key, flags, canon, None)
        };
        t.into()
    }

    /// `T[expr]` with a value-dependent bound whose profile is `size`.
    pub fn dependent_sized_array(
        &mut self,
        elem: QualType,
        expr: ExprId,
        size: ProfileId,
    ) -> QualType {
        let t: TypeId = {
            let flags = self.qflags(elem)
                | sem(self.profile_flags(size))
                | TypeFlags::DEPENDENT_INSTANTIATION;
            let key = Key::pair(TypeKind::DependentSizedArray, 0, raw(elem), expr.raw());
            self.intern_with(key, flags, |ctx| {
                let ce = ctx.canonical(elem);
                let c = Self::uq(ctx.dsa_canonical(ce, size));
                ctx.note_expr_origin(c.ty(), expr);
                Some(c)
            })
        };
        t.into()
    }

    fn dsa_canonical(&mut self, elem: QualType, size: ProfileId) -> TypeId {
        let flags =
            self.qflags(elem) | sem(self.profile_flags(size)) | TypeFlags::DEPENDENT_INSTANTIATION;
        let key = Key::pair(TypeKind::DependentSizedArray, AUX_PROFILE, raw(elem), size.raw());
        self.intern_with(key, flags, |ctx| {
            let ce = ctx.canon_if(elem)?;
            Some(Self::uq(ctx.dsa_canonical(ce, size)))
        })
    }

    // ----- other builtin-like compounds ------------------------------------

    /// `_BitInt(N)` / `unsigned _BitInt(N)`.
    pub fn bit_int(&mut self, signed: bool, width: u32) -> QualType {
        self.bit_int_written(signed, width, None)
    }

    /// `_BitInt(N)` / `unsigned _BitInt(N)` keeping the written width
    /// expression `width_expr` as sugar (canonicalized to `width_expr: None`;
    /// spec/types.md §8.4, WP-3784).
    pub fn bit_int_written(
        &mut self,
        signed: bool,
        width: u32,
        width_expr: Option<ExprId>,
    ) -> QualType {
        let t: TypeId = {
            let key = Key::pair(
                TypeKind::BitInt,
                u16::from(signed),
                width,
                width_expr.map_or(0, ExprId::raw),
            );
            self.intern_with(key, TypeFlags::NONE, |ctx| {
                width_expr?;
                Some(ctx.bit_int(signed, width))
            })
        };
        t.into()
    }

    /// `_BitInt(expr)` with a value-dependent width whose profile is
    /// `width`: keeps `expr` as written sugar, canonicalized by `width`
    /// (spec/types.md §5.2, §7.2).
    pub fn dependent_bit_int(&mut self, signed: bool, expr: ExprId, width: ProfileId) -> QualType {
        let t: TypeId = {
            let flags = sem(self.profile_flags(width)) | TypeFlags::DEPENDENT_INSTANTIATION;
            let key = Key::inline(TypeKind::DependentBitInt, u16::from(signed), expr.raw());
            self.intern_with(key, flags, |ctx| {
                let c = Self::uq(ctx.dependent_bit_int_canonical(signed, width));
                ctx.note_expr_origin(c.ty(), expr);
                Some(c)
            })
        };
        t.into()
    }

    fn dependent_bit_int_canonical(&mut self, signed: bool, width: ProfileId) -> TypeId {
        let flags = sem(self.profile_flags(width)) | TypeFlags::DEPENDENT_INSTANTIATION;
        let key =
            Key::inline(TypeKind::DependentBitInt, u16::from(signed) | AUX_PROFILE, width.raw());
        self.intern_with(key, flags, |_| None)
    }

    /// `_Complex T`. A half-precision `T` (`_Float16`, `__bf16`) also
    /// interns `_Complex float`, the type codegen promotes its arithmetic
    /// to (`find_complex`).
    pub fn complex(&mut self, elem: QualType) -> QualType {
        if matches!(
            self.builtin(self.canonical(elem)),
            Some(BuiltinType::Float16 | BuiltinType::BFloat16)
        ) {
            self.complex(QualType::FLOAT);
        }
        let t: TypeId = { self.derived1(TypeKind::Complex, 0, elem, TypeFlags::NONE) };
        t.into()
    }

    /// The already-interned `_Complex T` over exactly `elem`, if any: a
    /// read-only lookup for codegen, which promotes `_Complex __bf16`
    /// arithmetic to `_Complex float` (`complex` interns it).
    pub fn find_complex(&self, elem: QualType) -> Option<QualType> {
        self.lookup(&Key::inline(TypeKind::Complex, 0, raw(elem))).ok().map(QualType::from)
    }

    /// The already-interned `T*` over exactly `pointee`, if any: a
    /// read-only lookup like [`Self::find_complex`].
    pub fn find_pointer_to(&self, pointee: QualType) -> Option<QualType> {
        self.lookup(&Key::inline(TypeKind::Pointer, 0, raw(pointee))).ok().map(QualType::from)
    }

    /// The canonical type of `q` without its top-level qualifiers, those of
    /// an array's elements included ([`Self::unqualified`]), if it is
    /// interned already: a read-only lookup like [`Self::find_complex`].
    pub fn find_unqualified(&self, q: QualType) -> Option<QualType> {
        let c = self.canonical(q).without_quals();
        let key = match self.view(c.ty()) {
            TypeView::ConstantArray(a) => {
                let elem = self.find_unqualified(a.elem)?;
                Key::Array(ConstArray { elem, size: a.size, size_expr: None })
            }
            TypeView::IncompleteArray(e) => {
                Key::inline(TypeKind::IncompleteArray, 0, raw(self.find_unqualified(e)?))
            }
            _ => return Some(c),
        };
        self.lookup(&key).ok().map(QualType::from)
    }

    /// The canonical function type `q` without `noexcept`, and without the
    /// qualifiers of its object parameter (`const`, `volatile`, `&`, `&&`)
    /// too if `unqualified`, if it is interned already: a read-only lookup
    /// like [`Self::find_complex`]. `None` for any other type.
    pub fn find_potentially_throwing(&self, q: QualType, unqualified: bool) -> Option<QualType> {
        let TypeView::Function(p) = self.view(self.canonical(q).ty()) else { return None };
        let mut info = p.info();
        if unqualified {
            info = info.with_this_quals(Quals::NONE).with_ref_qual(RefQual::None);
        }
        let exc = Self::exc_key(ExcSpec::None, &[])?;
        let key = Key::Func { ret: p.ret(), params: self.params(&p), info, exc };
        self.lookup(&key).ok().map(QualType::from)
    }

    /// `_Atomic(T)`.
    pub fn atomic(&mut self, value: QualType) -> QualType {
        let t: TypeId = { self.derived1(TypeKind::Atomic, 0, value, TypeFlags::NONE) };
        t.into()
    }

    /// A vector of `count` elements.
    pub fn vector(&mut self, elem: QualType, count: u32, kind: VectorKind) -> QualType {
        self.vector_written(elem, count, kind, None)
    }

    /// A vector of `count` elements keeping the written size/count attribute
    /// argument `size_expr` as sugar (canonicalized to `size_expr: None`;
    /// spec/types.md §8.4, WP-3784).
    pub fn vector_written(
        &mut self,
        elem: QualType,
        count: u32,
        kind: VectorKind,
        size_expr: Option<ExprId>,
    ) -> QualType {
        let t: TypeId = {
            let key = Key::triple(
                TypeKind::Vector,
                kind as u16,
                raw(elem),
                count,
                size_expr.map_or(0, ExprId::raw),
            );
            self.intern_with(key, self.qflags(elem), |ctx| {
                let ce = ctx.canon_if(elem);
                if ce.is_none() && size_expr.is_none() {
                    return None;
                }
                Some(ctx.vector(ce.unwrap_or(elem), count, kind))
            })
        };
        t.into()
    }

    /// A vector whose element count is the value-dependent `expr`.
    pub fn dependent_vector(
        &mut self,
        elem: QualType,
        expr: ExprId,
        size: ProfileId,
        kind: VectorKind,
    ) -> QualType {
        let t: TypeId = {
            let flags = self.qflags(elem)
                | sem(self.profile_flags(size))
                | TypeFlags::DEPENDENT_INSTANTIATION;
            let key = Key::pair(TypeKind::DependentVector, kind as u16, raw(elem), expr.raw());
            self.intern_with(key, flags, |ctx| {
                let ce = ctx.canonical(elem);
                let c = Self::uq(ctx.dependent_vector_canonical(ce, size, kind));
                // The mangled `Dv <expression> _` spells the creating
                // spelling's size expression, as a dependent array bound.
                ctx.note_expr_origin(c.ty(), expr);
                Some(c)
            })
        };
        t.into()
    }

    fn dependent_vector_canonical(
        &mut self,
        elem: QualType,
        size: ProfileId,
        kind: VectorKind,
    ) -> TypeId {
        let flags =
            self.qflags(elem) | sem(self.profile_flags(size)) | TypeFlags::DEPENDENT_INSTANTIATION;
        let key =
            Key::pair(TypeKind::DependentVector, kind as u16 | AUX_PROFILE, raw(elem), size.raw());
        self.intern_with(key, flags, |ctx| {
            let ce = ctx.canon_if(elem)?;
            Some(Self::uq(ctx.dependent_vector_canonical(ce, size, kind)))
        })
    }

    /// `pointee __attribute__((address_space(expr)))` of a value-dependent
    /// `expr` whose profile is `space` (clang
    /// `getDependentAddressSpaceType`). The canonical node is keyed by
    /// the profile over the canonical pointee, which keeps its
    /// cv-qualifiers (clang: `const T` as the pointee and `const` outside
    /// the node are distinct types); the creating spelling's expression is
    /// kept for the mangled `U2ASI <expression> E`.
    pub fn dependent_addr_space(
        &mut self,
        pointee: QualType,
        expr: ExprId,
        space: ProfileId,
    ) -> QualType {
        let t: TypeId = {
            let flags = self.qflags(pointee)
                | sem(self.profile_flags(space))
                | TypeFlags::DEPENDENT_INSTANTIATION;
            let key = Key::pair(TypeKind::DependentAddrSpace, 0, raw(pointee), expr.raw());
            self.intern_with(key, flags, |ctx| {
                let cp = ctx.canonical(pointee);
                let c = Self::uq(ctx.dependent_addr_space_canonical(cp, space));
                ctx.note_expr_origin(c.ty(), expr);
                Some(c)
            })
        };
        t.into()
    }

    fn dependent_addr_space_canonical(&mut self, pointee: QualType, space: ProfileId) -> TypeId {
        let flags = self.qflags(pointee)
            | sem(self.profile_flags(space))
            | TypeFlags::DEPENDENT_INSTANTIATION;
        let key = Key::pair(TypeKind::DependentAddrSpace, AUX_PROFILE, raw(pointee), space.raw());
        self.intern_with(key, flags, |ctx| {
            let cp = ctx.canon_if(pointee)?;
            Some(Self::uq(ctx.dependent_addr_space_canonical(cp, space)))
        })
    }

    /// `base` in address space `word` ([`AddrSpace`]; spec/types.md §5
    /// "Address spaces"). The canonical form is `ExtQual` over the
    /// canonical, cv-unqualified base with the cv-qualifiers outside
    /// (clang keeps the fast qualifiers outside `ExtQuals`), so `const
    /// AS1 int` and `AS1 const int` are one type; a space over a type
    /// already in a space replaces it (sema diagnoses a conflict first).
    /// The default space is no node at all.
    pub fn ext_qual(&mut self, base: QualType, word: u32) -> QualType {
        if word == AddrSpace::DEFAULT.0 {
            return base;
        }
        let t: TypeId = {
            let key = Key::pair(TypeKind::ExtQual, 0, raw(base), word);
            self.intern_with(key, self.qflags(base), |ctx| {
                let cb = ctx.canonical_unspaced(base);
                if cb == base && base.quals().is_empty() && ctx.kind(cb.ty()) != TypeKind::ExtQual {
                    return None;
                }
                let inner = Self::uq(ctx.ext_qual(cb.without_quals(), word));
                Some(QualType::new(inner.ty(), cb.quals_bits()))
            })
        };
        t.into()
    }

    /// `q` in `space`: on an array type the elements are put in it (an
    /// array's qualifiers are its element type's, §2.1).
    pub fn with_addr_space(&mut self, q: QualType, space: AddrSpace) -> QualType {
        if space == AddrSpace::DEFAULT {
            return q;
        }
        match self.canonical_view(q) {
            TypeView::ConstantArray(a) => {
                let e = self.with_addr_space(a.elem, space);
                self.constant_array(e, a.size, a.size_expr)
            }
            TypeView::IncompleteArray(e) => {
                let e = self.with_addr_space(e, space);
                self.incomplete_array(e)
            }
            _ => self.ext_qual(q, space.0),
        }
    }

    /// `q` without its top-level address space, the sugar above the
    /// `ExtQual` node peeled (clang `getUnqualifiedType` for the space
    /// alone); `q` when it has none. Keeps `q`'s cv-qualifiers.
    pub fn without_addr_space(&self, q: QualType) -> QualType {
        if self.kind(self.canonical(q).ty()) != TypeKind::ExtQual {
            return q;
        }
        let mut cur = q;
        let mut quals = q.quals_bits();
        for _ in 0..4096 {
            if let TypeView::ExtQual { base, .. } = self.view(cur.ty()) {
                return QualType::new(base.ty(), base.quals_bits() | quals);
            }
            let next = self.desugar_once(cur);
            if next == cur {
                break;
            }
            quals |= next.quals_bits();
            cur = next;
        }
        let c = self.canonical_unspaced(q);
        QualType::new(c.ty(), c.quals_bits() | quals)
    }

    // ----- functions -------------------------------------------------------

    /// A function type. `params` are the adjusted parameter types
    /// ([dcl.fct]/5) as written; the canonical type drops their top-level
    /// cv, the trailing-return flag, and normalizes the exception
    /// specification (§5.4).
    pub fn function(
        &mut self,
        ret: QualType,
        params: &[QualType],
        info: FuncInfo,
        exc: ExcSpec,
    ) -> QualType {
        self.function_with_flags(ret, params, info, exc, TypeFlags::NONE)
    }

    /// [`Self::function`] with extra type flags on the sugared node (for
    /// example `TypeFlags::INSTANTIATION_DEPENDENT` when `exc` is a
    /// non-value-dependent `noexcept(expr)` whose operand is
    /// instantiation-dependent, CWG 1558). The canonical type is unaffected.
    pub fn function_with_flags(
        &mut self,
        ret: QualType,
        params: &[QualType],
        info: FuncInfo,
        exc: ExcSpec,
        extra_flags: TypeFlags,
    ) -> QualType {
        let t: TypeId = {
            let dyn_types: Vec<QualType> = match exc {
                ExcSpec::Dynamic(l) => self.type_list_types(l).to_vec(),
                _ => Vec::new(),
            };
            let Some(exc_key) = Self::exc_key(exc, &dyn_types) else {
                return self.exhaust().into();
            };
            let mut flags = self.qflags(ret) | extra_flags;
            for &p in params {
                flags |= self.qflags(p);
            }
            flags |= match exc {
                ExcSpec::NoexceptExpr { value: NoexceptValue::Dependent(p), .. }
                | ExcSpec::DependentNoexcept(p) => {
                    if self.opts.noexcept_in_type {
                        sem(self.profile_flags(p)) | TypeFlags::DEPENDENT_INSTANTIATION
                    } else {
                        // Before C++17 the exception specification is not part of the
                        // canonical function type, so a dependent `noexcept(expr)` makes
                        // the function type instantiation-dependent (not dependent), as
                        // in clang: substitution still instantiates it and mangling emits
                        // `DO <expr> E`, while canonical type identity ignores it (WP-4238).
                        self.profile_flags(p).without(TypeFlags::SUGAR | TypeFlags::DEPENDENT)
                            | TypeFlags::INSTANTIATION_DEPENDENT
                    }
                }
                _ => TypeFlags::NONE,
            };
            for &t in &dyn_types {
                flags |= self.qflags(t);
            }
            let key = Key::Func { ret, params, info, exc: exc_key };
            self.intern_with(key, flags, |ctx| {
                let cret = ctx.canonical(ret);
                let cparams: Vec<QualType> =
                    params.iter().map(|&p| ctx.canonical(p).without_quals()).collect();
                let cinfo = info.with_trailing_return(false);
                let cexc = ctx.canonical_exc(exc);
                let same = cret == ret
                    && cparams.as_slice() == params
                    && cinfo == info
                    && cexc == exc
                    && extra_flags == TypeFlags::NONE;
                (!same).then(|| {
                    let c = Self::uq(ctx.function(cret, &cparams, cinfo, cexc));
                    if let ExcSpec::NoexceptExpr { expr, .. } = exc
                        && matches!(cexc, ExcSpec::DependentNoexcept(_))
                    {
                        ctx.note_expr_origin(c.ty(), expr);
                    }
                    c
                })
            })
        };
        if !self.opts.noexcept_in_type
            && !matches!(exc, ExcSpec::None)
            && !self.exc_protos.contains_key(&t)
            && let Some(&canon) = self.proto_of(self.canonical(t.into()).ty())
        {
            // Before C++17 the canonical type has no exception
            // specification; keep the written one for `proto` (§5.4).
            let exc_word = self.store.protos[self.node(t).data as usize].exc;
            self.exc_protos.insert(t, FuncProto { exc: exc_word, ..canon });
        }
        t.into()
    }

    fn exc_key(exc: ExcSpec, dyn_types: &[QualType]) -> Option<ExcKey<'_>> {
        let simple = |tag: u32, op: u32| (op >> 29 == 0).then_some(ExcKey::Simple(tag | op << 3));
        match exc {
            ExcSpec::None => simple(ExcSpec::TAG_NONE, 0),
            ExcSpec::Nothrow => simple(ExcSpec::TAG_NOTHROW, 0),
            ExcSpec::NothrowAttr => simple(ExcSpec::TAG_NOTHROW, 1),
            ExcSpec::DynamicNone => simple(ExcSpec::TAG_DYNAMIC_NONE, 0),
            ExcSpec::BasicNoexcept => simple(ExcSpec::TAG_BASIC_NOEXCEPT, 0),
            ExcSpec::NoexceptExpr { expr, value } => {
                let (tag, p) = match value {
                    NoexceptValue::False => (0, 0),
                    NoexceptValue::True => (1, 0),
                    NoexceptValue::Dependent(p) => (2, p.raw()),
                };
                Some(ExcKey::Expr([expr.raw(), tag, p]))
            }
            ExcSpec::Dynamic(_) => Some(ExcKey::Dynamic(dyn_types)),
            ExcSpec::DependentNoexcept(p) => simple(ExcSpec::TAG_DEPENDENT, p.raw()),
            ExcSpec::Deferred(d) => simple(ExcSpec::TAG_DEFERRED, d.raw()),
        }
    }

    /// The canonical form of an exception specification (§5.4): before
    /// C++17 it is not part of the type; from C++17 only "non-throwing"
    /// and "potentially-throwing" remain (plus the unresolved forms).
    pub fn canonical_exc(&self, exc: ExcSpec) -> ExcSpec {
        if !self.opts.noexcept_in_type {
            return ExcSpec::None;
        }
        Self::exc_identity(exc)
    }

    /// The C++17 canonical form of `exc` in every language mode: what
    /// redeclarations must agree on ([except.spec]/5) even before C++17,
    /// where the specification is not part of the type.
    pub fn exc_identity(exc: ExcSpec) -> ExcSpec {
        match exc {
            ExcSpec::Nothrow
            | ExcSpec::NothrowAttr
            | ExcSpec::DynamicNone
            | ExcSpec::BasicNoexcept
            | ExcSpec::NoexceptExpr { value: NoexceptValue::True, .. } => ExcSpec::Nothrow,
            ExcSpec::NoexceptExpr { value: NoexceptValue::Dependent(p), .. } => {
                ExcSpec::DependentNoexcept(p)
            }
            ExcSpec::DependentNoexcept(_) | ExcSpec::Deferred(_) => exc,
            ExcSpec::None | ExcSpec::NoexceptExpr { .. } | ExcSpec::Dynamic(_) => ExcSpec::None,
        }
    }

    // ----- declaration types ---------------------------------------------

    /// The type of class `decl` (one node per declaration).
    pub fn record_type(&mut self, decl: DeclId) -> TypeId {
        self.record_type_dependent(decl, false)
    }

    /// The type of class `decl`; `dependent` for a class nested in a
    /// template ([temp.dep.type]/9: a member of the current instantiation).
    pub fn record_type_dependent(&mut self, decl: DeclId, dependent: bool) -> TypeId {
        self.decl_type(TypeKind::Record, decl, dependent)
    }

    /// The type of enumeration `decl`.
    pub fn enum_type(&mut self, decl: DeclId) -> TypeId {
        self.enum_type_dependent(decl, false)
    }

    /// The type of enumeration `decl`; `dependent` as for
    /// [`Self::record_type_dependent`].
    pub fn enum_type_dependent(&mut self, decl: DeclId, dependent: bool) -> TypeId {
        self.decl_type(TypeKind::Enum, decl, dependent)
    }

    /// The type named by `UnresolvedUsingTypename` declaration `decl`
    /// (clang's `UnresolvedUsingType`; canonical and dependent).
    pub fn unresolved_using_type(&mut self, decl: DeclId) -> TypeId {
        self.decl_type(TypeKind::UnresolvedUsing, decl, true)
    }

    fn decl_type(&mut self, kind: TypeKind, decl: DeclId, dependent: bool) -> TypeId {
        let flags = if dependent { TypeFlags::DEPENDENT_INSTANTIATION } else { TypeFlags::NONE };
        self.intern_with(Key::inline(kind, u16::from(dependent), decl.raw()), flags, |_| None)
    }

    /// The type named by typedef or alias declaration `decl`, sugar over
    /// `underlying`.
    pub fn typedef_type(&mut self, decl: DeclId, underlying: QualType) -> TypeId {
        self.sugar2(TypeKind::Typedef, 0, decl.raw(), underlying, self.qflags(underlying))
    }

    /// A type named through using-declaration `shadow`.
    pub fn using_type(&mut self, shadow: DeclId, underlying: QualType) -> TypeId {
        self.sugar2(TypeKind::Using, 0, shadow.raw(), underlying, self.qflags(underlying))
    }

    /// A type named with an elaborated-type-specifier and/or a
    /// nested-name-specifier: `struct ns::S`.
    pub fn elaborated(
        &mut self,
        keyword: TagKeyword,
        nns: Option<NnsId>,
        named: QualType,
    ) -> QualType {
        let t: TypeId = {
            let flags = self.qflags(named) | nns.map_or(TypeFlags::NONE, |n| self.nns_flags(n));
            self.sugar2(TypeKind::Elaborated, keyword as u16, NnsId::raw_opt(nns), named, flags)
        };
        t.into()
    }

    /// Declarator parentheses around `inner` (clang's `ParenType`, WP-191):
    /// sugar whose canonical type is `canonical(inner)`.
    pub fn paren_type(&mut self, inner: QualType) -> QualType {
        let flags = self.qflags(inner);
        let t: TypeId =
            self.intern_with(Key::inline(TypeKind::Paren, 0, raw(inner)), flags, |ctx| {
                Some(ctx.canonical(inner))
            });
        t.into()
    }

    /// The parameter type `adjusted`, adjusted from the declared array
    /// type `original` whose bound is an instantiation-dependent
    /// expression ([dcl.fct]/5; clang's `DecayedType`, WP-2720): sugar
    /// whose canonical type is `canonical(adjusted)`. It is
    /// instantiation-dependent (not dependent) through `original`, so
    /// substitution visits it and checks the bound the adjusted type
    /// lost (spec/types.md §5.4).
    pub fn decayed(&mut self, original: QualType, adjusted: QualType) -> QualType {
        let of = self.qflags(original);
        let mut flags = self.qflags(adjusted) | (of & TypeFlags::UNEXPANDED_PACK);
        if of.intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
            flags |= TypeFlags::INSTANTIATION_DEPENDENT;
        }
        let t: TypeId = self.sugar2(TypeKind::Decayed, 0, raw(original), adjusted, flags);
        t.into()
    }

    /// A pair sugar node `[a, of]` whose canonical type is `canonical(of)`.
    fn sugar2(
        &mut self,
        kind: TypeKind,
        aux: u16,
        a: u32,
        of: QualType,
        flags: TypeFlags,
    ) -> TypeId {
        let key = Key::pair(kind, aux, a, raw(of));
        self.intern_with(key, flags, |ctx| Some(ctx.canonical(of)))
    }

    // ----- template parameters -------------------------------------------

    /// The type of template type parameter `decl` (sugar for the
    /// canonical parameter at `(depth, index)`; not desugared by
    /// [`Self::desugar_once`], like clang).
    pub fn template_type_parm(
        &mut self,
        decl: DeclId,
        depth: u32,
        index: u32,
        pack: bool,
    ) -> TypeId {
        let flags = Self::parm_flags(pack);
        self.intern_with(Key::inline(TypeKind::TemplateTypeParm, 0, decl.raw()), flags, |ctx| {
            Some(Self::uq(ctx.canon_template_type_parm(depth, index, pack)))
        })
    }

    fn parm_flags(pack: bool) -> TypeFlags {
        if pack {
            TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK
        } else {
            TypeFlags::DEPENDENT_INSTANTIATION
        }
    }

    /// The canonical template type parameter at `(depth, index)`.
    /// `depth` is limited to 32767 (exhaustion beyond).
    pub fn canon_template_type_parm(&mut self, depth: u32, index: u32, pack: bool) -> TypeId {
        if depth > 0x7fff {
            return self.exhaust();
        }
        let aux = depth as u16 | (u16::from(pack) << 15);
        self.intern_with(
            Key::inline(TypeKind::CanonTemplateTypeParm, aux, index),
            Self::parm_flags(pack),
            |_| None,
        )
    }

    /// A substituted template type parameter: sugar over `replacement`
    /// recording that it replaced parameter `index` of `associated`
    /// (element `pack_index` of a pack). Pack indices ≥ 65535 are not
    /// recorded.
    pub fn subst_template_type_parm(
        &mut self,
        replacement: QualType,
        associated: DeclId,
        index: u32,
        pack_index: Option<u32>,
    ) -> QualType {
        let t: TypeId = {
            let aux = pack_index.filter(|&i| i < 0xffff).map_or(0, |i| i as u16 + 1);
            let key = Key::triple(
                TypeKind::SubstTemplateTypeParm,
                aux,
                raw(replacement),
                associated.raw(),
                index,
            );
            self.intern_with(key, self.qflags(replacement), |ctx| Some(ctx.canonical(replacement)))
        };
        t.into()
    }

    /// A template type parameter pack being substituted by `pack`.
    pub fn subst_template_type_parm_pack(
        &mut self,
        associated: DeclId,
        index: u32,
        pack: ArgListId,
    ) -> QualType {
        let t: TypeId = {
            let key = Key::triple(
                TypeKind::SubstTemplateTypeParmPack,
                0,
                associated.raw(),
                index,
                pack.raw(),
            );
            let flags = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
            self.intern_with(key, flags, |ctx| {
                let c = ctx.canonical_args(pack);
                (c != pack)
                    .then(|| Self::uq(ctx.subst_template_type_parm_pack(associated, index, c)))
            })
        };
        t.into()
    }

    // ----- template specializations ---------------------------------------

    /// `name<args>`. For a class template specialization `underlying` is
    /// the specialization's record type (`None` when dependent); for an
    /// alias template (`alias`) it is the substituted aliased type.
    pub fn template_specialization(
        &mut self,
        name: TemplateNameId,
        args: ArgListId,
        underlying: Option<QualType>,
        alias: bool,
    ) -> QualType {
        let t: TypeId = {
            let nf = self.template_name_flags(name);
            let af = self.arg_list_flags(args);
            let mut flags = (nf & TypeFlags::UNEXPANDED_PACK) | af.without(TypeFlags::DEPENDENT);
            if let Some(u) = underlying {
                flags |= self.qflags(u);
            } else if (nf | af).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
                flags |= TypeFlags::DEPENDENT_INSTANTIATION;
            }
            let key = Key::triple(
                TypeKind::TemplateSpecialization,
                u16::from(alias),
                name.raw(),
                args.raw(),
                raw_opt(underlying),
            );
            self.intern_with(key, flags, |ctx| {
                if let Some(u) = underlying {
                    return Some(ctx.canonical(u));
                }
                let cn = ctx.canonical_template_name(name);
                let ca = ctx.canonical_args(args);
                (cn != name || ca != args || alias).then(|| {
                    let c = Self::uq(ctx.template_specialization(cn, ca, None, false));
                    ctx.note_arg_origin(c.ty(), args);
                    c
                })
            })
        };
        t.into()
    }

    /// The injected-class-name of class template `pattern`: sugar over
    /// `injected`, the dependent specialization `X<T...>` (§17 T3).
    pub fn injected_class_name(&mut self, pattern: DeclId, injected: TypeId) -> TypeId {
        let inj = Self::uq(injected);
        self.sugar2(TypeKind::InjectedClassName, 0, pattern.raw(), inj, self.qflags(inj))
    }

    /// `[typename] nns::name` with a dependent `nns`.
    pub fn dependent_name(&mut self, keyword: TagKeyword, nns: NnsId, name: Symbol) -> QualType {
        let t: TypeId = {
            let flags = TypeFlags::DEPENDENT_INSTANTIATION | self.nns_flags(nns);
            let key = Key::pair(TypeKind::DependentName, keyword as u16, nns.raw(), name.index());
            self.intern_with(key, flags, |ctx| {
                let ck = Self::canonical_keyword(keyword);
                let cn = ctx.canonical_nns(nns);
                (ck != keyword || cn != nns).then(|| Self::uq(ctx.dependent_name(ck, cn, name)))
            })
        };
        t.into()
    }

    fn canonical_keyword(k: TagKeyword) -> TagKeyword {
        if k == TagKeyword::None { TagKeyword::Typename } else { k }
    }

    /// `[typename] nns::template name<args>` with a dependent `nns`.
    pub fn dependent_template_specialization(
        &mut self,
        keyword: TagKeyword,
        nns: NnsId,
        name: Symbol,
        args: ArgListId,
    ) -> QualType {
        let t: TypeId = {
            let flags = TypeFlags::DEPENDENT_INSTANTIATION
                | self.nns_flags(nns)
                | self.arg_list_flags(args);
            let key = Key::triple(
                TypeKind::DependentTemplateSpecialization,
                keyword as u16,
                nns.raw(),
                name.index(),
                args.raw(),
            );
            self.intern_with(key, flags, |ctx| {
                let ck = Self::canonical_keyword(keyword);
                let cn = ctx.canonical_nns(nns);
                let ca = ctx.canonical_args(args);
                (ck != keyword || cn != nns || ca != args).then(|| {
                    let c = Self::uq(ctx.dependent_template_specialization(ck, cn, name, ca));
                    ctx.note_arg_origin(c.ty(), args);
                    c
                })
            })
        };
        t.into()
    }

    /// Convenience: the template name for template `decl`.
    pub fn template_name_of(&mut self, decl: DeclId) -> TemplateNameId {
        self.template_name(TemplateName::Template(decl))
    }

    // ----- packs --------------------------------------------------------------

    /// `pattern...`.
    pub fn pack_expansion(&mut self, pattern: QualType, num_expansions: Option<u32>) -> QualType {
        let t: TypeId = {
            let Some(n) = num_expansions.map_or(Some(0), |n| n.checked_add(1)) else {
                return self.exhaust().into();
            };
            let flags = self.qflags(pattern).without(TypeFlags::UNEXPANDED_PACK)
                | TypeFlags::DEPENDENT_INSTANTIATION;
            self.intern_with(Key::pair(TypeKind::PackExpansion, 0, raw(pattern), n), flags, |ctx| {
                let c = ctx.canon_if(pattern)?;
                Some(Self::uq(ctx.pack_expansion(c, num_expansions)))
            })
        };
        t.into()
    }

    /// `pattern...[index]` (C++26). `selected` is the chosen element once
    /// the index is known; otherwise `profile` is the index's profile.
    pub fn pack_indexing(
        &mut self,
        pattern: QualType,
        index: ExprId,
        profile: Option<ProfileId>,
        selected: Option<QualType>,
    ) -> QualType {
        let t: TypeId = {
            let flags = match selected {
                Some(s) => self.qflags(s) | (self.qflags(pattern) & TypeFlags::CONTAINS_ERROR),
                None => {
                    self.qflags(pattern).without(TypeFlags::UNEXPANDED_PACK)
                        | profile.map_or(TypeFlags::NONE, |p| sem(self.profile_flags(p)))
                        | TypeFlags::DEPENDENT_INSTANTIATION
                }
            };
            let key = Key::triple(
                TypeKind::PackIndexing,
                0,
                raw(pattern),
                index.raw(),
                raw_opt(selected),
            );
            self.intern_with(key, flags, |ctx| match (selected, profile) {
                (Some(s), _) => Some(ctx.canonical(s)),
                (None, Some(p)) => Some(Self::uq(ctx.pack_indexing_canonical(pattern, p, flags))),
                (None, None) => None,
            })
        };
        t.into()
    }

    fn pack_indexing_canonical(
        &mut self,
        pattern: QualType,
        p: ProfileId,
        flags: TypeFlags,
    ) -> TypeId {
        let cp = self.canonical(pattern);
        let key = Key::triple(TypeKind::PackIndexing, AUX_PROFILE, raw(cp), p.raw(), 0);
        self.intern_with(key, flags, |_| None)
    }

    // ----- expression-based types -------------------------------------------

    /// `decltype(expr)`. `underlying` is the computed type (the
    /// `Dependent` builtin when it cannot be computed); `profile` is the
    /// expression's profile when it is instantiation-dependent, and then
    /// the canonical type is `DependentDecltype(profile)`.
    pub fn decltype_type(
        &mut self,
        expr: ExprId,
        underlying: QualType,
        profile: Option<ProfileId>,
    ) -> QualType {
        let t: TypeId = {
            let key = Key::pair(TypeKind::Decltype, 0, expr.raw(), raw(underlying));
            match profile {
                Some(p) => {
                    let flags = sem(self.profile_flags(p)) | TypeFlags::DEPENDENT_INSTANTIATION;
                    self.intern_with(key, flags, |ctx| {
                        let c = Self::uq(ctx.dependent_decltype(p));
                        ctx.note_expr_origin(c.ty(), expr);
                        Some(c)
                    })
                }
                None => self.intern_with(key, self.qflags(underlying), |ctx| {
                    Some(ctx.canonical(underlying))
                }),
            }
        };
        t.into()
    }

    /// The canonical type of every `decltype(e)` with profile `p`.
    pub fn dependent_decltype(&mut self, p: ProfileId) -> QualType {
        let t: TypeId = {
            let flags = sem(self.profile_flags(p)) | TypeFlags::DEPENDENT_INSTANTIATION;
            self.intern_with(Key::inline(TypeKind::DependentDecltype, 0, p.raw()), flags, |_| None)
        };
        t.into()
    }

    /// `typeof(expr)` / `typeof_unqual(expr)` (C23/GNU).
    pub fn typeof_expr(
        &mut self,
        expr: ExprId,
        underlying: QualType,
        unqual: bool,
        profile: Option<ProfileId>,
    ) -> QualType {
        let t: TypeId = {
            let aux = if unqual { TYPEOF_UNQUAL } else { 0 };
            let key = Key::pair(TypeKind::TypeOf, aux, expr.raw(), raw(underlying));
            match profile {
                Some(p) => {
                    let flags = sem(self.profile_flags(p)) | TypeFlags::DEPENDENT_INSTANTIATION;
                    self.intern_with(key, flags, |ctx| {
                        let k = Key::pair(TypeKind::TypeOf, aux | AUX_PROFILE, p.raw(), 0);
                        Some(Self::uq(ctx.intern_with(k, flags, |_| None)))
                    })
                }
                None => self.intern_with(key, self.qflags(underlying), |ctx| {
                    let c = ctx.canonical(underlying);
                    Some(if unqual { ctx.typeof_unqual_strip(c) } else { c })
                }),
            }
        };
        t.into()
    }

    /// `typeof(type)` / `typeof_unqual(type)`. A dependent
    /// `typeof_unqual(T)` gets its own canonical dependent node
    /// (`TypeOf` over `canonical(T)`), distinct from `T`, and collapses
    /// to the qualifier-stripped type only once the operand is
    /// non-dependent; plain `typeof(T)` still canonicalizes to `T`.
    pub fn typeof_type(&mut self, ty: QualType, unqual: bool) -> QualType {
        let t: TypeId = {
            let aux = TYPEOF_TYPE | if unqual { TYPEOF_UNQUAL } else { 0 };
            self.intern_with(Key::pair(TypeKind::TypeOf, aux, raw(ty), 0), self.qflags(ty), |ctx| {
                if unqual && ctx.is_dependent(ty) {
                    let c = ctx.canon_if(ty)?;
                    Some(Self::uq(ctx.typeof_type(c, true)))
                } else {
                    let c = ctx.canonical(ty);
                    Some(if unqual { ctx.typeof_unqual_strip(c) } else { c })
                }
            })
        };
        t.into()
    }

    /// A type-trait transform such as `__remove_cv(T)`; `result` is the
    /// transformed type once `base` is not dependent.
    pub fn unary_transform(
        &mut self,
        kind: UnaryTransformKind,
        base: QualType,
        result: Option<QualType>,
    ) -> QualType {
        let t: TypeId = {
            let key = Key::pair(TypeKind::UnaryTransform, kind as u16, raw(base), raw_opt(result));
            self.intern_with(key, self.qflags(base), |ctx| {
                if let Some(r) = result {
                    Some(ctx.canonical(r))
                } else {
                    let cb = ctx.canon_if(base)?;
                    Some(Self::uq(ctx.unary_transform(kind, cb, None)))
                }
            })
        };
        t.into()
    }

    // ----- placeholders ------------------------------------------------------

    /// `auto`, `decltype(auto)` or `C auto` (constrained by concept
    /// `concept` with extra arguments `args`), deduced as `deduced` once
    /// known.
    pub fn auto_type(
        &mut self,
        keyword: AutoKeyword,
        deduced: Option<QualType>,
        concept: Option<DeclId>,
        args: Option<ArgListId>,
        pack: bool,
    ) -> QualType {
        let t: TypeId = {
            let aux = keyword as u16 | (u16::from(pack) << 2);
            let flags = if let Some(d) = deduced {
                self.qflags(d).without(TypeFlags::VARIABLY_MODIFIED)
            } else {
                let mut f = TypeFlags::UNDEDUCED;
                if pack {
                    f |= TypeFlags::UNEXPANDED_PACK | TypeFlags::DEPENDENT_INSTANTIATION;
                }
                f | args.map_or(TypeFlags::NONE, |a| self.arg_list_flags(a))
            };
            let key = Key::triple(
                TypeKind::Auto,
                aux,
                raw_opt(deduced),
                DeclId::raw_opt(concept),
                ArgListId::raw_opt(args),
            );
            self.intern_with(key, flags, |ctx| {
                if let Some(d) = deduced
                    && d != QualType::DEPENDENT
                {
                    Some(ctx.canonical(d))
                } else if deduced.is_some() {
                    // Deduced as dependent (clang's dependent `AutoType`):
                    // canonical itself, so a templated function declared
                    // `auto f()` keeps `auto` in its signature (mangled
                    // `Da`) and two such placeholders compare equal.
                    let ca = args.map(|a| ctx.canonical_args(a));
                    (ca != args)
                        .then(|| Self::uq(ctx.auto_type(keyword, deduced, concept, ca, pack)))
                } else {
                    let ca = args.map(|a| ctx.canonical_args(a));
                    (ca != args).then(|| Self::uq(ctx.auto_type(keyword, None, concept, ca, pack)))
                }
            })
        };
        t.into()
    }

    /// Records `name` as the spelling an undeduced placeholder for its
    /// template prints with, if it is the first: clang's `ASTContext`
    /// uniques these types on the canonical template declaration
    /// (`TemplateName::Profile`), so the spelling of the first one formed
    /// in the translation unit (`N::A`, `A`, `::A`, or the bare name of a
    /// deduction guide's declarator) is printed for every later spelling.
    /// Names that do not resolve to a template declaration, or that are
    /// dependent, are not recorded. The node itself keeps the written
    /// name: a deduced placeholder prints its deduced type behind that
    /// qualifier (clang's `ElaboratedType` around the uniqued node).
    fn note_dtst_spelling(&mut self, name: TemplateNameId) {
        if self.template_decl(name).is_none() || !self.template_name_flags(name).is_empty() {
            return;
        }
        let key = self.canonical_template_name(name).raw();
        self.first_dtst_names.entry(key).or_insert(name);
    }

    /// The spelling an undeduced placeholder written as `name` prints
    /// with: the first one formed for its template
    /// ([`Self::deduced_template_specialization`]), else `name`.
    pub fn dtst_display_name(&self, name: TemplateNameId) -> TemplateNameId {
        if !self.dtst_first_spelling
            || self.template_decl(name).is_none()
            || !self.template_name_flags(name).is_empty()
        {
            return name;
        }
        let key = self.canonical_template_name(name).raw();
        self.first_dtst_names.get(&key).copied().unwrap_or(name)
    }

    /// A class template argument deduction placeholder `X` (C++17).
    pub fn deduced_template_specialization(
        &mut self,
        name: TemplateNameId,
        deduced: Option<QualType>,
    ) -> QualType {
        if deduced.is_none_or(|d| d == QualType::DEPENDENT) {
            self.note_dtst_spelling(name);
        }
        self.dtst_node(name, deduced)
    }

    /// The deduced class template specialization node for exactly `name`
    /// (its canonical node is never respelled).
    fn dtst_node(&mut self, name: TemplateNameId, deduced: Option<QualType>) -> QualType {
        let t: TypeId = {
            let flags = match deduced {
                Some(d) if d == QualType::DEPENDENT => {
                    self.qflags(d) | self.template_name_flags(name)
                }
                Some(d) => self.qflags(d),
                None => TypeFlags::UNDEDUCED | self.template_name_flags(name),
            };
            let key =
                Key::pair(TypeKind::DeducedTemplateSpecialization, 0, name.raw(), raw_opt(deduced));
            self.intern_with(key, flags, |ctx| {
                if let Some(d) = deduced
                    && d != QualType::DEPENDENT
                {
                    Some(ctx.canonical(d))
                } else {
                    // Undeduced (`None`) or deduced-as-dependent
                    // (`Some(DEPENDENT)`): canonical per canonical template
                    // name (clang `ASTContext::getDeducedTemplateSpecializationType`,
                    // WP-3710).
                    let cn = ctx.canonical_template_name(name);
                    (cn != name).then(|| Self::uq(ctx.dtst_node(cn, deduced)))
                }
            })
        };
        t.into()
    }

    // ----- misc sugar -----------------------------------------------------------

    /// A type with a type attribute: sugar over `equivalent`.
    pub fn attributed(
        &mut self,
        kind: TypeAttrKind,
        modified: QualType,
        equivalent: QualType,
    ) -> QualType {
        let t: TypeId = {
            let flags = self.qflags(modified);
            let key = Key::pair(TypeKind::Attributed, kind as u16, raw(modified), raw(equivalent));
            self.intern_with(key, flags, |ctx| Some(ctx.canonical(equivalent)))
        };
        t.into()
    }

    /// The function type `ty` with an explicitly written calling
    /// convention that is the target's default (clang's `AttributedType`
    /// of a calling-convention attribute whose equivalent type has the
    /// default convention): sugar over `ty` keeping that the convention was
    /// written (a redeclaration with another one is an error, clang
    /// `getCallingConvAttributedType`) and its spelling (index `spelling`
    /// into [`crate::attr::CC_ATTR_SPELLINGS`], for printing; None prints
    /// `cdecl`). Spec/types.md §5.4, WP-1858.
    pub fn attributed_cc(&mut self, spelling: Option<usize>, ty: QualType) -> QualType {
        let hi = spelling.and_then(|s| u8::try_from(s + 1).ok()).map_or(0, u16::from);
        let aux = TypeAttrKind::CallingConv as u16 | (hi << 8);
        let t: TypeId = {
            let flags = self.qflags(ty);
            let key = Key::pair(TypeKind::Attributed, aux, raw(ty), raw(ty));
            self.intern_with(key, flags, |ctx| Some(ctx.canonical(ty)))
        };
        t.into()
    }

    /// `ty` carrying an alignment override from an aligned-typedef reflection
    /// (splices and `define_aggregate` fields; WP-4401, WP-4402). Outer
    /// cv-qualifiers remain on the returned `QualType` so qualifier queries
    /// and printing see them without desugaring.
    pub fn attributed_aligned(&mut self, ty: QualType, alignment: u32) -> QualType {
        if alignment == 0 || !alignment.is_power_of_two() {
            return ty;
        }
        let mut quals = ty.quals();
        let mut uq = ty.without_quals();
        if let TypeView::Attributed { kind: TypeAttrKind::Aligned, equivalent, .. } =
            self.view(uq.ty())
        {
            quals |= equivalent.quals();
            uq = equivalent.without_quals();
        }
        let hi = u16::try_from(alignment.trailing_zeros() + 1).unwrap_or(0);
        let aux = TypeAttrKind::Aligned as u16 | (hi << 8);
        let t: TypeId = {
            let flags = self.qflags(uq);
            let key = Key::pair(TypeKind::Attributed, aux, raw(uq), raw(uq));
            self.intern_with(key, flags, |ctx| Some(ctx.canonical(uq)))
        };
        QualType::new(t, quals.bits())
    }

    /// `typename [: expr :]` (P2996, M6). `designated` is the reflected
    /// type once known; otherwise `profile` is the expression's profile.
    pub fn splice_type(
        &mut self,
        expr: ExprId,
        profile: Option<ProfileId>,
        designated: Option<QualType>,
    ) -> QualType {
        let t: TypeId = {
            let flags = match (designated, profile) {
                (Some(d), _) => self.qflags(d),
                (None, p) => {
                    p.map_or(TypeFlags::NONE, |p| sem(self.profile_flags(p)))
                        | TypeFlags::DEPENDENT_INSTANTIATION
                }
            };
            let key = Key::pair(TypeKind::Splice, 0, expr.raw(), raw_opt(designated));
            self.intern_with(key, flags, |ctx| match (designated, profile) {
                (Some(d), _) => Some(ctx.canonical(d)),
                (None, Some(p)) => {
                    let k = Key::pair(TypeKind::Splice, AUX_PROFILE, p.raw(), 0);
                    Some(Self::uq(ctx.intern_with(k, flags, |_| None)))
                }
                (None, None) => None,
            })
        };
        t.into()
    }

    /// The operand of a `typeof` node as a [`TypeOfOperand`] (helper for
    /// printers).
    pub fn typeof_operand(&self, t: TypeId) -> Option<TypeOfOperand> {
        match self.view(t) {
            TypeView::TypeOf { operand, .. } => Some(operand),
            _ => None,
        }
    }

    /// Canonicalizes `q` like [`Self::canonical`] — stripping use-site sugar
    /// (typedefs, alias specializations, parameter decl names) so
    /// `self.canonical(result) == self.canonical(q)` — while preserving
    /// non-type template argument expressions (`ArgView::Expr { expr, profile }`)
    /// instead of collapsing them to bare `ArgView::Profile` (WP-4824).
    pub fn canonical_keeping_arg_exprs(&mut self, q: QualType) -> QualType {
        self.canonical_keeping_arg_exprs_in(q, 0)
    }

    fn canonical_keeping_arg_exprs_in(&mut self, q: QualType, depth: u32) -> QualType {
        if depth >= 64
            || !self
                .qflags(q)
                .intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK)
        {
            return self.canonical(q);
        }
        let cv = q.quals();
        let inner = match self.view(q.ty()) {
            TypeView::Typedef { underlying: named, .. }
            | TypeView::Using { underlying: named, .. }
            | TypeView::Elaborated { named, .. }
            | TypeView::Paren(named)
            | TypeView::SubstTemplateTypeParm { replacement: named, .. }
            | TypeView::InjectedClassName { injected: named, .. }
            | TypeView::Decayed { adjusted: named, .. }
            | TypeView::Attributed { equivalent: named, .. }
            | TypeView::TemplateSpecialization { underlying: Some(named), .. }
            | TypeView::PackIndexing { selected: Some(named), .. }
            | TypeView::UnaryTransform { result: Some(named), .. }
            | TypeView::Auto { deduced: Some(named), .. }
            | TypeView::DeducedTemplateSpecialization { deduced: Some(named), .. }
            | TypeView::Splice { designated: Some(named), .. } => {
                self.canonical_keeping_arg_exprs_in(named, depth + 1)
            }
            TypeView::TypeOf { underlying: Some(named), unqual, .. } => {
                let c = self.canonical_keeping_arg_exprs_in(named, depth + 1);
                if unqual { self.typeof_unqual_strip(c) } else { c }
            }
            TypeView::Decltype { underlying, .. }
                if !matches!(self.view(self.canonical(q).ty()), TypeView::DependentDecltype(_)) =>
            {
                self.canonical_keeping_arg_exprs_in(underlying, depth + 1)
            }
            TypeView::QualifiedArray { quals, base } => {
                let inner = self.canonical_keeping_arg_exprs_in(QualType::unqual(base), depth + 1);
                return self.qualify(inner, quals | cv);
            }
            TypeView::TemplateSpecialization { name, args, underlying: None, .. } => {
                let cn = self.canonical_template_name_keeping_arg_exprs(name, depth + 1);
                let ca = self.canonical_args_keeping_exprs(args, depth + 1);
                self.template_specialization(cn, ca, None, false)
            }
            TypeView::DependentTemplateSpecialization { keyword, nns, name, args } => {
                let ck = Self::canonical_keyword(keyword);
                let cn = self.canonical_nns_keeping_arg_exprs(nns, depth + 1);
                let ca = self.canonical_args_keeping_exprs(args, depth + 1);
                self.dependent_template_specialization(ck, cn, name, ca)
            }
            TypeView::DependentName { keyword, nns, name } => {
                let ck = Self::canonical_keyword(keyword);
                let cn = self.canonical_nns_keeping_arg_exprs(nns, depth + 1);
                self.dependent_name(ck, cn, name)
            }
            _ => self.canonical_compound_keeping_arg_exprs(q, depth + 1),
        };
        self.qualify(inner, cv)
    }

    fn canonical_compound_keeping_arg_exprs(&mut self, q: QualType, depth: u32) -> QualType {
        match self.view(q.ty()) {
            TypeView::Pointer(t) => {
                let c = self.canonical_keeping_arg_exprs_in(t, depth);
                self.pointer_to(c)
            }
            TypeView::LValueRef(t) => {
                let c = self.canonical_keeping_arg_exprs_in(t, depth);
                self.lvalue_ref_to(c)
            }
            TypeView::RValueRef(t) => {
                let c = self.canonical_keeping_arg_exprs_in(t, depth);
                self.rvalue_ref_to(c)
            }
            TypeView::MemberPointer { pointee, class } => {
                let cp = self.canonical_keeping_arg_exprs_in(pointee, depth);
                let cc = self.canonical_keeping_arg_exprs_in(QualType::unqual(class), depth).ty();
                self.member_pointer(cp, cc)
            }
            TypeView::ConstantArray(a) => {
                let ce = self.canonical_keeping_arg_exprs_in(a.elem, depth);
                self.constant_array(ce, a.size, None)
            }
            TypeView::IncompleteArray(e) => {
                let ce = self.canonical_keeping_arg_exprs_in(e, depth);
                self.incomplete_array(ce)
            }
            TypeView::VariableArray { elem, size } => {
                let ce = self.canonical_keeping_arg_exprs_in(elem, depth);
                self.variable_array(ce, size)
            }
            TypeView::DependentSizedArray { elem, size } => {
                let ce = self.canonical_keeping_arg_exprs_in(elem, depth);
                Self::uq(self.dsa_rebuild(q.ty(), ce, size))
            }
            TypeView::Complex(t) => {
                let c = self.canonical_keeping_arg_exprs_in(t, depth);
                self.complex(c)
            }
            TypeView::Atomic(t) => {
                let c = self.canonical_keeping_arg_exprs_in(t, depth);
                self.atomic(c)
            }
            TypeView::PackExpansion { pattern, num_expansions } => {
                let cp = self.canonical_keeping_arg_exprs_in(pattern, depth);
                self.pack_expansion(cp, num_expansions)
            }
            TypeView::Function(p) => {
                let cret = self.canonical_keeping_arg_exprs_in(p.ret(), depth);
                let orig_params = self.params(&p).to_vec();
                let cparams: Vec<QualType> = orig_params
                    .into_iter()
                    .map(|t| self.canonical_keeping_arg_exprs_in(t, depth).without_quals())
                    .collect();
                let cinfo = p.info().with_trailing_return(false);
                let cexc = self.canonical_exc(self.exc_spec(&p));
                self.function(cret, &cparams, cinfo, cexc)
            }
            TypeView::UnaryTransform { kind, base, result: None } => {
                let cb = self.canonical_keeping_arg_exprs_in(base, depth);
                self.unary_transform(kind, cb, None)
            }
            TypeView::TypeOf { operand: TypeOfOperand::Type(t), underlying: None, unqual } => {
                let ct = self.canonical_keeping_arg_exprs_in(t, depth);
                self.typeof_type(ct, unqual)
            }
            TypeView::Auto { keyword, deduced: None, concept, args, pack } => {
                let ca = args.map(|l| self.canonical_args_keeping_exprs(l, depth));
                self.auto_type(keyword, None, concept, ca, pack)
            }
            TypeView::Vector { elem, count, kind, .. } => {
                let ce = self.canonical_keeping_arg_exprs_in(elem, depth);
                self.vector(ce, count, kind)
            }
            TypeView::ExtQual { base, word } => {
                let cb = self.canonical_keeping_arg_exprs_in(base, depth);
                self.ext_qual(cb, word)
            }
            _ => self.canonical(q.without_quals()),
        }
    }

    fn canonical_nns_keeping_arg_exprs(&mut self, n: NnsId, depth: u32) -> NnsId {
        use super::nns::Nns;
        if depth >= 64 {
            return self.canonical_nns(n);
        }
        match self.nns_view(n) {
            Nns::Type { ty, .. } => {
                let c = self.canonical_keeping_arg_exprs_in(ty, depth);
                let rebuilt = match self.view(c.ty()) {
                    TypeView::DependentName { nns, name, .. } => Nns::Identifier {
                        prefix: Some(self.canonical_nns_keeping_arg_exprs(nns, depth + 1)),
                        name,
                    },
                    _ => Nns::Type { prefix: None, ty: c, template_kw: false },
                };
                self.nns(rebuilt)
            }
            Nns::Identifier { prefix, name } => {
                let prefix = prefix.map(|p| self.canonical_nns_keeping_arg_exprs(p, depth + 1));
                self.nns(Nns::Identifier { prefix, name })
            }
            _ => self.canonical_nns(n),
        }
    }

    fn canonical_template_name_keeping_arg_exprs(
        &mut self,
        n: TemplateNameId,
        depth: u32,
    ) -> TemplateNameId {
        if depth >= 64 {
            return self.canonical_template_name(n);
        }
        match self.template_name_view(n) {
            TemplateName::Qualified { underlying, .. }
            | TemplateName::SubstTemplateTemplateParm { replacement: underlying, .. }
            | TemplateName::Using { underlying, .. } => {
                self.canonical_template_name_keeping_arg_exprs(underlying, depth + 1)
            }
            TemplateName::DependentIdentifier { nns, name } => {
                let cn = self.canonical_nns_keeping_arg_exprs(nns, depth + 1);
                self.template_name(TemplateName::DependentIdentifier { nns: cn, name })
            }
            TemplateName::DependentOperator { nns, op } => {
                let cn = self.canonical_nns_keeping_arg_exprs(nns, depth + 1);
                self.template_name(TemplateName::DependentOperator { nns: cn, op })
            }
            _ => self.canonical_template_name(n),
        }
    }

    fn canonical_args_keeping_exprs(&mut self, l: ArgListId, depth: u32) -> ArgListId {
        let orig = self.args(l).to_vec();
        let mut out = Vec::with_capacity(orig.len());
        let mut changed = false;
        for a in orig {
            let ca = self.canonical_arg_keeping_exprs(a, depth);
            changed |= ca != a;
            out.push(ca);
        }
        if changed { self.arg_list(&out) } else { l }
    }

    fn canonical_arg_keeping_exprs(
        &mut self,
        a: super::args::TemplateArg,
        depth: u32,
    ) -> super::args::TemplateArg {
        use super::args::{ArgView, TemplateArg};
        if depth >= 64 {
            return self.canonical_arg(a);
        }
        match a.view() {
            ArgView::Type(q) => TemplateArg::ty(self.canonical_keeping_arg_exprs_in(q, depth)),
            ArgView::Value { ty, value } => {
                let key = self.reflection_arg_key(value);
                TemplateArg::value(self.canonical_keeping_arg_exprs_in(ty, depth), key)
            }
            ArgView::Template(n) => {
                TemplateArg::template(self.canonical_template_name_keeping_arg_exprs(n, depth))
            }
            ArgView::TemplateExpansion { name, num_expansions } => TemplateArg::template_expansion(
                self.canonical_template_name_keeping_arg_exprs(name, depth),
                num_expansions,
            ),
            ArgView::Expr { expr, profile } => TemplateArg::expr(expr, profile),
            ArgView::Profile(p) => match self.profile_expr(p) {
                Some(expr) => TemplateArg::expr(expr, Some(p)),
                None => a,
            },
            ArgView::Null => a,
            ArgView::Pack(l) => TemplateArg::pack(self.canonical_args_keeping_exprs(l, depth + 1)),
        }
    }
}
