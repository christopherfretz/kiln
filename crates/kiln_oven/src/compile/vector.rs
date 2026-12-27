//! Constant evaluation of GNU/clang vector operations (WP-173;
//! spec/oven.md "Vectors").
//!
//! A vector object is stored as an array of its lanes (`ty.rs`); a
//! `bool` vector packs one bit per lane (`TyKind::BoolVec`, WP-450): its
//! lanes move with `LoadBits`/`StoreBits` of width 1 and a lane place is
//! `Place::Lane` (KBC `LoadLane`/`StoreLane`). A wide `_BitInt` lane
//! (WP-1742) is memory-class: its register holds the address of a
//! temporary copy of its value (`wide_lane_load`), and the lane
//! operations are the wide ones (`compile/wide.rs`). The
//! operations clang 19's `VectorExprEvaluator` folds are computed lane by
//! lane in registers: each operand vector is evaluated whole (its lanes
//! loaded into registers), then the lanes are combined in order, so the
//! first faulting lane gives the note, as in clang. The result is stored
//! into the destination object (`vec_init`) or kept in registers for an
//! enclosing operation (`vec_regs`); only a vector produced by something
//! else (a call, a list, a compound literal) is materialized.
//!
//! What clang 19 does not fold is rejected as it rejects it: a lane
//! read or write `v[i]` and `__builtin_reduce_*` with the generic note,
//! a vector-condition `?:` and an ext vector element access on an object
//! (a glvalue vector) silently,
//! a bit cast of a vector to a scalar with the generic note.

use kiln_ast::ExprId;
use kiln_ast::expr::{BinaryOp, CastKind, ExprFlags, ExprKind, UnaryOp};

use super::{Access, Compiler, Place, cmp_of, float_code, int_of, int_op, skip_parens};
use crate::kbc::{Op, ak, bi, cmp, int_aux};
use crate::mem::Origin;
use crate::ty::{OTy, TyKind};

impl Compiler<'_> {
    /// The lane type and count of vector type `t`.
    pub(super) fn lanes(&self, t: OTy) -> Option<(OTy, u64)> {
        if !self.o.types.is_vector(self.b.ast(), t) {
            return None;
        }
        match self.kind(t) {
            TyKind::Array { elem, n } | TyKind::BoolVec { elem, n } => Some((elem, n)),
            _ => None,
        }
    }

    /// Whether expression `e` has vector type.
    pub(super) fn is_vector_expr(&mut self, e: ExprId) -> bool {
        let t = self.ety(e);
        self.lanes(t).is_some()
    }

    /// Whether vector prvalue `e` is an operation computed lane-wise here
    /// (rather than by the generic aggregate initialization).
    pub(super) fn vec_op(&self, e: ExprId) -> bool {
        let ast = self.ast();
        let n = ast.exprs.get(e);
        if n.value_category().is_glvalue() {
            return false;
        }
        match n.kind() {
            ExprKind::UnaryOperator => matches!(
                ast.exprs.unary_op(e),
                UnaryOp::Plus | UnaryOp::Minus | UnaryOp::Not | UnaryOp::LNot
            ),
            ExprKind::BinaryOperator => ast.exprs.binary_op(e) != BinaryOp::Cmp,
            ExprKind::ConvertVectorExpr
            | ExprKind::ConditionalOperator
            | ExprKind::ExtVectorElementExpr
            | ExprKind::ShuffleVectorExpr => true,
            k if k.is_cast() => {
                matches!(ast.exprs.cast_kind(e), CastKind::VectorSplat | CastKind::BitCast)
            }
            ExprKind::CallExpr => {
                self.elementwise_call(e).is_some()
                    || matches!(
                        self.direct_builtin(e),
                        Some(
                            kiln_ast::decl::builtin::SHUFFLE
                                | kiln_ast::decl::builtin::ASSOC_BARRIER
                        )
                    )
            }
            _ => false,
        }
    }

    /// The builtin `__builtin_elementwise_abs` / `max` / `min` that call
    /// `e` names directly, if any.
    pub(super) fn elementwise_call(&self, e: ExprId) -> Option<u32> {
        use kiln_ast::decl::builtin as id;
        self.direct_builtin(e).filter(|&b| {
            matches!(
                b,
                id::ELEMENTWISE_ABS
                    | id::ELEMENTWISE_MAX
                    | id::ELEMENTWISE_MIN
                    | id::ELEMENTWISE_ADD_SAT
                    | id::ELEMENTWISE_SUB_SAT
            )
        })
    }

    /// The builtin that call `e` names directly, if any.
    pub(super) fn direct_builtin(&self, e: ExprId) -> Option<u32> {
        let ast = self.ast();
        let mut c = skip_parens(ast, ast.exprs.callee(e));
        while ast.exprs.get(c).kind().is_cast()
            && matches!(
                ast.exprs.cast_kind(c),
                CastKind::FunctionToPointerDecay | CastKind::BuiltinFnToFnPtr
            )
        {
            c = skip_parens(ast, ast.exprs.operand(c));
        }
        if ast.exprs.get(c).kind() != ExprKind::DeclRefExpr {
            return None;
        }
        ast.decls.builtin_id(ast.exprs.decl(c))
    }

    /// `__builtin_elementwise_abs` / `max` / `min` of the canonical
    /// `w`-bit integers `a` (and `b`) into `d` (clang 22
    /// `IntExprEvaluator`: `abs` of the most negative value wraps).
    pub(super) fn int_elementwise(
        &mut self,
        bid: u32,
        w: u32,
        s: bool,
        r: [u32; 2],
        d: u32,
        e: ExprId,
    ) {
        use kiln_ast::decl::builtin as id;
        let [a, b] = r;
        if matches!(bid, id::ELEMENTWISE_ADD_SAT | id::ELEMENTWISE_SUB_SAT) {
            let k = match (bid == id::ELEMENTWISE_ADD_SAT, s) {
                (true, true) => bi::SADD_SAT,
                (true, false) => bi::UADD_SAT,
                (false, true) => bi::SSUB_SAT,
                (false, false) => bi::USUB_SAT,
            };
            let at = self.begin(e);
            let aux = bi::INT_OP | (w | k << 8) << 8;
            self.emit_site(Op::Builtin, aux, &[d, a, b, d, 0, 0], e, at);
            return;
        }
        let aux = int_aux(w as u8, s);
        self.emit(Op::Mov, 0, &[d, a]);
        let (c, other) = if bid == id::ELEMENTWISE_ABS {
            let z = self.reg();
            self.konst(z, 0);
            let c = self.reg();
            self.emit(Op::ICmp, aux | cmp::LT << 9, &[c, a, z]);
            let u = self.reg();
            self.emit_at(Op::INeg, int_aux(w as u8, false), &[u, a], e);
            let n = self.reg();
            self.emit(Op::ICast, w | w << 9 | u32::from(s) << 17, &[n, u]);
            (c, n)
        } else {
            let k = if bid == id::ELEMENTWISE_MAX { cmp::GT } else { cmp::LT };
            let c = self.reg();
            self.emit(Op::ICmp, aux | k << 9, &[c, b, a]);
            (c, b)
        };
        let j = self.jmp_if(c, false);
        self.emit(Op::Mov, 0, &[d, other]);
        self.patch_here(j);
    }

    /// An element-wise builtin call `e` of vector type, lane by lane (as
    /// the scalar forms in `builtin_call`).
    fn vec_elementwise(&mut self, e: ExprId, elem: OTy) -> Vec<u32> {
        use kiln_ast::decl::builtin as id;
        let bid = self.elementwise_call(e).unwrap_or(id::ELEMENTWISE_ABS);
        if self.o.clang_compat < 22 {
            let at = self.begin(e);
            self.trap_loc(at, super::builtins::INVALID.into());
            return Vec::new();
        }
        let ast = self.ast();
        let args: Vec<ExprId> =
            ast.lists.get(ast.exprs.call_args(e)).iter().map(|&x| ExprId::new(x)).collect();
        let Some(&x) = args.first() else { return Vec::new() };
        let k = self.kind(elem);
        if let TyKind::Float(fk) = k {
            if bid != id::ELEMENTWISE_ABS {
                self.trap(e, "");
                return Vec::new();
            }
            let at = self.begin(e);
            let xs = self.vec_regs(x);
            return xs
                .into_iter()
                .map(|a| {
                    let d = self.reg();
                    let aux = bi::FP_OP | (float_code(fk) | bi::FABS << 4) << 8;
                    self.emit_site(Op::Builtin, aux, &[d, a, a, d, 0, 0], e, at);
                    d
                })
                .collect();
        }
        // A vector's lanes are integers, `bool` or floating
        // ([dcl.attr] GNU `vector_size`, `ext_vector_type`: sema checks).
        let xs = self.vec_regs(x);
        let ys = match args.get(1) {
            Some(&y) => self.vec_regs(y),
            None => xs.clone(),
        };
        if self.o.types.wide(elem).is_some() {
            return xs
                .into_iter()
                .zip(ys)
                .map(|(a, b)| self.wide_lane_elementwise(bid, [a, b], elem, e))
                .collect();
        }
        let Some((w, s)) = int_of(k) else { unreachable!("vector lane of kind {k:?}") };
        xs.into_iter()
            .zip(ys)
            .map(|(a, b)| {
                let d = self.reg();
                self.int_elementwise(bid, w, s, [a, b], d, e);
                d
            })
            .collect()
    }

    /// Initializes the vector object of type `ty` at `p` from operation
    /// `e` (`vec_op`).
    pub(super) fn vec_init(&mut self, e: ExprId, p: u32, ty: OTy) {
        if self.lanes(ty).is_none() {
            unreachable!("vec_init of a non-vector type: `init_inner` checks it")
        }
        let n = self.node(e);
        if n.kind().is_cast() && self.ast().exprs.cast_kind(e) == CastKind::BitCast {
            let r = self.reg();
            return self.vec_bitcast(e, r, Some(p));
        }
        if n.kind() == ExprKind::ExtVectorElementExpr {
            // An indeterminate lane is not read: it stays uninitialized
            // in the object, as clang's `APValue` keeps it (a later read
            // of it is the uninitialized read).
            let lanes = self.ext_elt_lanes(e);
            return self.store_some_lanes(p, ty, &lanes, e);
        }
        let regs = self.vec_regs(e);
        self.store_lanes(p, ty, &regs, e);
    }

    /// The address of vector `x`: its object for a glvalue, else a
    /// temporary.
    fn vec_addr(&mut self, x: ExprId) -> u32 {
        if self.node(x).value_category().is_glvalue() {
            self.lv_mem(x, Access::Read)
        } else {
            let t = self.ety(x);
            self.materialize(x, t)
        }
    }

    /// The vector object `x` designates (a glvalue, accessed as `acc`),
    /// else a temporary holding its value.
    pub(super) fn vec_object(&mut self, x: ExprId, acc: Access) -> u32 {
        if self.node(x).value_category().is_glvalue() {
            self.lv_mem(x, acc)
        } else {
            let t = self.ety(x);
            self.materialize(x, t)
        }
    }

    /// Lane `ri` (an index of 64-bit unsigned type: clang 22 converts the
    /// index, so `v[-1]` names element 18446744073709551615) of the
    /// vector at `p`, stepped like an array element with the note at
    /// `base`'s begin.
    pub(super) fn lane_place(&mut self, p: u32, ri: u32, base: ExprId, e: ExprId) -> Place {
        let vty = self.ety(base);
        if let TyKind::BoolVec { .. } = self.kind(vty) {
            // A bit: the bounds are checked at the access (`Op::LoadLane`).
            return Place::Lane { p, idx: ri, vty };
        }
        let ety = self.ety(e);
        let r = self.reg();
        let pc = self.emit_ptr_add(int_aux(64, false), &[r, p, ri, ety.0], e);
        let loc = self.begin(base);
        if let Some(site) = self.o.sites.last_mut().filter(|x| x.pc == pc as u32) {
            site.loc = loc;
        }
        Place::Mem(r)
    }

    /// The lane a one-lane ext vector element access `e` selects.
    pub(super) fn ext_elt_lane(&self, e: ExprId) -> Option<u32> {
        let ast = self.ast();
        let base = ast.exprs.operand(e);
        let mut bt = ast.exprs.get(base).ty();
        if ast.exprs.get(e).has(ExprFlags::ARROW) {
            bt = ast.types.pointee(bt)?;
        }
        let kiln_ast::types::TypeView::Vector { count, .. } = ast.types.canonical_view(bt) else {
            return None;
        };
        let acc = ast.symbols().as_str(ast.exprs.ext_vector_accessor(e));
        match kiln_ast::expr::ext_vector_access(acc, count) {
            kiln_ast::expr::ExtVectorAccess::Lanes { lanes, .. } if lanes.len() == 1 => {
                lanes.first().copied()
            }
            _ => None,
        }
    }

    /// The lanes of the vector of type `vty` at `p`, read with access
    /// kind `akind`. A `bool` vector's lanes are bits: lane `i` is bit
    /// `i % 8` of byte `i / 8` (`ty.rs` `BoolVec`).
    fn load_lanes(&mut self, p: u32, vty: OTy, akind: u32, e: ExprId) -> Vec<u32> {
        let Some((elem, n)) = self.lanes(vty) else { return Vec::new() };
        let bits = matches!(self.kind(vty), TyKind::BoolVec { .. });
        let wide = self.o.types.wide(elem).is_some();
        let es = self.o.types.size(elem);
        let loc = self.begin(e);
        (0..n)
            .map(|i| {
                if wide {
                    // A wide lane: a copy (`wide_lane_load`, a read).
                    let q = self.elem_ptr(p, i * es, e);
                    return self.wide_lane_load(q, elem, e, loc);
                }
                let r = self.reg();
                if bits {
                    let q = self.elem_ptr(p, i / 8, e);
                    let bw = (i % 8) as u32 | 1 << 8;
                    self.emit_site(Op::LoadBits, akind, &[r, q, elem.0, bw], e, loc);
                } else {
                    let q = self.elem_ptr(p, i * es, e);
                    self.emit_site(Op::Load, akind, &[r, q, elem.0], e, loc);
                }
                r
            })
            .collect()
    }

    /// Initializes the lanes of the vector of type `vty` at `p` from
    /// `regs` (a `bool` vector's padding bits are zero).
    fn store_lanes(&mut self, p: u32, vty: OTy, regs: &[u32], e: ExprId) {
        let Some((elem, _)) = self.lanes(vty) else { return };
        let bits = matches!(self.kind(vty), TyKind::BoolVec { .. });
        let es = self.o.types.size(elem);
        for (i, &r) in regs.iter().enumerate() {
            let i = i as u64;
            if bits {
                let q = self.elem_ptr(p, i / 8, e);
                let bw = (i % 8) as u32 | 1 << 8;
                self.emit_at(Op::StoreBits, 1, &[q, r, elem.0, bw], e);
            } else if self.o.types.wide(elem).is_some() {
                let q = self.elem_ptr(p, i * es, e);
                self.wide_lane_store(q, r, elem, e);
            } else {
                let q = self.elem_ptr(p, i * es, e);
                self.emit_at(Op::InitStore, 0, &[q, r, elem.0], e);
            }
        }
    }

    /// The lanes of vector prvalue (or glvalue) `e`, each in a register
    /// (a register may hold several lanes: callers only read them).
    pub(super) fn vec_regs(&mut self, e: ExprId) -> Vec<u32> {
        let e = skip_parens(self.ast(), e);
        let ty = self.ety(e);
        // Every caller passes a vector-typed expression: an operand
        // `lanes` checked, or one sema gives a vector type (the operand
        // of a vector operator, conversion, shuffle, reduction or
        // element-wise builtin, of `__builtin_convertvector`, an arm of a
        // vector `?:`).
        let Some((elem, n)) = self.lanes(ty) else {
            unreachable!("vec_regs of a non-vector {e:?}")
        };
        let node = self.node(e);
        if node.kind().is_cast() {
            let op = self.ast().exprs.operand(e);
            match self.ast().exprs.cast_kind(e) {
                CastKind::LValueToRValue => {
                    let read = self.unsized_enter(op);
                    let p = self.lv_mem(op, Access::Read);
                    self.unsized_read(read, op);
                    return self.load_lanes(p, ty, ak::READ, op);
                }
                CastKind::NoOp if !node.value_category().is_glvalue() => {
                    return self.vec_regs(op);
                }
                _ => {}
            }
        }
        if !self.vec_op(e) {
            let p = self.vec_addr(e);
            return self.load_lanes(p, ty, ak::READ, e);
        }
        match node.kind() {
            ExprKind::UnaryOperator => self.vec_unary(e, elem),
            ExprKind::BinaryOperator => self.vec_binary(e, elem, n),
            ExprKind::ConvertVectorExpr => {
                let x = self.ast().exprs.operand(e);
                let xt = self.ety(x);
                // sema requires a vector source (clang's
                // `err_convertvector_non_vector`).
                let Some((xe, _)) = self.lanes(xt) else {
                    unreachable!("__builtin_convertvector of a non-vector")
                };
                let src = self.vec_regs(x);
                // clang converts a floating lane to a `bool` lane as to a
                // 1-bit unsigned integer: out of range unless in (-1, 2).
                let f_to_b = match (self.kind(xe), self.kind(elem)) {
                    (TyKind::Float(k), TyKind::Bool) => Some(float_code(k) | 1 << 4),
                    _ => None,
                };
                src.into_iter()
                    .map(|r| {
                        let d = self.reg();
                        match f_to_b {
                            Some(aux) => {
                                self.emit_at(Op::FToI, aux, &[d, r], e);
                            }
                            None => self.convert(r, xe, elem, d, e),
                        }
                        d
                    })
                    .collect()
            }
            ExprKind::ConditionalOperator => self.vec_cond(e, n),
            ExprKind::ShuffleVectorExpr => self.vec_shuffle(e),
            ExprKind::ExtVectorElementExpr => self.ext_elt_regs(e),
            // WP-1552: `__builtin_assoc_barrier(v)` is `v`.
            ExprKind::CallExpr
                if self.direct_builtin(e) == Some(kiln_ast::decl::builtin::ASSOC_BARRIER) =>
            {
                let ast = self.ast();
                let x = ast.lists.get(ast.exprs.call_args(e))[0];
                self.vec_regs(ExprId::new(x))
            }
            ExprKind::CallExpr if self.elementwise_call(e).is_none() => self.vec_gcc_shuffle(e),
            ExprKind::CallExpr => self.vec_elementwise(e, elem),
            _ => {
                let op = self.ast().exprs.operand(e);
                if self.ast().exprs.cast_kind(e) == CastKind::VectorSplat {
                    let xt = self.ety(op);
                    let r = self.rv_copy(op);
                    let r = if self.kind(xt) == self.kind(elem) {
                        r
                    } else {
                        let d = self.reg();
                        self.convert(r, xt, elem, d, e);
                        d
                    };
                    return vec![r; n as usize];
                }
                // A bit cast: through a temporary of the result type.
                let d = self.reg();
                self.alloc(d, ty, Origin::Temp(e), false, e);
                let r = self.reg();
                self.vec_bitcast(e, r, Some(d));
                self.load_lanes(d, ty, ak::READ, e)
            }
        }
    }

    /// The lanes selected by prvalue ext-vector element access `e`
    /// (`.x`, `.wzyx`, `.s3`, `.hi`, ...; clang 19 folds these on a
    /// prvalue vector, e.g. a compound literal, but not on an object), for
    /// an operation that reads them: a lane past the end of an odd-sized
    /// vector (`ext_elt_lanes`) is an indeterminate value, and reading it
    /// fails as a read of an uninitialized object does ([expr.const]/10.9;
    /// spec/oven.md "Vectors").
    pub(super) fn ext_elt_regs(&mut self, e: ExprId) -> Vec<u32> {
        let lanes = self.ext_elt_lanes(e);
        if let Some(regs) = lanes.iter().copied().collect::<Option<Vec<u32>>>() {
            return regs;
        }
        // Through a temporary with those lanes left uninitialized: the
        // read of each faults at the first indeterminate one.
        let ty = self.ety(e);
        let t = self.reg();
        self.alloc(t, ty, Origin::Temp(e), false, e);
        if self.lanes(ty).is_some() {
            self.store_some_lanes(t, ty, &lanes, e);
            return self.load_lanes(t, ty, ak::READ, e);
        }
        // One lane (a scalar result), never stored.
        let loc = self.begin(e);
        if self.o.types.wide(ty).is_some() {
            return vec![self.wide_lane_load(t, ty, e, loc)];
        }
        let r = self.reg();
        self.emit_site(Op::Load, ak::READ, &[r, t, ty.0], e, loc);
        vec![r]
    }

    /// The lanes selected by prvalue ext-vector element access `e`, each
    /// a register, or `None` for a lane of `.hi`/`.odd` past the end of
    /// an odd-sized vector (clang lays a 3-lane vector out as 4 lanes: the
    /// lane exists but no value was ever stored to it). A base that is
    /// itself such an access composes with it, so `(v.hi).x` reads only
    /// the lane it names.
    fn ext_elt_lanes(&mut self, e: ExprId) -> Vec<Option<u32>> {
        let ast = self.ast();
        // sema makes `p->x` an lvalue, so a prvalue access is `.` on a
        // prvalue vector.
        debug_assert!(!ast.exprs.get(e).has(ExprFlags::ARROW), "prvalue `->` vector access");
        let base = skip_parens(ast, ast.exprs.operand(e));
        let bt = self.ety(base);
        let count = self.lanes(bt).map_or(0, |(_, n)| u32::try_from(n).unwrap_or(0));
        let ast = self.ast();
        let acc = ast.symbols().as_str(ast.exprs.ext_vector_accessor(e));
        // sema builds the node only for a valid accessor (`Illegal` and
        // `Exceeds` are diagnosed and recovered from, `vector_ops.rs`).
        let kiln_ast::expr::ExtVectorAccess::Lanes { lanes, .. } =
            kiln_ast::expr::ext_vector_access(acc, count)
        else {
            unreachable!("ext vector element access with an invalid accessor")
        };
        let nested = self.node(base).kind() == ExprKind::ExtVectorElementExpr
            && !self.node(base).value_category().is_glvalue();
        let src: Vec<Option<u32>> = if nested {
            self.ext_elt_lanes(base)
        } else {
            self.vec_regs(base).into_iter().map(Some).collect()
        };
        lanes.iter().map(|&l| src.get(l as usize).copied().flatten()).collect()
    }

    /// Initializes the lanes of the vector of type `vty` at `p` from
    /// `regs`, leaving a `None` lane uninitialized.
    fn store_some_lanes(&mut self, p: u32, vty: OTy, regs: &[Option<u32>], e: ExprId) {
        let Some((elem, _)) = self.lanes(vty) else { return };
        let es = self.o.types.size(elem);
        for (i, r) in regs.iter().enumerate() {
            if let Some(r) = *r {
                let q = self.elem_ptr(p, i as u64 * es, e);
                if self.o.types.wide(elem).is_some() {
                    self.wide_lane_store(q, r, elem, e);
                } else {
                    self.emit_at(Op::InitStore, 0, &[q, r, elem.0], e);
                }
            }
        }
    }

    /// A discarded-value vector operation `e`: evaluated for its effects
    /// (an ext vector element access does not read an indeterminate lane
    /// it selects).
    pub(super) fn vec_effect(&mut self, e: ExprId) {
        let e = skip_parens(self.ast(), e);
        if self.node(e).kind() == ExprKind::ExtVectorElementExpr {
            let _ = self.ext_elt_lanes(e);
        } else {
            let _ = self.vec_regs(e);
        }
    }

    /// `__builtin_shufflevector(a, b, i...)` with folded indices (clang
    /// `ExprConstant` `evalShuffleGeneric`): lane `k` of the result is
    /// lane `i_k` of `a` followed by `b`; a `-1` (poison) lane is not a
    /// constant (clang's `err_` note, printed as an error, at the
    /// builtin; `Note::is_error`).
    fn vec_shuffle(&mut self, e: ExprId) -> Vec<u32> {
        let ast = self.ast();
        let subs: Vec<ExprId> = ast.lists.iter(ast.exprs.shuffle_subs(e)).collect();
        // sema folds the mask (empty for the unary form) once nothing is
        // dependent, and requires two operands (`act_on_shufflevector`). A
        // value-dependent mask is in a template's pattern, which a fold
        // (codegen's prepass) may try: it has no value, silently.
        let Some(mask) = ast.exprs.shuffle_mask(e, &ast.lists).map(<[u32]>::to_vec) else {
            self.trap(e, "");
            return Vec::new();
        };
        let (Some(&x), Some(&y)) = (subs.first(), subs.get(1)) else {
            unreachable!("__builtin_shufflevector with fewer than two operands")
        };
        if subs.len() == 2 {
            // The unary form with a vector mask: clang 19 crashes
            // evaluating it; kiln reports the generic note.
            self.throw_invalid(e);
            return Vec::new();
        }
        let mut lanes = self.vec_regs(x);
        lanes.extend(self.vec_regs(y));
        let mut out = Vec::with_capacity(mask.len());
        for (k, &w) in mask.iter().enumerate() {
            match lanes.get(w as usize) {
                Some(&r) => out.push(r),
                None => {
                    self.trap(
                        e,
                        &format!(
                            "index for __builtin_shufflevector not within the bounds of the \
                             input vectors; index of -1 found at position {k} is not permitted \
                             in a constexpr context"
                        ),
                    );
                    out.push(lanes.first().copied().unwrap_or_else(|| self.reg()));
                }
            }
        }
        out
    }

    /// GCC's `__builtin_shuffle(a[, b], mask)` (WP-1548; GCC folds a
    /// `VEC_PERM_EXPR` of constants): lane `k` is lane `mask[k] mod t` of
    /// `a` then `b` (`t` lanes in all), read from the operands' objects
    /// at the reduced index.
    fn vec_gcc_shuffle(&mut self, e: ExprId) -> Vec<u32> {
        let ast = self.ast();
        let args: Vec<ExprId> =
            ast.lists.get(ast.exprs.call_args(e)).iter().map(|&x| ExprId::new(x)).collect();
        // sema (`builtin_shuffle`) requires two or three arguments, vector
        // operands and an integer vector mask.
        let (Some(&a), Some(&m)) = (args.first(), args.last()) else {
            unreachable!("__builtin_shuffle without arguments")
        };
        let b = (args.len() == 3).then(|| args[1]);
        let (vt, mty) = (self.ety(a), self.ety(m));
        let (Some((elem, n)), Some((me, _))) = (self.lanes(vt), self.lanes(mty)) else {
            unreachable!("__builtin_shuffle of a non-vector")
        };
        let Some((w, _)) = int_of(self.kind(me)) else {
            unreachable!("__builtin_shuffle with a non-integer mask")
        };
        let ia = int_aux(w as u8, false);
        let pa = self.vec_addr(a);
        let pb = b.map(|b| self.vec_addr(b));
        let mask = self.vec_regs(m);
        let t = if pb.is_some() { 2 * n } else { n };
        let loc = self.begin(e);
        let kt = self.reg();
        let kn = self.reg();
        if t.is_power_of_two() {
            self.konst(kt, u128::from(t - 1));
        } else {
            self.konst(kt, u128::from(t));
        }
        self.konst(kn, u128::from(n));
        let mut out = Vec::with_capacity(mask.len());
        for &mk in &mask {
            let idx = self.reg();
            let op = if t.is_power_of_two() { Op::IAnd } else { Op::IRem };
            self.emit(op, ia, &[idx, mk, kt]);
            let d = self.reg();
            out.push(d);
            let mark = self.next;
            let wide = self.o.types.wide(elem).is_some();
            let load = |s: &mut Self, p: u32, i: u32| {
                let q = s.reg();
                s.emit_ptr_add(ia, &[q, p, i, elem.0], e);
                let r = if wide {
                    s.wide_lane_load(q, elem, e, loc)
                } else {
                    let r = s.reg();
                    s.emit_site(Op::Load, ak::READ, &[r, q, elem.0], e, loc);
                    r
                };
                s.emit(Op::Mov, 0, &[d, r]);
            };
            let Some(pb) = pb else {
                load(self, pa, idx);
                self.next = mark;
                continue;
            };
            let c = self.reg();
            self.emit(Op::ICmp, ia | cmp::LT << 9, &[c, idx, kn]);
            let j = self.jmp_if(c, false);
            load(self, pa, idx);
            let end = self.jmp();
            self.patch_here(j);
            let hi = self.reg();
            self.emit(Op::ISub, ia, &[hi, idx, kn]);
            load(self, pb, hi);
            self.patch_here(end);
            self.next = mark;
        }
        out
    }

    /// The lanes of operand `x` of an operation on `n` lanes: a scalar
    /// operand gives every lane.
    fn vec_or_scalar(&mut self, x: ExprId, n: u64) -> (Vec<u32>, OTy) {
        let t = self.ety(x);
        match self.lanes(t) {
            Some((elem, _)) => (self.vec_regs(x), elem),
            None => {
                let r = self.rv_copy(x);
                (vec![r; n as usize], t)
            }
        }
    }

    /// The comparison result `c` (a `bool` register) as a lane of
    /// signed integer type `elem`: all ones when true (a `bool` lane is
    /// `c` itself). Never a wide `_BitInt`: sema gives a comparison of
    /// wide lanes narrow ones.
    fn lane_mask(&mut self, c: u32, elem: OTy, e: ExprId) -> u32 {
        if self.kind(elem) == TyKind::Bool {
            return c;
        }
        let (w, _) = int_of(self.kind(elem)).unwrap_or((32, true));
        let i = self.reg();
        self.emit(Op::ICast, 1 | w << 9 | 1 << 17, &[i, c]);
        let d = self.reg();
        self.emit_at(Op::INeg, int_aux(w as u8, true), &[d, i], e);
        d
    }

    /// Whether lane `r` of type `t` is nonzero, as a `bool` register.
    fn lane_truth(&mut self, r: u32, t: OTy, e: ExprId) -> u32 {
        let d = self.reg();
        match self.kind(t) {
            TyKind::Float(k) => {
                self.emit(Op::FToBool, float_code(k), &[d, r]);
            }
            TyKind::WideInt { .. } => self.wide_lane_truth(d, r, t, e),
            k => {
                let (w, _) = int_of(k).unwrap_or((32, true));
                self.emit(Op::ToBool, w, &[d, r]);
            }
        }
        d
    }

    fn vec_unary(&mut self, e: ExprId, elem: OTy) -> Vec<u32> {
        let op = self.ast().exprs.unary_op(e);
        let x = self.ast().exprs.operand(e);
        if op == UnaryOp::Plus {
            return self.vec_regs(x);
        }
        let xt = self.ety(x);
        let xe = self.lanes(xt).map_or(elem, |l| l.0);
        let src = self.vec_regs(x);
        src.into_iter()
            .map(|r| {
                let d = self.reg();
                match (op, self.kind(xe)) {
                    (UnaryOp::Minus | UnaryOp::Not, TyKind::WideInt { .. }) => {
                        return self.wide_lane_unary(op == UnaryOp::Minus, r, xe, e);
                    }
                    (UnaryOp::Minus, TyKind::Float(k)) => {
                        self.emit(Op::FNeg, float_code(k), &[d, r]);
                    }
                    (UnaryOp::Minus, k) => {
                        // clang 19 negates an integer lane with wrapping
                        // (`APSInt` negation, no overflow check).
                        let (w, s) = int_of(k).unwrap_or((32, true));
                        let u = self.reg();
                        self.emit_at(Op::INeg, int_aux(w as u8, false), &[u, r], e);
                        self.emit(Op::ICast, w | w << 9 | u32::from(s) << 17, &[d, u]);
                    }
                    (UnaryOp::Not, k) => {
                        let (w, s) = int_of(k).unwrap_or((32, true));
                        self.emit(Op::INot, int_aux(w as u8, s), &[d, r]);
                    }
                    _ => {
                        // `!`: the lane compared equal to zero.
                        let t = self.lane_truth(r, xe, e);
                        self.emit(Op::LNot, 0, &[d, t]);
                        return self.lane_mask(d, elem, e);
                    }
                }
                d
            })
            .collect()
    }

    fn vec_binary(&mut self, e: ExprId, elem: OTy, n: u64) -> Vec<u32> {
        let op = self.ast().exprs.binary_op(e);
        let [a, b] = self.ast().exprs.operands(e);
        if op == BinaryOp::Comma {
            self.effect(a);
            return self.vec_regs(b);
        }
        if op == BinaryOp::Assign || op.is_compound_assignment() {
            // A C assignment is a prvalue ([C23 6.5.17.1]/3; kiln's AST
            // makes it an lvalue as in C++, so this is defensive): the
            // stored value, read back.
            let ty = self.ety(a);
            let place = if op == BinaryOp::Assign {
                self.vec_assign(e, ty)
            } else {
                self.vec_compound_assign(e, ty)
            };
            let Place::Mem(p) = place else { unreachable!("vector assignment place") };
            return self.load_lanes(p, ty, ak::READ, e);
        }
        let (la, ae) = self.vec_or_scalar(a, n);
        let (lb, be) = self.vec_or_scalar(b, n);
        let kinds = (self.kind(ae), self.kind(be));
        let mut out = Vec::with_capacity(la.len());
        for (&ra, &rb) in la.iter().zip(&lb) {
            let d = self.reg();
            if let Some(c) = cmp_of(op) {
                if self.o.types.wide(ae).is_some() {
                    self.wide_lane_cmp(c, d, [ra, rb], ae, e);
                } else {
                    self.compare(e, kinds, c, d, ra, rb);
                }
                out.push(self.lane_mask(d, elem, e));
            } else if matches!(op, BinaryOp::LAnd | BinaryOp::LOr) {
                // Element-wise, without short-circuit.
                let ta = self.lane_truth(ra, ae, e);
                let tb = self.lane_truth(rb, be, e);
                // clang 19 gives a true lane the value 1 here (not -1 as
                // at run time, spec/oven.md "Vectors").
                let o = if op == BinaryOp::LAnd { Op::IAnd } else { Op::IOr };
                self.emit(o, int_aux(8, false), &[d, ta, tb]);
                let (w, _) = int_of(self.kind(elem)).unwrap_or((32, true));
                let r = self.reg();
                self.emit(Op::ICast, 8 | w << 9 | 1 << 17, &[r, d]);
                out.push(r);
            } else {
                // `vec_op` leaves out `<=>` ([expr.spaceship]: no vector
                // operands), and `.*`/`->*` designate a glvalue (or a
                // member function): the rest are arithmetic.
                let Some(iop) = int_op(op) else { unreachable!("vector binary operator {op:?}") };
                self.arith(iop, elem, be, d, ra, rb, e);
                out.push(d);
            }
        }
        out
    }

    /// `__builtin_reduce_*(x)` of an integer vector into `dst` (clang 22
    /// `ExprConstant` `VisitBuiltinCallExpr`): the lanes combined in
    /// order, `add`/`mul` with the overflow note at the call; a floating
    /// vector is not folded, silently.
    pub(super) fn vec_reduce(&mut self, e: ExprId, bid: u32, x: ExprId, dst: u32) {
        use kiln_ast::decl::builtin as id;
        let xt = self.ety(x);
        // sema requires a vector argument (`builtin_reduce`); one of wide
        // lanes has a wide result (`wide_reduce`).
        let Some((elem, _)) = self.lanes(xt) else {
            unreachable!("__builtin_reduce_* of a non-vector")
        };
        if !matches!(self.kind(elem), TyKind::Int { .. } | TyKind::Bool) {
            return self.trap(e, "");
        }
        let lanes = self.vec_regs(x);
        let Some((&first, rest)) = lanes.split_first() else { return };
        self.emit(Op::Mov, 0, &[dst, first]);
        let (w, s) = int_of(self.kind(elem)).unwrap_or((32, true));
        for &r in rest {
            match bid {
                id::REDUCE_MIN | id::REDUCE_MAX => {
                    // `dst = r` when `r` orders before (min) / after (max).
                    let c = if bid == id::REDUCE_MIN { cmp::LT } else { cmp::GT };
                    let t = self.reg();
                    self.emit(Op::ICmp, int_aux(w as u8, s) | c << 9, &[t, r, dst]);
                    let j = self.jmp_if(t, false);
                    self.emit(Op::Mov, 0, &[dst, r]);
                    self.patch_here(j);
                }
                _ => {
                    let iop = match bid {
                        id::REDUCE_ADD => Op::IAdd,
                        id::REDUCE_MUL => Op::IMul,
                        id::REDUCE_AND => Op::IAnd,
                        id::REDUCE_OR => Op::IOr,
                        _ => Op::IXor,
                    };
                    let d = self.reg();
                    let begin = self.begin(e);
                    self.emit_site(iop, int_aux(w as u8, s), &[d, dst, r], e, begin);
                    self.emit(Op::Mov, 0, &[dst, d]);
                }
            }
        }
    }

    /// `c ? t : f` of vector type: the scalar-condition form selects an
    /// operand; clang 19 does not fold the element-wise form.
    fn vec_cond(&mut self, e: ExprId, n: u64) -> Vec<u32> {
        let c = ExprId::new(self.node(e).a());
        if self.is_vector_expr(c) {
            // clang 19 fails silently: no note, no call stack.
            self.trap(e, "");
            return Vec::new();
        }
        let rc = self.rv(c);
        let out: Vec<u32> = (0..n).map(|_| self.reg()).collect();
        let [t, f] = self.ast().exprs.cond_arms(e);
        let j = self.jmp_if(rc, false);
        let m = self.next;
        self.vec_select(t, &out);
        self.next = m;
        let end = self.jmp();
        self.patch_here(j);
        self.vec_select(f, &out);
        self.next = m;
        self.patch_here(end);
        out
    }

    fn vec_select(&mut self, x: ExprId, out: &[u32]) {
        let regs = self.vec_regs(x);
        for (&d, &r) in out.iter().zip(&regs) {
            self.emit(Op::Mov, 0, &[d, r]);
        }
    }

    /// A bit cast `e` (`CastKind::BitCast`) to or from a vector type:
    /// into the object `mem` points to when given, else as the scalar
    /// value in `dst`.
    pub(super) fn vec_bitcast(&mut self, e: ExprId, dst: u32, mem: Option<u32>) {
        let x = self.ast().exprs.operand(e);
        let (ts, td) = (self.ety(x), self.ety(e));
        let src = if self.node(x).value_category().is_glvalue() {
            self.lv_mem(x, Access::Read)
        } else if self.o.types.is_aggregate(ts) {
            self.materialize(x, ts)
        } else {
            let r = self.rv(x);
            let p = self.reg();
            self.alloc(p, ts, Origin::Temp(e), false, e);
            self.emit_at(Op::InitStore, 0, &[p, r, ts.0], e);
            p
        };
        let loc = self.begin(e);
        if let Some(m) = self.bit_cast_unsupported(ts).or_else(|| self.bit_cast_unsupported(td)) {
            return self.trap_loc(loc, m);
        }
        let (b, sub) = mem.map_or((src, 0), |p| (p, bi::TO_MEM));
        self.emit_site(
            Op::Builtin,
            bi::BIT_CAST | sub << 8,
            &[dst, src, b, src, ts.0, td.0],
            e,
            loc,
        );
    }

    /// `a = b` of vector type: the right operand first, then a copy.
    pub(super) fn vec_assign(&mut self, e: ExprId, ty: OTy) -> Place {
        let [a, b] = self.ast().exprs.operands(e);
        let src = self.vec_addr(b);
        let saved = self.rmw_loc.replace(self.node(e).loc());
        let dstp = self.lv_mem(a, Access::Write);
        self.rmw_loc = saved;
        self.emit_at(Op::Copy, 0, &[dstp, src, ty.0], e);
        Place::Mem(dstp)
    }

    /// Compound assignment `e` of vector type, lane-wise; the new value
    /// is copied over the object.
    pub(super) fn vec_compound_assign(&mut self, e: ExprId, ty: OTy) -> Place {
        let ast = self.ast();
        let x = *ast.exprs.compound_assign(e);
        let op = ast.exprs.binary_op(e);
        let lhs = ExprId::new(self.node(e).a());
        // Both callers pass the vector type of the left operand.
        let Some((elem, n)) = self.lanes(ty) else {
            unreachable!("vector compound assignment type")
        };
        // Every compound assignment operator has its arithmetic operator.
        let Some(iop) = int_op(op) else { unreachable!("compound assignment {op:?}") };
        // [expr.assign]/1: the right operand is sequenced first.
        let (rb, be) = self.vec_or_scalar(x.rhs, n);
        // A vector object is memory-class (an array or a `bool` lane
        // pack: never a register local, a bit-field or a lane).
        let place = self.lv_rmw(lhs, e);
        let Place::Mem(p) = place else { unreachable!("vector lvalue not in memory: {place:?}") };
        let old = self.load_lanes(p, ty, ak::COMPOUND, e);
        let new: Vec<u32> = old
            .iter()
            .zip(&rb)
            .map(|(&ra, &rb)| {
                let d = self.reg();
                self.arith(iop, elem, be, d, ra, rb, e);
                d
            })
            .collect();
        let t = self.reg();
        self.alloc(t, ty, Origin::Temp(e), false, e);
        self.store_lanes(t, ty, &new, e);
        self.emit_at(Op::Copy, 0, &[p, t, ty.0], e);
        Place::Mem(p)
    }
}
