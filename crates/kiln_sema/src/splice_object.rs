//! Splices of value and object reflections (`-freflection`;
//! spec/reflection.md §5; [expr.prim.splice]/2, P2996R13; WP-550).
//!
//! A value reflection (`reflect_constant` of a scalar, a non-class
//! constant template argument) splices to a prvalue of the value's type:
//! the expression substituting that value for a template parameter
//! stands for ([`Sema::nttp_arg_expr`]). An object reflection
//! (`reflect_object`, a class-type `reflect_constant` or template
//! argument: its template parameter object) splices to an lvalue naming
//! the object: a reference to the variable or template parameter object
//! holding it, followed by the member accesses, derived-to-base
//! conversions, subscripts and complex parts (`__real__`/`__imag__`)
//! that reach the subobject its byte offset designates
//! ([`Sema::object_lvalue`]). Substituting a pointer or
//! reference template argument into a subobject uses the same walk.

use kiln_ast::consts::{PtrBase, Scalar, UnionPath};
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{CastKind, ExprFlags, ExprKind, NonOdrUse, UnaryOp};
use kiln_ast::{ConstValueId, DeclId, ExprId, QualType};
use kiln_source::Loc;

use crate::Sema;

/// How deep [`Sema::subobject_path`] descends at most (a bound on a
/// malformed type; a real class nests far less).
const MAX_DEPTH: u32 = 1024;

/// One step from an object to one of its subobjects.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// The non-static data member.
    Field(DeclId),
    /// A direct non-virtual or a virtual base class (by its first
    /// declaration) of the current class (by its definition).
    Base { derived: DeclId, base: DeclId },
    /// The array element.
    Index(u64),
    /// The real (`false`) or imaginary (`true`) part of a complex object
    /// (GNU `__real__` / `__imag__`, an lvalue of the element type).
    Part(bool),
}

impl Sema<'_, '_> {
    /// `[: r :]` of value reflection `v` ([expr.prim.splice]/2): a prvalue
    /// of the value's type computing it. `None` only for a value that is
    /// no valid constant template argument (an internal error the caller
    /// reports).
    pub(crate) fn splice_value_expr(&mut self, v: ConstValueId, loc: Loc) -> Option<ExprId> {
        let ty = self.ast.consts.ty(v);
        self.nttp_arg_expr(ty, v, loc)
    }

    /// `[: r :]` of object reflection `p` (its interned pointer to the
    /// object; [expr.prim.splice]/2): an lvalue designating the object,
    /// of the object's type. `None` only when an expression built on the
    /// way fails (an internal error the caller reports unless that
    /// expression diagnosed itself).
    ///
    /// The object is not a variable, so a contract predicate does not
    /// make the splice `const` (P3598R0, [expr.prim.splice]/2.3: "the
    /// expression has the same type as that of S"; only a splice
    /// designating a variable or structured binding is const-ified,
    /// /2.5). `[: object_of(^^v) :]` is the paper's deliberate, visible
    /// way around the const-ification, so the reference to the variable
    /// holding the object is built outside the contract context.
    pub(crate) fn splice_object_expr(&mut self, p: ConstValueId, loc: Loc) -> Option<ExprId> {
        let Some(Scalar::Pointer { ty, base, offset, unions, .. }) = self.ast.consts.scalar(p)
        else {
            return None;
        };
        let target = self.ast.types.pointee(ty)?;
        // A string literal object ([lex.string]/9) and a `std::type_info`
        // object ([expr.typeid]/1) are, like a template parameter object,
        // `const` static-storage objects no declaration names: the splice
        // designates them the same way ([expr.prim.splice]/2.4).
        if let PtrBase::Const(_)
        | PtrBase::StringLit { .. }
        | PtrBase::TypeInfo(_)
        | PtrBase::Temporary(_) = base
        {
            return self.const_object_lvalue(base, offset, target, unions, loc);
        }
        let contracts = std::mem::take(&mut self.contract_ctx);
        let r = self.object_lvalue(base, offset, target, unions, loc);
        self.contract_ctx = contracts;
        r
    }

    /// An lvalue designating an object (or subobject) of type `target` at
    /// byte `offset` of `base`, a static-storage object no declaration
    /// names (`PtrBase::Const`: a `reflect_constant_string` /
    /// `reflect_constant_array` result or a `define_static_array`
    /// element; P3491R3 [meta.reflection.array]). It is a template
    /// parameter object, so `const` ([temp.param]/8). No expression of
    /// the program spells it: the splice is `*p` of the constant pointer
    /// `p` to it (as a pointer template argument into it is substituted,
    /// `templ/nttp.rs`), which the Oven and codegen read as any constant
    /// pointer.
    pub(crate) fn const_object_lvalue(
        &mut self,
        base: PtrBase,
        offset: u64,
        target: QualType,
        unions: UnionPath,
        loc: Loc,
    ) -> Option<ExprId> {
        let q = self.ast.types.qualify(target, kiln_ast::types::Quals::CONST);
        let ty = self.ast.types.pointer_to(q);
        let v = self
            .ast
            .consts
            .push_scalar(Scalar::Pointer {
                ty,
                base,
                offset,
                designated: None,
                past: false,
                unions,
            })
            .ok()?;
        let o = self.builder().opaque_value_of(ty, kiln_ast::expr::ValueCategory::PRValue, loc);
        let c = self.builder().constant_expr(o, Some(v));
        let r = self.act_on_unary(UnaryOp::Deref, c, loc);
        (!self.is_err_expr(r)).then_some(r)
    }

    /// The type of the object object reflection `p` designates (its
    /// interned pointer's pointee), for the internal-error diagnostic.
    pub(crate) fn splice_object_type(&self, p: ConstValueId) -> QualType {
        match self.ast.consts.scalar(p) {
            Some(Scalar::Pointer { ty, .. }) => {
                self.ast.types.pointee(ty).unwrap_or(QualType::ERROR)
            }
            _ => QualType::ERROR,
        }
    }

    /// An lvalue designating the object of type `target` at byte `offset`
    /// of `base`: the variable or template parameter object (the binding,
    /// for a CWG 3135 holding variable's object), then each step to the
    /// subobject, entering each union by the member union path `unions`
    /// names, else by its first member holding the subobject (the
    /// default member, spec/ast.md §9.1 "Union paths"). `None` when
    /// `base` is not a declared object or no subobject of that type lies
    /// at `offset`.
    pub(crate) fn object_lvalue(
        &mut self,
        base: PtrBase,
        offset: u64,
        target: QualType,
        unions: UnionPath,
        loc: Loc,
    ) -> Option<ExprId> {
        let mut cur = match base {
            PtrBase::Decl(d) => self.object_decl_ref(d, loc)?,
            // The object of a CWG 3135 holding variable: its binding.
            PtrBase::Temporary(t) => {
                let b = self.ast.holding_object_binding(t)?;
                let r = self.build_decl_ref(b, loc);
                if self.is_err_expr(r) {
                    return None;
                }
                r
            }
            _ => return None,
        };
        let root = self.ety(cur);
        let mut path = Vec::new();
        let sel = self.ast.consts.union_path(unions).to_vec();
        if !self.subobject_path(root, offset, target, (true, &sel), &mut path, 0) {
            return None;
        }
        for step in path {
            cur = match step {
                Step::Field(f) => {
                    let q = self.ast.types.effective_quals(self.ety(cur));
                    self.field_access(cur, f, q, false, loc)
                }
                Step::Base { derived, base } => {
                    let q = self.ast.types.effective_quals(self.ety(cur));
                    self.object_to_class_as(
                        cur,
                        false,
                        derived,
                        q,
                        (base, None),
                        q,
                        CastKind::UncheckedDerivedToBase,
                    )
                }
                Step::Index(i) => {
                    let st = self.size_type();
                    let idx = self.nttp_int_literal(st, i128::from(i), loc);
                    self.act_on_subscript(cur, idx, loc)
                }
                Step::Part(imag) => {
                    let op = if imag { UnaryOp::Imag } else { UnaryOp::Real };
                    self.real_imag(op, cur, loc)
                }
            };
            if self.is_err_expr(cur) {
                return None;
            }
        }
        Some(cur)
    }

    /// The expression a pointer or reference template argument of type
    /// `ty` designating a subobject (`pty`, `base`, `offset`;
    /// [`Self::is_subobject_ptr`]) is substituted as: the lvalue naming
    /// the subobject (`v.m[i]`), its address unless `ty` is a reference.
    pub(crate) fn subobject_arg_expr(
        &mut self,
        ty: QualType,
        pty: QualType,
        base: PtrBase,
        (offset, unions): (u64, UnionPath),
        loc: Loc,
    ) -> Option<ExprId> {
        let target = self.ast.types.pointee(pty)?;
        let lv = self.object_lvalue(base, offset, target, unions, loc)?;
        if self.ast.types.is_reference(ty) {
            if let Some(pt) = self.ast.types.pointee(ty)
                && !self.ast.types.same_type(self.ety(lv), pt)
            {
                let vc = self.ast.exprs.get(lv).value_category();
                return Some(self.builder().cast(
                    ExprKind::ImplicitCastExpr,
                    CastKind::NoOp,
                    lv,
                    pt,
                    vc,
                    None,
                    loc,
                    ExprFlags::NONE,
                ));
            }
            return Some(lv);
        }
        let a = self.act_on_unary(UnaryOp::AddrOf, lv, loc);
        if self.is_err_expr(a) {
            return None;
        }
        if self.ast.types.canonical(self.ety(a)) == self.ast.types.canonical(ty) {
            Some(a)
        } else {
            crate::conv::implicit_convert(self, a, ty, crate::conv::ConvCtx::Initialization).ok()
        }
    }

    /// Whether pointer/reference value of parameter type `ty` (`pty`, `base`,
    /// `offset`) designates a proper subobject of a declared object rather than
    /// the object itself (or, for a pointer, its first array element, which an
    /// array argument decays to).
    pub(crate) fn is_subobject_ptr(
        &self,
        ty: QualType,
        pty: QualType,
        base: PtrBase,
        offset: u64,
    ) -> bool {
        let d = match base {
            PtrBase::Decl(d) => d,
            PtrBase::Temporary(t) if self.ast.holding_object(t).is_some() => t,
            _ => return false,
        };
        if offset != 0 {
            return true;
        }
        let (Some(target), Some(dt)) = (self.ast.types.pointee(pty), self.ast.decls.get(d).ty())
        else {
            return false;
        };
        let t = &self.ast.types;
        if t.is_void(target) || t.similar(dt, target) {
            return false;
        }
        t.is_reference(ty) || !t.element(dt).is_some_and(|e| t.is_array(dt) && t.similar(e, target))
    }

    /// A reference to the object `d` declares: a variable (as an
    /// id-expression names it) or a template parameter object (of its
    /// `const` type).
    fn object_decl_ref(&mut self, d: DeclId, loc: Loc) -> Option<ExprId> {
        match self.kind_of(d) {
            DeclKind::TemplateParamObject => {
                let q = self.ast.decls.get(d).ty()?;
                Some(self.builder().decl_ref(d, q, loc, None, NonOdrUse::None, ExprFlags::NONE))
            }
            DeclKind::Var | DeclKind::VarTemplateSpecialization => {
                let r = self.build_decl_ref(d, loc);
                (!self.is_err_expr(r)).then_some(r)
            }
            _ => None,
        }
    }

    /// The fields of record `def` with their bit offsets `fields`, in
    /// declaration order, except that a union's member union path `sel`
    /// names comes first.
    fn fields_in_order(&self, def: DeclId, fields: &[u64], sel: &[DeclId]) -> Vec<(DeclId, u64)> {
        let mut members: Vec<(DeclId, u64)> = self
            .ast
            .members(def)
            .filter(|&m| self.kind_of(m) == DeclKind::Field)
            .zip(fields.iter().copied())
            .collect();
        if !sel.is_empty() && self.is_union(def) {
            // A stable sort: the others keep their order.
            members.sort_by_key(|&(f, _)| !sel.contains(&f));
        }
        members
    }

    /// Appends to `path` the steps from an object of type `ty` to its
    /// subobject of type `target` at byte `offset` (nothing when the
    /// object itself is meant). Bases are tried before members, and
    /// members sharing an offset (an empty base, a union's members, a
    /// `[[no_unique_address]]` member) in order, until one holds
    /// `target`; a union's member that `sel` (a union path) names is
    /// tried first. A `complete` object (not a base class subobject) also
    /// holds its virtual bases, at the complete-object offsets the layout
    /// gives them. False when none does.
    fn subobject_path(
        &mut self,
        ty: QualType,
        offset: u64,
        target: QualType,
        (complete, sel): (bool, &[DeclId]),
        path: &mut Vec<Step>,
        depth: u32,
    ) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        if offset == 0 && self.ast.types.similar(ty, target) {
            return true;
        }
        if self.ast.types.is_array(ty) {
            let (Some(elem), Some(len)) =
                (self.ast.types.element(ty), self.ast.types.array_size(ty))
            else {
                return false;
            };
            let Some((stride, _)) = crate::target::size_align(&self.ast, elem, &self.abi) else {
                return false;
            };
            if stride == 0 {
                return false;
            }
            let i = offset / stride;
            if i >= len {
                return false;
            }
            path.push(Step::Index(i));
            if self.subobject_path(elem, offset - i * stride, target, (true, sel), path, depth + 1)
            {
                return true;
            }
            path.pop();
            return false;
        }
        if let Some(elem) = self.ast.types.as_complex(ty) {
            // A complex object is its real part followed by its imaginary
            // part (C23 6.2.5p13), each an lvalue `__real__` / `__imag__`
            // designates; clang takes either as a reference template
            // argument (WP-1743).
            let Some((size, _)) = crate::target::size_align(&self.ast, elem, &self.abi) else {
                return false;
            };
            let imag = match offset {
                0 => false,
                o if o == size && size != 0 => true,
                _ => return false,
            };
            path.push(Step::Part(imag));
            if self.subobject_path(elem, 0, target, (true, sel), path, depth + 1) {
                return true;
            }
            path.pop();
            return false;
        }
        let Some(rec) = self.ast.types.as_record(ty) else { return false };
        let Some(def) = self.ast.definition(rec) else { return false };
        let Some(lay) = kiln_abi::ensure_layout(&mut self.ast, def, &self.abi) else {
            return false;
        };
        let mut bases = lay.bases.to_vec();
        if complete {
            bases.extend(lay.vbases.iter().copied());
        }
        let fields = lay.fields.clone();
        for (b, at) in bases {
            let Some(bdef) = self.ast.definition(b) else { continue };
            let Some(size) =
                kiln_abi::ensure_layout(&mut self.ast, bdef, &self.abi).map(|l| l.nv_size)
            else {
                continue;
            };
            if at > offset || (offset >= at + size && !(offset == at && size == 0)) {
                continue;
            }
            let bt = self.tag_type(bdef);
            path.push(Step::Base { derived: def, base: self.ast.first(b) });
            if self.subobject_path(bt, offset - at, target, (false, sel), path, depth + 1) {
                return true;
            }
            path.pop();
        }
        for (f, bits) in self.fields_in_order(def, &fields, sel) {
            let Some(data) = self.ast.decls.field(f) else { continue };
            if data.bit_width.is_some() || bits % 8 != 0 {
                continue;
            }
            let Some(ft) = self.ast.decls.get(f).ty() else { continue };
            if self.ast.types.is_reference(ft) {
                continue;
            }
            let at = bits / 8;
            let Some((size, _)) = crate::target::size_align(&self.ast, ft, &self.abi) else {
                continue;
            };
            if at > offset || (offset >= at + size && !(offset == at && size == 0)) {
                continue;
            }
            path.push(Step::Field(f));
            if self.subobject_path(ft, offset - at, target, (true, sel), path, depth + 1) {
                return true;
            }
            path.pop();
        }
        false
    }
}
