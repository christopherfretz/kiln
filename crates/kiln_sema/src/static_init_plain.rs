//! The plain grade of an unmarked constant
//! (spec/ast.md §25.8, WP-5787): a walk over the variable's initializer
//! that knows a closed list of forms and answers "no promise" for
//! everything else. It runs only while the unit records the
//! static-initialization facts ([`Sema::record_static_init_facts`]).
//!
//! The walk evaluates nothing in the Oven: what one compiler can evaluate
//! says nothing about another one. It computes integers itself, node by
//! node, because the promise needs every step to fit its type and not
//! only the final value. The Oven's cost of the evaluation is no
//! substitute: a constant whose own initializer made a call reads as no
//! calls.

use kiln_ast::attr::UnitEffects;
use kiln_ast::consts::Scalar;
use kiln_ast::decl::{DeclFlags, DeclKind, TlsKind, VarEvalState};
use kiln_ast::expr::{BinaryOp, CastKind, ExprKind, TraitKind, UnaryOp};
use kiln_ast::lambda::CaptureDefault;
use kiln_ast::static_init::{NotPlain, StaticInit, StaticPlain};
use kiln_ast::templates::{SpecKind, is_template_kind};
use kiln_ast::types::{BuiltinType, TypeOfOperand, TypeView};
use kiln_ast::{ConstValueId, DeclId, ExprId, QualType};
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;
use crate::constfold::{fits, int_info};

/// Nested expressions of one initializer beyond which the walk gives no
/// promise. It counts from the variable, so the answer does not depend on
/// which variable is asked about first.
const MAX_DEPTH: u32 = 256;

/// The value of an expression on the closed list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Val {
    /// An integer, a character, a `bool` or an enumerator.
    Int(i128),
    /// An address, a null pointer, a zero or an aggregate.
    Other,
}

/// Why an expression is not on the closed list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Why {
    /// The recorded reason.
    Not(NotPlain),
    /// A floating literal, operation or conversion:
    /// [`NotPlain::NonFinite`] or [`NotPlain::Other`] by the variable's
    /// value.
    Floating,
    /// It reads a constant that has no answer yet ([`PlainMemo::needs`]).
    Pending,
}

type Answer = Result<Val, Why>;

const OTHER: Answer = Err(Why::Not(NotPlain::Other));
const OVERFLOW: Answer = Err(Why::Not(NotPlain::Overflow));

/// The answers of one unit's variables, by first declaration.
#[derive(Default)]
pub(crate) struct PlainMemo {
    done: FxHashMap<DeclId, Answer>,
    /// By initializer holder, the declaration whose location the mark uses.
    late: FxHashMap<DeclId, bool>,
    /// The variables whose walk has begun: a read of one without an answer
    /// is a cycle.
    begun: FxHashSet<DeclId>,
    /// The constants the running walk read that have no answer yet.
    needs: Vec<DeclId>,
}

impl PlainMemo {
    /// A read can ask for the mark before the variable's own fact is
    /// recorded. Both use the same initializer and points of instantiation
    /// during this pass. Walk the computed constants just once per holder.
    pub(crate) fn decided_late(
        &mut self,
        sema: &mut Sema<'_, '_>,
        holder: DeclId,
        e: ExprId,
    ) -> bool {
        *self.late.entry(holder).or_insert_with(|| sema.decided_late(holder, e))
    }
}

impl Sema<'_, '_> {
    /// The plain answer of the variable whose initializer is on
    /// declaration `holder`, whose initialization is `init` with the
    /// constant or folded value `value`.
    pub(crate) fn static_plain(
        &mut self,
        holder: DeclId,
        init: StaticInit,
        value: Option<ConstValueId>,
        memo: &mut PlainMemo,
    ) -> StaticPlain {
        let first = self.ast.first(holder);
        let why = match self.plain_answer(first, memo) {
            Ok(v) if init == StaticInit::Constant => {
                if self.is_plain_value(v, value) {
                    return StaticPlain::Yes;
                }
                // The record being made can supply a value the walk
                // did not yet have. Later readers must see the refusal.
                memo.done.insert(first, OTHER);
                NotPlain::Other
            }
            Err(Why::Not(why)) => why,
            Err(Why::Floating) if value.is_some_and(|c| self.is_non_finite(c)) => {
                NotPlain::NonFinite
            }
            Ok(_) | Err(Why::Floating | Why::Pending) => NotPlain::Other,
        };
        StaticPlain::No(why)
    }

    /// Whether the walk's value `v` is the variable's recorded `value`.
    fn is_plain_value(&mut self, v: Val, value: Option<ConstValueId>) -> bool {
        let (Val::Int(v), Some(c)) = (v, value) else { return true };
        let recorded = self.const_int(c);
        if recorded.is_some_and(|r| r != v) {
            self.ast.note_static_plain_mismatch();
        }
        recorded == Some(v)
    }

    /// Whether constant `c` is a floating infinity or NaN.
    fn is_non_finite(&self, c: ConstValueId) -> bool {
        match self.ast.consts.scalar(c) {
            Some(Scalar::Float { kind, bits, .. }) => kiln_ast::consts::is_non_finite(kind, bits),
            _ => false,
        }
    }

    /// The answer of variable `v` (a first declaration). The constants it
    /// reads are answered first, on a list of their own and not by
    /// recursion, so a chain of constants has no length limit and the
    /// answer does not depend on where the chain is entered.
    fn plain_answer(&mut self, v: DeclId, memo: &mut PlainMemo) -> Answer {
        let mut stack = vec![v];
        while let Some(&x) = stack.last() {
            if memo.done.contains_key(&x) {
                stack.pop();
                continue;
            }
            memo.begun.insert(x);
            memo.needs.clear();
            let a = self.plain_variable(x, memo);
            if a == Err(Why::Pending) {
                stack.append(&mut memo.needs);
                continue;
            }
            memo.done.insert(x, a);
            stack.pop();
        }
        memo.done.get(&v).copied().unwrap_or(OTHER)
    }

    /// Walks the initializer of variable `v`.
    fn plain_variable(&mut self, v: DeclId, memo: &mut PlainMemo) -> Answer {
        let holder = self.init_holder(v).unwrap_or(v);
        let n = self.ast.decls.get(holder);
        let (invalid, ty) = (n.has(DeclFlags::INVALID), n.ty());
        let (Some(var), Some(ty)) = (self.ast.decls.var(holder), ty) else { return OTHER };
        let (init, tls, state) = (var.init, var.spec.tls(), var.eval.state());
        // A reference's initializer is a glvalue: not on the list.
        if invalid || tls != TlsKind::None {
            return OTHER;
        }
        self.plain_bounds(ty, true, holder, 0, memo)?;
        let Some(e) = init else {
            // Zero-initialization only. A variable read back from a module
            // image can have a value and no initializer.
            return match state {
                VarEvalState::NotEvaluated => self.plain_zero(ty),
                _ => OTHER,
            };
        };
        if self.expr_is_value_dependent(e) || memo.decided_late(self, holder, e) {
            return OTHER;
        }
        if self.ast.exprs.get(e).kind() == ExprKind::LambdaExpr {
            let l = self.ast.exprs.lambda(e);
            let bare = l.default == CaptureDefault::None && l.captures.is_empty();
            return if bare { Ok(Val::Other) } else { OTHER };
        }
        let value = self.plain_walk(e, holder, 0, memo)?;
        // A reader can reach this constant before its own fact is made.
        // Check the value already available from semantic analysis too.
        if let Some(VarEvalState::Value(c)) = self.ast.var_eval_state(holder)
            && !self.is_plain_value(value, Some(c))
        {
            return OTHER;
        }
        Ok(value)
    }

    /// The declaration of variable `v`'s entity that holds its initializer.
    fn init_holder(&self, v: DeclId) -> Option<DeclId> {
        self.ast.redecls_of(v).find(|&r| self.ast.decls.var(r).is_some_and(|x| x.init.is_some()))
    }

    /// Zero-initialization of an object of type `ty`: a scalar, or an array
    /// of them.
    fn plain_zero(&self, ty: QualType) -> Answer {
        let mut t = ty;
        while self.ast.types.array_size(t).is_some() {
            let Some(elem) = self.ast.types.element(t) else { return OTHER };
            t = elem;
        }
        let array = t != ty;
        match self.ast.types.canonical_view(t) {
            TypeView::Builtin(b)
                if !(b.is_integral() || b.is_floating() || b == BuiltinType::NullPtr) =>
            {
                OTHER
            }
            TypeView::Builtin(_)
            | TypeView::Pointer(_)
            | TypeView::MemberPointer { .. }
            | TypeView::Enum(_) => Ok(match self.plain_int_type(t) {
                Some(_) if !array => Val::Int(0),
                _ => Val::Other,
            }),
            _ => OTHER,
        }
    }

    /// The width and signedness of `ty` if it is a standard integer type,
    /// `bool`, a character type or an enumeration.
    fn plain_int_type(&self, ty: QualType) -> Option<(u32, bool)> {
        match self.ast.types.canonical_view(ty) {
            TypeView::Builtin(_) | TypeView::Enum(_) => int_info(&self.ast, ty),
            _ => None,
        }
    }

    /// Integer `v` as a value of type `ty`: `misfit` when it does not fit.
    fn plain_int(&self, v: i128, ty: QualType, misfit: Answer) -> Answer {
        match self.plain_int_type(ty) {
            Some((_, false)) if v < 0 => misfit,
            Some((width, signed)) if fits(v, width, signed) => Ok(Val::Int(v)),
            Some(_) => misfit,
            None => OTHER,
        }
    }

    /// Walks prvalue `e` in the initializer held by declaration `reader`.
    fn plain_walk(
        &mut self,
        e: ExprId,
        reader: DeclId,
        depth: u32,
        memo: &mut PlainMemo,
    ) -> Answer {
        let n = *self.ast.exprs.get(e);
        if depth >= MAX_DEPTH || n.value_category().is_glvalue() {
            return OTHER;
        }
        let depth = depth + 1;
        let ty = n.ty();
        let floating = self.ast.types.is_floating(ty);
        match n.kind() {
            ExprKind::ParenExpr | ExprKind::ConstantExpr => {
                self.plain_walk(self.ast.exprs.operand(e), reader, depth, memo)
            }
            ExprKind::SubstNonTypeTemplateParmExpr => {
                self.plain_walk(self.ast.exprs.subst_replacement(e), reader, depth, memo)
            }
            ExprKind::IntegerLiteral => {
                let v = match self.ast.exprs.int_value(e) {
                    Some(v) => Some(i128::from(v)),
                    None => self.ast.exprs.literal_const(e).and_then(|c| self.const_int(c)),
                };
                v.map_or(OTHER, |v| self.plain_int(v, ty, OTHER))
            }
            ExprKind::CharacterLiteral => self.plain_character(e, ty),
            ExprKind::CXXBoolLiteralExpr => Ok(Val::Int(i128::from(self.ast.exprs.bool_value(e)))),
            ExprKind::CXXNullPtrLiteralExpr => Ok(Val::Other),
            ExprKind::ImplicitValueInitExpr => self.plain_zero(ty),
            ExprKind::DeclRefExpr => {
                let value = self.ast.decls.enumerator(self.ast.exprs.decl(e)).and_then(|x| x.value);
                let v = value.and_then(|c| self.const_int(c));
                v.map_or(OTHER, |v| self.plain_int(v, ty, OTHER))
            }
            ExprKind::UnaryExprOrTypeTraitExpr => self.plain_trait(e, ty, reader, depth, memo),
            // The operands' reason comes first; the operation has none of
            // its own but its value.
            ExprKind::UnaryOperator if floating => {
                self.plain_floating(&[self.ast.exprs.operand(e)], reader, depth, memo)
            }
            ExprKind::BinaryOperator if floating => {
                self.plain_floating(&self.ast.exprs.operands(e), reader, depth, memo)
            }
            k if floating && k.is_cast() => {
                self.plain_floating(&[self.ast.exprs.operand(e)], reader, depth, memo)
            }
            ExprKind::FloatingLiteral => Err(Why::Floating),
            ExprKind::UnaryOperator => self.plain_unary(e, ty, reader, depth, memo),
            ExprKind::BinaryOperator => self.plain_binary(e, ty, reader, depth, memo),
            ExprKind::ImplicitCastExpr => self.plain_conversion(e, ty, reader, depth, memo),
            ExprKind::InitListExpr => self.plain_list(e, ty, reader, depth, memo),
            ExprKind::CallExpr => {
                let builtin = kiln_ast::side_effects::callee_decl(&self.ast, e)
                    .is_some_and(|f| self.ast.decls.builtin_id(f).is_some());
                if builtin { Err(Why::Not(NotPlain::BuiltinCall)) } else { OTHER }
            }
            _ => OTHER,
        }
    }

    /// A character literal of one character.
    fn plain_character(&self, e: ExprId, ty: QualType) -> Answer {
        // An ordinary literal of several characters has type `int`
        // ([lex.ccon]/1), with an implementation-defined value.
        if matches!(self.ast.types.canonical_view(ty), TypeView::Builtin(BuiltinType::Int)) {
            return OTHER;
        }
        let Some((width, signed)) = self.plain_int_type(ty) else { return OTHER };
        // The literal keeps its code unit's bits.
        let v = i128::from(self.ast.exprs.char_value(e));
        Ok(Val::Int(crate::constfold::wrap(v, width, signed)))
    }

    /// `sizeof` of a type or expression, `alignof` of a type.
    fn plain_trait(
        &mut self,
        e: ExprId,
        ty: QualType,
        reader: DeclId,
        depth: u32,
        memo: &mut PlainMemo,
    ) -> Answer {
        let named = self.ast.exprs.trait_type_arg(e);
        let kind = self.ast.exprs.trait_kind(e);
        let operand = match (kind, named) {
            (TraitKind::SizeOf | TraitKind::AlignOf, Some(t)) => {
                self.plain_bounds(t, false, reader, depth, memo)?;
                t
            }
            (TraitKind::SizeOf, None) => {
                let Some(x) = self.ast.exprs.first_child(e, &self.ast.lists) else { return OTHER };
                let t = self.ast.exprs.get(x).ty();
                if !self.has_constant_bounds(x) {
                    self.plain_bounds(t, false, reader, depth, memo)?;
                }
                t
            }
            _ => return OTHER,
        };
        // An opaque enumeration's definition may have changed its
        // alignment since this operand was written (WP-5906).
        if let Some(align) = self.ast.exprs.fixed_alignof(e) {
            return self.plain_int(i128::from(align), ty, OTHER);
        }
        // [expr.sizeof]/2, [expr.alignof]/3: the referenced type.
        let operand = self.ast.layout_ref_pointee(operand).unwrap_or(operand);
        let Some(v) = self.plain_measure(operand, kind) else { return OTHER };
        self.plain_int(i128::from(v), ty, OTHER)
    }

    /// Like the Oven, use the saved class layout, also for the element
    /// of an array. Laying the class out again after an opaque enum field
    /// gained alignment can give a different size. An attributed typedef
    /// supplies its own alignment through the ordinary layout query.
    fn plain_measure(&mut self, operand: QualType, kind: TraitKind) -> Option<u64> {
        let size = kind == TraitKind::SizeOf;
        let mut elem = operand;
        let mut count = 1_u64;
        while let TypeView::ConstantArray(a) = self.ast.types.canonical_view(elem) {
            count = count.checked_mul(a.size)?;
            elem = a.elem;
        }
        if let Some(r) = self.ast.types.as_record(elem)
            && (size || !self.ast.layout_attributed_typedef(operand))
        {
            let layout = self.query_ensure_layout(r)?;
            return if size {
                layout.size.checked_mul(count)
            } else {
                Some(u64::from(layout.align))
            };
        }
        let (bytes, align) = self.query_type_size_align(operand)?;
        Some(if size { bytes } else { align })
    }

    /// Whether glvalue `e` is an array that no compiler can take for one of
    /// variable length: an object of static storage duration, a data member,
    /// a string literal, or an element of one. The bound of each has to be a
    /// constant expression.
    fn has_constant_bounds(&self, e: ExprId) -> bool {
        let mut e = e;
        loop {
            match self.ast.exprs.get(e).kind() {
                ExprKind::ParenExpr => e = self.ast.exprs.operand(e),
                ExprKind::ArraySubscriptExpr => {
                    let [a, _] = self.ast.exprs.operands(e);
                    if self.ast.exprs.get(a).kind() != ExprKind::ImplicitCastExpr
                        || self.ast.exprs.cast_kind(a) != CastKind::ArrayToPointerDecay
                    {
                        return false;
                    }
                    e = self.ast.exprs.operand(a);
                }
                ExprKind::StringLiteral => return true,
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    let d = self.ast.exprs.decl(e);
                    let n = self.ast.decls.get(d);
                    let object = match n.kind() {
                        DeclKind::Var | DeclKind::VarTemplateSpecialization => {
                            self.has_static_storage(d)
                        }
                        k => k == DeclKind::Field,
                    };
                    return object && n.ty().is_some_and(|t| self.ast.types.is_array(t));
                }
                _ => return false,
            }
        }
    }

    /// Whether every array bound in type `q` is on the closed list, with
    /// the value the type has. A compiler that does not take a bound for a
    /// constant makes the array one of variable length, whose size is
    /// computed at run time. With `object`, `q` is the type of an object of
    /// static storage duration, whose own bounds have to be constant.
    /// Classes, enumerations and template arguments are not entered: a
    /// bound in one has to be constant too.
    fn plain_bounds(
        &mut self,
        q: QualType,
        object: bool,
        reader: DeclId,
        depth: u32,
        memo: &mut PlainMemo,
    ) -> Result<(), Why> {
        const NO: Result<(), Why> = Err(Why::Not(NotPlain::Other));
        let mut types = vec![(q, object)];
        let mut steps = 0;
        while let Some((t, object)) = types.pop() {
            steps += 1;
            if steps > MAX_DEPTH {
                return NO;
            }
            match self.ast.types.view(t.ty()) {
                TypeView::Builtin(_)
                | TypeView::BitInt { .. }
                | TypeView::Record(_)
                | TypeView::Enum(_)
                | TypeView::Complex(_)
                | TypeView::Vector { .. }
                | TypeView::SubstTemplateTypeParm { .. } => {}
                TypeView::Pointer(x)
                | TypeView::LValueRef(x)
                | TypeView::RValueRef(x)
                | TypeView::MemberPointer { pointee: x, .. } => types.push((x, false)),
                TypeView::Atomic(x) | TypeView::IncompleteArray(x) => types.push((x, object)),
                TypeView::ConstantArray(a) => {
                    if !object {
                        let Some(bound) = a.size_expr else { return NO };
                        let v = if self.ast.exprs.get(bound).value_category().is_glvalue() {
                            self.plain_read(bound, reader, memo)?
                        } else {
                            self.plain_walk(bound, reader, depth, memo)?
                        };
                        if v != Val::Int(i128::from(a.size)) {
                            return NO;
                        }
                    }
                    types.push((a.elem, object));
                }
                TypeView::Function(p) => {
                    types.push((p.ret(), false));
                    types.extend(self.ast.types.params(&p).iter().map(|&x| (x, false)));
                }
                TypeView::QualifiedArray { base, .. } => {
                    types.push((QualType::unqual(base), object));
                }
                TypeView::Decltype { expr, .. }
                | TypeView::TypeOf { operand: TypeOfOperand::Expr(expr), .. }
                    if self.has_constant_bounds(expr) => {}
                _ => match self.ast.types.desugar_once(t) {
                    next if next != t => types.push((next, object)),
                    _ => return NO,
                },
            }
        }
        Ok(())
    }

    /// A floating operation or conversion with operands `xs`: never on the
    /// list, with an operand's reason where that has one of its own.
    fn plain_floating(
        &mut self,
        xs: &[ExprId],
        reader: DeclId,
        depth: u32,
        memo: &mut PlainMemo,
    ) -> Answer {
        for &x in xs {
            if let Err(why @ (Why::Not(_) | Why::Pending)) = self.plain_walk(x, reader, depth, memo)
            {
                return Err(why);
            }
        }
        Err(Why::Floating)
    }

    /// `&`, `+`, `-` and `~`.
    fn plain_unary(
        &mut self,
        e: ExprId,
        ty: QualType,
        reader: DeclId,
        depth: u32,
        memo: &mut PlainMemo,
    ) -> Answer {
        let x = self.ast.exprs.operand(e);
        let op = self.ast.exprs.unary_op(e);
        if op == UnaryOp::AddrOf {
            // `&S::m` has a pointer-to-member type.
            if !matches!(self.ast.types.canonical_view(ty), TypeView::Pointer(_)) {
                return OTHER;
            }
            return self.plain_object(x, reader, depth, memo);
        }
        let Some((_, signed)) = self.plain_int_type(ty) else { return OTHER };
        if !matches!(op, UnaryOp::Plus | UnaryOp::Minus | UnaryOp::Not) {
            return OTHER;
        }
        let Val::Int(v) = self.plain_walk(x, reader, depth, memo)? else { return OTHER };
        let misfit = if signed { OVERFLOW } else { OTHER };
        match op {
            UnaryOp::Minus => v.checked_neg().map_or(misfit, |v| self.plain_int(v, ty, misfit)),
            UnaryOp::Not if signed => self.plain_int(!v, ty, misfit),
            // The complement of an unsigned value is defined
            // ([expr.unary.op]/10) and never negative.
            UnaryOp::Not => {
                let Some((width, _)) = self.plain_int_type(ty) else { return OTHER };
                if width >= 128 { OTHER } else { Ok(Val::Int(((1i128 << width) - 1) ^ v)) }
            }
            _ => self.plain_int(v, ty, misfit),
        }
    }

    /// The integer operators `* / % + - << >> & ^ |`.
    fn plain_binary(
        &mut self,
        e: ExprId,
        ty: QualType,
        reader: DeclId,
        depth: u32,
        memo: &mut PlainMemo,
    ) -> Answer {
        let op = self.ast.exprs.binary_op(e);
        let Some((width, signed)) = self.plain_int_type(ty) else { return OTHER };
        if !matches!(
            op,
            BinaryOp::Mul
                | BinaryOp::Div
                | BinaryOp::Rem
                | BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Shl
                | BinaryOp::Shr
                | BinaryOp::And
                | BinaryOp::Xor
                | BinaryOp::Or
        ) {
            return OTHER;
        }
        let [l, r] = self.ast.exprs.operands(e);
        // Both are walked before either answer counts, so that one walk
        // finds every constant that has no answer yet.
        let (l, r) =
            (self.plain_walk(l, reader, depth, memo), self.plain_walk(r, reader, depth, memo));
        let (Val::Int(l), Val::Int(r)) = (l?, r?) else { return OTHER };
        // [expr.pre]/4: only signed arithmetic can overflow; unsigned
        // arithmetic is modular ([basic.fundamental]/2).
        let misfit = if signed { OVERFLOW } else { OTHER };
        let v = match op {
            BinaryOp::Mul => l.checked_mul(r),
            BinaryOp::Add => l.checked_add(r),
            BinaryOp::Sub => l.checked_sub(r),
            BinaryOp::Div | BinaryOp::Rem if r == 0 => return OTHER,
            BinaryOp::Div => l.checked_div(r),
            // The remainder is defined only where the quotient is
            // ([expr.mul]/4).
            BinaryOp::Rem => match l.checked_div(r).map(|q| self.plain_int(q, ty, misfit)) {
                Some(Ok(_)) => l.checked_rem(r),
                _ => None,
            },
            BinaryOp::And => Some(l & r),
            BinaryOp::Xor => Some(l ^ r),
            BinaryOp::Or => Some(l | r),
            // [expr.shift]/1.
            BinaryOp::Shl | BinaryOp::Shr if r < 0 || r >= i128::from(width) => return OVERFLOW,
            BinaryOp::Shr if l >= 0 => Some(l >> r),
            // Implementation-defined before C++20.
            BinaryOp::Shr => return OTHER,
            _ => {
                let v = if r < 127 { l.checked_mul(1i128 << r) } else { None };
                return self.plain_shifted(l, v, ty, width, signed);
            }
        };
        v.map_or(misfit, |v| self.plain_int(v, ty, misfit))
    }

    /// `l << r` of type `ty` with the mathematical value `v` (`None`: past
    /// 127 bits).
    fn plain_shifted(
        &self,
        l: i128,
        v: Option<i128>,
        ty: QualType,
        width: u32,
        signed: bool,
    ) -> Answer {
        // [expr.shift]/2: modular for an unsigned type, and from C++20 for
        // a signed one. Before, a signed result must fit the corresponding
        // unsigned type (CWG 1457).
        let undefined = signed
            && self.std < kiln_lex::Std::Cxx20
            && (l < 0 || v.is_none_or(|v| width < 127 && v >> width != 0));
        let misfit = if undefined { OVERFLOW } else { OTHER };
        match v {
            Some(v) if l >= 0 => self.plain_int(v, ty, misfit),
            _ => misfit,
        }
    }

    /// An implicit conversion.
    fn plain_conversion(
        &mut self,
        e: ExprId,
        ty: QualType,
        reader: DeclId,
        depth: u32,
        memo: &mut PlainMemo,
    ) -> Answer {
        let x = self.ast.exprs.operand(e);
        match self.ast.exprs.cast_kind(e) {
            CastKind::LValueToRValue => self.plain_read(x, reader, memo),
            CastKind::FunctionToPointerDecay | CastKind::ArrayToPointerDecay => {
                self.plain_object(x, reader, depth, memo)
            }
            // A qualification conversion, or one from a pointer to a
            // `noexcept` function.
            CastKind::NoOp if self.is_plain_scalar(ty) => self.plain_walk(x, reader, depth, memo),
            // A value that the conversion changes is defined, as modular
            // ([conv.integral]/3), but not on the list.
            CastKind::IntegralCast => {
                let v = self.plain_walk(x, reader, depth, memo)?;
                match (v, self.plain_int_type(ty)) {
                    (Val::Int(v), Some(_)) => self.plain_int(v, ty, OTHER),
                    _ => OTHER,
                }
            }
            CastKind::IntegralToBoolean => match self.plain_walk(x, reader, depth, memo)? {
                Val::Int(v) => self.plain_int(v, ty, OTHER),
                Val::Other => OTHER,
            },
            CastKind::NullToPointer => self.plain_walk(x, reader, depth, memo).map(|_| Val::Other),
            CastKind::DerivedToBase | CastKind::UncheckedDerivedToBase => {
                let is_virtual = |&i: &u32| self.ast.decls.base_spec(i).is_virtual;
                let direct = self
                    .ast
                    .exprs
                    .cast_path(e)
                    .is_some_and(|p| !self.ast.lists.get(p).iter().any(is_virtual));
                if direct && matches!(self.ast.types.canonical_view(ty), TypeView::Pointer(_)) {
                    self.plain_walk(x, reader, depth, memo)
                } else {
                    OTHER
                }
            }
            _ => OTHER,
        }
    }

    /// Whether `ty` is an integer, enumeration or object, function or null
    /// pointer type.
    fn is_plain_scalar(&self, ty: QualType) -> bool {
        matches!(self.ast.types.canonical_view(ty), TypeView::Pointer(_))
            || self.plain_int_type(ty).is_some()
            || self.ast.types.builtin(ty) == Some(BuiltinType::NullPtr)
    }

    /// The address of glvalue `e`: a function, or an object of static
    /// storage duration, a member of one or an element at a constant index.
    fn plain_object(
        &mut self,
        e: ExprId,
        reader: DeclId,
        depth: u32,
        memo: &mut PlainMemo,
    ) -> Answer {
        if depth >= MAX_DEPTH {
            return OTHER;
        }
        let depth = depth + 1;
        match self.ast.exprs.get(e).kind() {
            ExprKind::ParenExpr => {
                self.plain_object(self.ast.exprs.operand(e), reader, depth, memo)
            }
            ExprKind::DeclRefExpr
                if !self.unit_effects().contains(UnitEffects::ADDRESSES)
                    && !self.has_asm_label(self.ast.exprs.decl(e))
                    && self.is_plain_entity(self.ast.exprs.decl(e)) =>
            {
                Ok(Val::Other)
            }
            // `x.m`. In `p->m`, `p` reads a pointer and is none of these.
            // A member of reference type is not in the object.
            ExprKind::MemberExpr => {
                let m = self.ast.exprs.decl(e);
                let n = self.ast.decls.get(m);
                if n.kind() != DeclKind::Field
                    || n.ty().is_none_or(|t| self.ast.types.is_reference(t))
                {
                    return OTHER;
                }
                self.plain_object(self.ast.exprs.operand(e), reader, depth, memo)
            }
            ExprKind::ArraySubscriptExpr => {
                let [a, i] = self.ast.exprs.operands(e);
                if self.ast.exprs.get(a).kind() != ExprKind::ImplicitCastExpr
                    || self.ast.exprs.cast_kind(a) != CastKind::ArrayToPointerDecay
                {
                    return OTHER;
                }
                let array = self.ast.exprs.operand(a);
                let bound = self.ast.types.array_size(self.ast.exprs.get(array).ty());
                let (o, i) = (
                    self.plain_object(array, reader, depth, memo),
                    self.plain_walk(i, reader, depth, memo),
                );
                match (o?, i?, bound) {
                    (_, Val::Int(i), Some(n)) if (0..i128::from(n)).contains(&i) => Ok(Val::Other),
                    _ => OTHER,
                }
            }
            _ => OTHER,
        }
    }

    /// Whether the address of declaration `d` is a link-time constant that
    /// no load-time choice replaces: a function, or a variable of static
    /// storage duration that is not a reference.
    fn is_plain_entity(&self, d: DeclId) -> bool {
        let n = self.ast.decls.get(d);
        let object = match n.kind() {
            k if k.is_function() => true,
            DeclKind::Var | DeclKind::VarTemplateSpecialization => {
                self.has_static_storage(d)
                    && n.ty().is_some_and(|t| !self.ast.types.is_reference(t))
            }
            _ => false,
        };
        object && !n.has(DeclFlags::INVALID) && !self.has_unlisted_attr(d)
    }

    /// Whether `d`'s symbol has a written name (`asm("name")`), which
    /// can be a weak one of another unit.
    fn has_asm_label(&self, d: DeclId) -> bool {
        self.origins(d, false).into_iter().any(|o| self.ast.decls.cold.asm_label.contains(o))
    }

    /// Whether an attribute that is not harmless is on any declaration
    /// of `d`, or of a template it comes from. One route for every
    /// attribute: compilers differ in which of them an instantiation or an
    /// explicit specialization takes over.
    fn has_unlisted_attr(&self, d: DeclId) -> bool {
        self.origins(d, false).into_iter().any(|o| {
            // A `target_version` twin is not in the tree: this compiler
            // calls the default version.
            self.ast.is_multiversion(o)
                || self.ast.is_weak_imported(o)
                || self.ast.redecls_of(o).any(|r| self.has_own_unlisted_attr(r))
                || self.takes_over_unlisted(o)
        })
    }

    /// Whether `t`, a member template of an instantiated class that was
    /// specialized itself (`template<> template<class U> int X<int>::v`),
    /// may take over an attribute off the list. It no longer records the
    /// member of the class template it specializes: every member template
    /// of that name counts, and there has to be one.
    fn takes_over_unlisted(&self, t: DeclId) -> bool {
        let n = self.ast.decls.get(t);
        let Some(c) = n.ctx().filter(|_| is_template_kind(n.kind())) else { return false };
        let kind = self.ast.spec_info(c).map(|(_, s)| s.kind);
        let instantiated = kind
            .or_else(|| self.ast.member_spec_info(c).map(|(_, m)| m.kind))
            .is_some_and(|k| k != SpecKind::ExplicitSpecialization);
        if !instantiated || self.ast.instantiated_from(t).is_some() {
            return false;
        }
        let mut found = false;
        for class in self.origins(c, false) {
            let Some(def) = self.ast.definition(class).filter(|&x| x != c) else { continue };
            for m in self.ast.members(def) {
                let x = self.ast.decls.get(m);
                if x.kind() != n.kind() || x.name() != n.name() {
                    continue;
                }
                found = true;
                let pattern = self.ast.template_info(m).and_then(|i| i.pattern);
                if [Some(m), pattern]
                    .into_iter()
                    .flatten()
                    .any(|m| self.ast.redecls_of(m).any(|r| self.has_own_unlisted_attr(r)))
                {
                    return true;
                }
            }
        }
        !found
    }

    /// The first declarations of `d`'s entity and of everything it comes
    /// from: for an instantiation the member, template or partial
    /// specialization it was instantiated from, at every level, and the
    /// primary template. An explicit specialization comes from its template
    /// too, unless `own_entity` ends the walk there.
    fn origins(&self, d: DeclId, own_entity: bool) -> Vec<DeclId> {
        let mut all = vec![self.ast.first(d)];
        let mut i = 0;
        while let Some(&o) = all.get(i) {
            i += 1;
            let mut from = Vec::new();
            if let Some((_, s)) = self.ast.spec_info(o) {
                if own_entity && s.kind == SpecKind::ExplicitSpecialization {
                    continue;
                }
                from.extend([s.from, s.template]);
            }
            if let Some((_, p)) = self.ast.partial_spec_info(o) {
                from.push(p.template);
            }
            from.extend(self.ast.described_template(o));
            for r in self.ast.redecls_of(o) {
                from.extend(self.ast.instantiated_from(r));
                from.extend(self.ast.template_info(r).and_then(|t| t.pattern));
            }
            for f in from {
                let f = self.ast.first(f);
                if !all.contains(&f) {
                    all.push(f);
                }
            }
        }
        all
    }

    /// Whether every declaration of constant `k`, and of each template it
    /// comes from, has the initializer, apart from the definition of a
    /// static data member outside its class. g++ takes the value from the
    /// declaration that the name finds: one in a block, or one with C
    /// language linkage in another namespace, is a declaration without a
    /// value for it, and so is an explicit specialization without an
    /// initializer. This asks for all of them, whichever the name finds.
    fn has_value_on_every_declaration(&self, k: DeclId) -> bool {
        let has_init = |d| self.ast.decls.var(d).is_some_and(|x| x.init.is_some());
        self.origins(k, true).into_iter().all(|o| {
            let member = self.ast.member_spec_info(o);
            !member.is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization)
                && self.ast.redecls_of(o).all(|r| {
                    self.ast.decls.var(r).is_none()
                        || has_init(r)
                        || has_init(o)
                            && self.ast.is_in_class_static(o)
                            && !self.ast.is_in_class_static(r)
                            && !self.ast.decls.get(r).misc().expl_inst_directive()
                })
        })
    }

    /// The lvalue-to-rvalue conversion of glvalue `e` that names a
    /// constant: a `constexpr` variable or a `const` integer or enumeration,
    /// initialized on every declaration, and plain itself.
    fn plain_read(&mut self, e: ExprId, reader: DeclId, memo: &mut PlainMemo) -> Answer {
        let mut e = e;
        while self.ast.exprs.get(e).kind() == ExprKind::ParenExpr {
            e = self.ast.exprs.operand(e);
        }
        if self.ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
            return OTHER;
        }
        let k = self.ast.exprs.decl(e);
        let Some(ty) = self.ast.decls.get(k).ty() else { return OTHER };
        let quals = self.ast.types.effective_quals(ty);
        let Some(holder) = self.init_holder(k) else { return OTHER };
        let is_constexpr = self.ast.decls.var(holder).is_some_and(|x| x.spec.is_constexpr());
        if self.unit_effects().contains(UnitEffects::ALL)
            || !self.is_plain_entity(k)
            || quals.is_volatile()
            || !(is_constexpr || quals.is_const() && self.plain_int_type(ty).is_some())
        {
            return OTHER;
        }
        let first = self.ast.entity_first(k);
        let from = self.instantiation_point(reader);
        if self.ast.decls.var(first).is_none_or(|x| x.init.is_none()) {
            // g++ reads such a constant at start-up in some units, wherever
            // the definition is; only one that comes later is named so.
            let at = from.unwrap_or(self.ast.decls.get(reader).loc());
            return self.late_definition(holder, at);
        }
        if !self.has_value_on_every_declaration(k) {
            return OTHER;
        }
        // The constant's class was completed after the point where the
        // reader was first instantiated. The declarations' order guards
        // against a point inside a template, which comes before the
        // template's own instantiation.
        if let Some(at) = from
            && first > self.ast.first(reader)
            && self.comes_after(first, at)
        {
            return Err(Why::Not(NotPlain::DependsOnLaterConstant));
        }
        let k = self.ast.first(k);
        match memo.done.get(&k) {
            Some(&a) => a,
            None if memo.begun.contains(&k) => OTHER,
            None => {
                memo.needs.push(k);
                Err(Why::Pending)
            }
        }
    }

    /// The reason for a read of a constant defined by declaration `d` and
    /// not initialized on its first declaration.
    fn late_definition(&self, d: DeclId, at: Loc) -> Answer {
        Err(Why::Not(if self.comes_after(d, at) {
            NotPlain::DependsOnLaterConstant
        } else {
            NotPlain::Other
        }))
    }

    /// Whether declaration `d` is written after `at`.
    fn comes_after(&self, d: DeclId, at: Loc) -> bool {
        crate::implicit_fallthrough::before_in_tu(self.diags.sm(), at, self.ast.decls.get(d).loc())
    }

    /// Where the definition of variable `v` was first required, if it is
    /// an instantiation ([temp.point]).
    fn instantiation_point(&self, v: DeclId) -> Option<Loc> {
        let v = self.ast.first(v);
        self.ast
            .spec_info(v)
            .map(|(_, i)| i.point_of_instantiation)
            .or_else(|| self.ast.member_spec_info(v).map(|(_, i)| i.point_of_instantiation))
            .filter(|l| l.is_valid())
    }

    /// An initializer list of an array, an aggregate class, a union or a
    /// scalar.
    fn plain_list(
        &mut self,
        e: ExprId,
        ty: QualType,
        reader: DeclId,
        depth: u32,
        memo: &mut PlainMemo,
    ) -> Answer {
        let inits: Vec<ExprId> = self.ast.lists.iter(self.ast.exprs.init_list_inits(e)).collect();
        let list = self.ast.exprs.init_list(e);
        let (filler, union_field) = (list.array_filler, list.union_field);
        if self.ast.types.array_size(ty).is_some() {
            return self.plain_elements(
                inits.into_iter().chain(filler).map(|x| (x, None)),
                reader,
                depth,
                memo,
            );
        }
        let Some(record) = self.ast.types.as_record(ty) else {
            return match inits[..] {
                [] => self.plain_zero(ty),
                [x] if self.is_plain_scalar(ty) => self.plain_walk(x, reader, depth, memo),
                [x] if self.ast.types.is_floating(ty) => {
                    self.plain_floating(&[x], reader, depth, memo)
                }
                _ => OTHER,
            };
        };
        let def = self.ast.definition(record).unwrap_or(record);
        let members: Vec<Option<DeclId>> = if self.is_union(def) {
            vec![union_field]
        } else {
            let bases = self.init_bases(def).len();
            std::iter::repeat_n(None, bases)
                .chain(self.init_fields(def).into_iter().map(Some))
                .collect()
        };
        if inits.len() > members.len() {
            return OTHER;
        }
        self.plain_elements(inits.into_iter().zip(members), reader, depth, memo)
    }

    /// The elements of an aggregate, each with the field it initializes.
    fn plain_elements(
        &mut self,
        elements: impl Iterator<Item = (ExprId, Option<DeclId>)>,
        reader: DeclId,
        depth: u32,
        memo: &mut PlainMemo,
    ) -> Answer {
        let mut pending = false;
        for (x, field) in elements {
            let a = self.plain_walk(x, reader, depth, memo);
            let a = match (a, field.and_then(|f| self.plain_bit_field(f))) {
                (Ok(Val::Int(v)), Some((width, signed))) if !fits(v, width, signed) => OTHER,
                (a, _) => a,
            };
            match a {
                Ok(_) => {}
                // The walk goes on, to find every constant without an
                // answer at once.
                Err(Why::Pending) => pending = true,
                // An element's reason stands for the whole.
                Err(_) if pending => break,
                Err(why) => return Err(why),
            }
        }
        if pending { Err(Why::Pending) } else { Ok(Val::Other) }
    }

    /// The width and signedness of field `f`'s value if it is a bit-field.
    fn plain_bit_field(&self, f: DeclId) -> Option<(u32, bool)> {
        let w = self.ast.decls.field(f)?.bit_width?;
        let (width, signed) = self.plain_int_type(self.ast.decls.get(f).ty()?)?;
        Some((crate::conv::eval_width(self, w).unwrap_or(0).min(width), signed))
    }
}
