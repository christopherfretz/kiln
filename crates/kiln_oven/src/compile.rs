//! The KBC compiler: lowers a function body or a top-level expression to
//! KBC once, lazily (on the first call), and keeps it for the translation
//! unit.
//!
//! Locals whose address is never taken live in registers; the rest (and
//! every aggregate) live in abstract memory, allocated at the entry of
//! their block. Every construct the evaluator cannot evaluate compiles to
//! a `Trap` carrying its note, so compilation itself never fails: a
//! function is rejected only when control actually reaches the construct
//! ([expr.const]/10 is about evaluation, not about the function).

use kiln_ast::consts::{FloatKind, PtrBase, Scalar};
use kiln_ast::decl::{ConstexprKind, DeclKind, VarStorage};
use kiln_ast::expr::{
    BinaryOp, CastKind, ExprKind, ObjectKind, StorageDuration, TraitKind, UnaryOp,
};
use kiln_ast::lambda::ClosureThunk;
use kiln_ast::stmt::{IfKind, StmtKind};
use kiln_ast::types::TypeView;
use kiln_ast::{DeclId, ExprId, QualType, StmtId, StringLitId};
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::failure::Note;
use crate::kbc::{Op, addr_int, ak, cce, cmp, int_aux, ptr_add_aux};
use crate::mem::{Origin, flags, fn_ptr};
use crate::ty::{OTy, Scal, TyKind, eval_int};
use crate::{Oven, SemaBridge};

mod bitcast;
mod builtins;
mod class;
mod complex;
mod except;
mod fast;
mod lambda;
mod mptr;
mod new_delete;
mod regs;
mod rtti;
mod udesig;
mod vector;
mod wide;

pub(crate) use builtins::designator_type;
pub(crate) use new_delete::{is_named, is_std_named};

/// `Func::entry` of a function not compiled yet.
pub(crate) const UNCOMPILED: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub(crate) enum FState {
    /// Not compiled yet.
    Stub,
    Ready,
    /// Not `constexpr` ([expr.const]/10.2).
    NotConstexpr,
    /// Declared but not defined (yet): retried on every call.
    Undefined,
    Deleted,
    /// Its body is being made available (`SemaBridge::ensure_body` is
    /// running, and may evaluate nested constant expressions): a call to it
    /// meanwhile fails as a call to an undefined function.
    Compiling,
    /// An invalid declaration (its template instantiation failed): a
    /// call is "subexpression not valid" (clang `isInvalidDecl`).
    Invalid,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub(crate) enum RetKind {
    Void,
    Scalar(OTy),
    /// Aggregate: the caller passes the result object's address in
    /// register 0.
    Sret(OTy),
}

#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
pub(crate) struct ParamInfo {
    pub decl: DeclId,
    pub ty: OTy,
    /// The register holding the value (or, for `mem`, the address).
    pub reg: u32,
    pub mem: bool,
    /// A reference parameter: `reg` holds the referent's address.
    pub is_ref: bool,
}

#[derive(Debug, kiln_snap::Snap)]
pub(crate) struct Func {
    /// `None` for a top-level thunk.
    pub decl: Option<DeclId>,
    pub entry: u32,
    pub state: FState,
    pub nregs: u32,
    pub ret: RetKind,
    pub params: Vec<ParamInfo>,
    /// Eligible for memoization (pure: scalar, non-pointer parameters).
    pub memo: bool,
    /// The register of the implicit object parameter of a non-static
    /// member function (after the result slot, before the parameters).
    pub this_reg: Option<u32>,
    /// Its class (the type `this` points to; for the call-stack notes).
    pub this_ty: Option<OTy>,
    /// The base-object variant of a constructor or destructor of a class
    /// with virtual bases, which leaves them alone (spec/oven.md
    /// "Virtual bases"; Itanium C2/D2).
    pub base_obj: bool,
    /// A constructor or destructor: the object its `this` designates is
    /// not volatile while it runs ([class.ctor.general]/5,
    /// [class.dtor]/5; `Oven::volatile_path`).
    pub structor: bool,
    /// A light frame (spec/oven.md "Light frames"): the code makes no
    /// frame object (no `Alloc`) and the function is no constructor or
    /// destructor, so a call of it takes no memory mark and no frame
    /// serial, and its return scans and releases nothing.
    pub light: bool,
    /// The end of the function's code (`entry..code_end`).
    pub code_end: u32,
    /// The VM inlines a direct call of it at the call site (spec/oven.md
    /// "Inlining", `vm/inline.rs`): a light leaf body of a few
    /// instructions that are the same in the caller's frame
    /// (`kbc::inline::inlinable`), not memoized.
    pub inline: bool,
}

/// The source of a faulting instruction.
#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
pub(crate) struct Site {
    pub pc: u32,
    pub loc: Loc,
    pub e: Option<ExprId>,
}

/// A compiled-in failure.
#[derive(Clone, Debug, kiln_snap::Snap)]
pub(crate) struct TrapInfo {
    pub loc: Loc,
    pub msg: String,
    pub extra: Vec<Note>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub(crate) enum GKind {
    Var(DeclId),
    /// A string literal object; the `StringLiteral` expr that created it
    /// (`None`: thawed from a frozen pointer).
    Str(StringLitId, OTy, Option<ExprId>),
    /// The member of a closure object that a by-copy capture of variable
    /// (or binding) `.0`, of type `.1`, names when the name is evaluated
    /// outside a call of the call operator (no closure object exists:
    /// [`Oven::closure_copy_object`], spec/sema-lambda.md §7).
    Capture(DeclId, OTy),
    /// The variable `.0` named in a lambda body outside a call of the
    /// lambda, where its value is not constexpr-representable (it refers
    /// to an automatic object of the enclosing function, P2686R5
    /// [expr.const.init]/3-9): an external object, so a read is "initializer
    /// of 'v' is not a constant expression" ([`Compiler::unrepresentable_here`]).
    Unrepresentable(DeclId),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub(crate) enum GState {
    Unresolved,
    /// Its storage: a static allocation holding the thawed value, the
    /// placeholder of a variable being initialized (flag `RESOLVING`), or
    /// an external object (reads and writes are diagnosed).
    Resolved(u64),
    /// The result object of the evaluation of this variable's own
    /// initializer (`Op::BindObject`, WP-1100): the object under
    /// construction its name designates while the initializer runs
    /// ([basic.life]/1, clang's `EvaluatingDecl`). Naming it makes the
    /// running calls impure (not memoized): its value changes as it is
    /// initialized.
    Bound(u64),
}

#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
pub(crate) struct Global {
    pub kind: GKind,
    pub state: GState,
    /// A reusable static storage slot (0 = none): reused across retries when a
    /// variable's initializer runs via `placeholder` or is re-resolved after a
    /// provisional or thaw-wave invalidation (`global_obj_for`), then cleared
    /// once the resolution becomes permanent.
    pub slot: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Local {
    Reg(u32),
    /// The register holds the object's address.
    Mem(u32),
}

/// A compiled lvalue.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    Reg(u32),
    Mem(u32),
    Bits {
        p: u32,
        bit: u32,
        width: u32,
    },
    /// Lane `idx` (a register) of the `bool` vector of type `vty` at `p`
    /// (`TyKind::BoolVec`: a bit, so no address).
    Lane {
        p: u32,
        idx: u32,
        vty: OTy,
    },
    /// A glvalue conditional that is a bit-field ([expr.cond]/5: one of
    /// its operands is): operand place `cond_places[i][0]` if register
    /// `c` (the condition's value) is true, else `cond_places[i][1]`;
    /// each access branches on `c` to the operand's place.
    Cond {
        c: u32,
        i: u32,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Access {
    Read,
    Write,
    Rmw,
    Addr,
}

/// The access to the vector object of a lane access `v[i]` / `v.x` made
/// as `acc` (clang 22): writing a lane modifies the vector without
/// assigning it, so a union member holding it is checked to be active
/// rather than made active ([class.union.general]/6 names only member
/// access and array subscript; clang `StartLifetimeOfUnionMemberHandler`
/// stops at a vector).
fn lane_base_access(acc: Access) -> Access {
    if acc == Access::Write { Access::Rmw } else { acc }
}

struct Breakable {
    breaks: Vec<usize>,
    conts: Option<Vec<usize>>,
    /// `scopes.len()` outside the statement.
    depth: usize,
    /// `scopes.len()` outside the loop body.
    cont_depth: usize,
}

/// The rounding code ([`crate::softfloat::Rm::code`]) of the declared
/// `#pragma STDC FENV_ROUND` mode `r` of an operation (0: to nearest,
/// `FENV_ROUND FE_DYNAMIC` included, as clang's `getActiveRoundingMode`).
pub(crate) fn round_code(r: Option<kiln_ast::fp::FpRound>) -> u32 {
    use crate::softfloat::Rm;
    use kiln_ast::fp::FpRound;
    match r {
        Some(FpRound::Upward) => Rm::Up.code(),
        Some(FpRound::Downward) => Rm::Down.code(),
        Some(FpRound::TowardZero) => Rm::Zero.code(),
        Some(FpRound::NearestAway) => Rm::Away.code(),
        _ => Rm::Nearest.code(),
    }
}

pub(crate) fn float_code(k: FloatKind) -> u32 {
    match k {
        FloatKind::Half => 0,
        FloatKind::BFloat16 => 1,
        FloatKind::Single => 2,
        FloatKind::Double => 3,
        FloatKind::X87Extended => 4,
        FloatKind::Quad => 5,
    }
}

pub(crate) fn float_of(c: u32) -> FloatKind {
    match c & 15 {
        0 => FloatKind::Half,
        1 => FloatKind::BFloat16,
        2 => FloatKind::Single,
        3 => FloatKind::Double,
        4 => FloatKind::X87Extended,
        _ => FloatKind::Quad,
    }
}

/// Strips parentheses.
/// Whether `e` is a builtin binary operator `op`.
fn is_binary(ast: &kiln_ast::Ast, e: ExprId, op: BinaryOp) -> bool {
    ast.exprs.get(e).kind() == ExprKind::BinaryOperator && ast.exprs.binary_op(e) == op
}

/// Whether `e` is a builtin `&&` or `||`.
fn is_logical(ast: &kiln_ast::Ast, e: ExprId) -> bool {
    ast.exprs.get(e).kind() == ExprKind::BinaryOperator
        && matches!(ast.exprs.binary_op(e), BinaryOp::LAnd | BinaryOp::LOr)
}

/// Whether `e` is a builtin binary operator `binary_node` evaluates (a
/// prvalue of arithmetic, comparison or pointer arithmetic).
fn is_plain_binary(ast: &kiln_ast::Ast, e: ExprId) -> bool {
    let n = ast.exprs.get(e);
    if n.kind() != ExprKind::BinaryOperator || n.value_category().is_glvalue() {
        return false;
    }
    let op = ast.exprs.binary_op(e);
    !matches!(op, BinaryOp::Comma | BinaryOp::LAnd | BinaryOp::LOr | BinaryOp::Assign)
        && !op.is_compound_assignment()
        && !op.is_ptr_mem()
        && ![e, ast.exprs.operands(e)[0], ast.exprs.operands(e)[1]].iter().any(|&x| {
            let q = ast.exprs.get(x).ty();
            ast.types.as_complex(q).is_some()
                || matches!(ast.types.canonical_view(q), TypeView::BitInt { width, .. } if width > 128)
        })
}

/// The lambda-expression `e` (a variable's initializer) initializes the
/// variable with, through cleanups, an elidable copy or move, a
/// materialized temporary, parentheses and no-op casts.
fn decl_lambda(ast: &kiln_ast::Ast, mut e: ExprId) -> Option<ExprId> {
    loop {
        e = match ast.exprs.get(e).kind() {
            ExprKind::LambdaExpr => return Some(e),
            ExprKind::ExprWithCleanups
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ParenExpr => ast.exprs.operand(e),
            ExprKind::ImplicitCastExpr if ast.exprs.cast_kind(e) == CastKind::NoOp => {
                ast.exprs.operand(e)
            }
            _ => ast.elidable_copy_source(e)?,
        };
    }
}

/// The answer of [`unsized_element`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum UnsizedElement {
    No,
    Yes,
    /// Each arm of this conditional operator has its own answer, for an
    /// element (`false`) or for a pointer to one.
    ByArm(ExprId, bool),
}

/// Whether lvalue `e` is an element of an array of unknown bound, reached
/// from the array itself (`a[i]`, `*(a + i)`) and not through a pointer or a
/// reference: clang's `SubobjectDesignator::isMostDerivedAnUnsizedArray`.
/// The bound counts as unknown where the expression was written, whatever
/// completed the array since. A member of such an element (`a[1].x`) is none.
/// Nor is a flexible array member's, whose decay has its own rule. With
/// `pointer`, `e` is the pointer to the element, not the element. The first
/// operand of `x ?: y` is evaluated once and read as an lvalue of its own.
fn unsized_element(ast: &kiln_ast::Ast, mut e: ExprId, mut pointer: bool) -> UnsizedElement {
    let exprs = &ast.exprs;
    loop {
        e = skip_parens(ast, e);
        match exprs.get(e).kind() {
            ExprKind::ArraySubscriptExpr if !pointer => {
                let [a, b] = exprs.operands(e);
                let a_is_ptr = ast.types.is_pointer(exprs.get(a).ty());
                (e, pointer) = (if a_is_ptr { a } else { b }, true);
            }
            ExprKind::UnaryOperator if exprs.unary_op(e) == UnaryOp::Deref && !pointer => {
                (e, pointer) = (exprs.operand(e), true);
            }
            ExprKind::UnaryOperator if exprs.unary_op(e) == UnaryOp::AddrOf && pointer => {
                (e, pointer) = (exprs.operand(e), false);
            }
            ExprKind::BinaryOperator
                if pointer && matches!(exprs.binary_op(e), BinaryOp::Add | BinaryOp::Sub) =>
            {
                let [a, b] = exprs.operands(e);
                e = if ast.types.is_pointer(exprs.get(a).ty()) { a } else { b };
            }
            ExprKind::BinaryOperator if exprs.binary_op(e) == BinaryOp::Comma => {
                e = exprs.operands(e)[1];
            }
            ExprKind::ConditionalOperator | ExprKind::BinaryConditionalOperator => {
                return UnsizedElement::ByArm(e, pointer);
            }
            // `std::as_const(a[1])`, `*std::addressof(a[1])`.
            ExprKind::CallExpr => {
                let mut args = ast.lists.iter::<ExprId>(exprs.call_args(e));
                let (Some(x), None) = (args.next(), args.next()) else {
                    return UnsizedElement::No;
                };
                let Some(d) = regs::direct_callee(ast, e) else { return UnsizedElement::No };
                let addressof = kiln_ast::decl::builtin::ADDRESSOF;
                if pointer == exprs.get(e).value_category().is_glvalue()
                    || ast.decls.builtin_id(d) != Some(addressof) && !is_std_builtin(ast, d)
                {
                    return UnsizedElement::No;
                }
                (e, pointer) = (x, false);
            }
            k if k.is_cast() => match exprs.cast_kind(e) {
                CastKind::NoOp => e = exprs.operand(e),
                CastKind::LValueBitCast if !pointer => e = exprs.operand(e),
                CastKind::ArrayToPointerDecay if pointer => {
                    let array = skip_parens(ast, exprs.operand(e));
                    let ty = exprs.get(array).ty();
                    let flexible = exprs.get(array).kind() == ExprKind::MemberExpr
                        && ast.decls.field(exprs.decl(array)).is_some();
                    return match ast.types.canonical_view(ty) {
                        TypeView::IncompleteArray(_) if !flexible => UnsizedElement::Yes,
                        _ => UnsizedElement::No,
                    };
                }
                _ => return UnsizedElement::No,
            },
            _ => return UnsizedElement::No,
        }
    }
}

pub(crate) fn skip_parens(ast: &kiln_ast::Ast, mut e: ExprId) -> ExprId {
    loop {
        match ast.exprs.get(e).kind() {
            ExprKind::ParenExpr => e = ast.exprs.operand(e),
            // GNU `__extension__` is transparent (clang `IgnoreParens`).
            ExprKind::UnaryOperator if ast.exprs.unary_op(e) == UnaryOp::Extension => {
                e = ast.exprs.operand(e);
            }
            ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr
                if ast.exprs.selected_operand(e).is_some() =>
            {
                e = ast.exprs.selected_operand(e).expect("guarded");
            }
            ExprKind::SubstNonTypeTemplateParmExpr => e = ast.exprs.subst_replacement(e),
            // [over.match.oper]/8: the rewritten form is its semantic
            // expression.
            ExprKind::CXXRewrittenBinaryOperator => e = ast.exprs.rewritten_semantic(e),
            _ => break,
        }
    }
    e
}

/// The declaration whose alignment `alignof` expression `e` has: the operand
/// (under parentheses) is a `DeclRefExpr` or `MemberExpr`. `None` for a type
/// operand and for any other expression, which have their type's alignment.
#[must_use]
pub fn alignof_operand_decl(ast: &kiln_ast::Ast, e: ExprId) -> Option<DeclId> {
    if ast.exprs.trait_type_arg(e).is_some() {
        return None;
    }
    let op = skip_parens(ast, ExprId::new(ast.exprs.get(e).a()));
    match ast.exprs.get(op).kind() {
        ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
            let d = ast.exprs.decl(op);
            // The alignment of the declaration a using-declaration
            // named, not one a later redeclaration adds: clang never
            // counts that one, GCC not in every context (WP-5941,
            // docs/status/deviations.md).
            let found = ast.exprs.decl_ref_extra(op).and_then(|x| x.found_decl);
            let named = found.map(|f| ast.strip_shadow(f));
            Some(named.filter(|&n| ast.first(n) == ast.first(d)).unwrap_or(d))
        }
        _ => None,
    }
}

/// The holding variables of decomposition `d`'s tuple-like bindings
/// ([dcl.struct.bind]/4), in order; empty for any other declaration.
pub(crate) fn holding_vars(ast: &kiln_ast::Ast, d: DeclId) -> Vec<DeclId> {
    ast.decls.decomp_bindings(d).map_or_else(Vec::new, |l| {
        ast.lists.iter::<DeclId>(l).filter_map(|b| ast.decls.binding_var(b)).collect()
    })
}

/// Whether `q` is a literal type ([basic.types.general]/10), as sema
/// records it for each class (`DefinitionBits::LITERAL`).
pub(crate) fn is_literal_type(ast: &kiln_ast::Ast, q: QualType) -> bool {
    let mut t = q;
    while let Some(e) = ast.types.element(t) {
        t = e;
    }
    let TypeView::Record(r) = ast.types.canonical_view(t) else { return true };
    ast.definition(r).and_then(|d| ast.decls.record(d)).is_none_or(|x| {
        !x.defn.contains(kiln_ast::decl::DefinitionBits::COMPLETE)
            || x.defn.contains(kiln_ast::decl::DefinitionBits::LITERAL)
    })
}

/// Whether `d` is a variable with automatic storage duration.
pub(crate) fn is_local_var(ast: &kiln_ast::Ast, d: DeclId) -> bool {
    let n = ast.decls.get(d);
    match n.kind() {
        DeclKind::ParmVar => true,
        DeclKind::Var => {
            let Some(v) = ast.decls.var(d) else { return false };
            matches!(v.spec.storage(), VarStorage::None | VarStorage::Register)
                && v.spec.tls() == kiln_ast::decl::TlsKind::None
                && n.ctx().is_some_and(|c| ast.decls.get(c).kind().is_function())
        }
        _ => false,
    }
}

/// Whether structured binding `b` names a subobject of (or, tuple-like,
/// the referent of a holding variable of) an automatic decomposition:
/// what a reflection of it read by `extract`/`constant_of` finds in a
/// live frame (spec/oven.md "Reflected locals", WP-2161). A bit-field
/// binding has no address, and one of a vector or complex value names
/// no addressable member: neither is.
pub(crate) fn is_local_binding(ast: &kiln_ast::Ast, b: DeclId) -> bool {
    if ast.decls.get(b).kind() != DeclKind::Binding {
        return false;
    }
    let (Some(e), Some(x)) = (ast.decls.binding_decomp(b), ast.decls.binding_expr(b)) else {
        return false;
    };
    if !is_local_var(ast, e) || ast.exprs.get(x).object_kind() == ObjectKind::BitField {
        return false;
    }
    if ast.decls.binding_var(b).is_some() {
        return true;
    }
    let Some(t) = ast.decls.get(e).ty() else { return false };
    let t = ast.types.canonical(t);
    let t = if ast.types.is_reference(t) { ast.types.pointee(t).unwrap_or(t) } else { t };
    ast.types.is_array(t) || matches!(ast.types.canonical_view(t), TypeView::Record(_))
}

impl Oven {
    /// The function index of `d` (a stub until first called).
    pub(crate) fn func_index(&mut self, ast: &kiln_ast::Ast, d: DeclId) -> u32 {
        let d = ast.first(d);
        if let Some(&i) = self.func_map.get(&d) {
            return i;
        }
        let i = self.funcs.len() as u32;
        self.funcs.push(Func {
            decl: Some(d),
            entry: UNCOMPILED,
            state: FState::Stub,
            nregs: 0,
            ret: RetKind::Void,
            params: Vec::new(),
            memo: false,
            this_reg: None,
            this_ty: None,
            base_obj: false,
            structor: false,
            light: false,
            code_end: 0,
            inline: false,
        });
        self.func_map.insert(d, i);
        i
    }

    /// The function index of the base-object variant of constructor or
    /// destructor `d` of a class with virtual bases ([class.base.init]/7:
    /// only the most derived class's constructor initializes them;
    /// [class.dtor]/13 likewise destroys them).
    pub(crate) fn func_index_base(&mut self, ast: &kiln_ast::Ast, d: DeclId) -> u32 {
        let d = ast.first(d);
        if let Some(&i) = self.base_funcs.get(&d) {
            return i;
        }
        let i = self.funcs.len() as u32;
        self.funcs.push(Func {
            decl: Some(d),
            entry: UNCOMPILED,
            state: FState::Stub,
            nregs: 0,
            ret: RetKind::Void,
            params: Vec::new(),
            memo: false,
            this_reg: None,
            this_ty: None,
            base_obj: true,
            structor: false,
            light: false,
            code_end: 0,
            inline: false,
        });
        self.base_funcs.insert(d, i);
        i
    }

    /// The global index of variable `d`.
    pub(crate) fn global_index(&mut self, ast: &kiln_ast::Ast, d: DeclId) -> u32 {
        let d = ast.first(d);
        if let Some(&i) = self.global_map.get(&d) {
            return i;
        }
        let i = self.globals.len() as u32;
        self.globals.push(Global { kind: GKind::Var(d), state: GState::Unresolved, slot: 0 });
        self.global_map.insert(d, i);
        i
    }

    /// A global for the closure member a by-copy capture of `d` (of type
    /// `ty`) names outside a call of its lambda ([`GKind::Capture`]): one
    /// per compiled name, all resolving to one object per variable.
    pub(crate) fn capture_global(&mut self, d: DeclId, ty: OTy) -> u32 {
        let i = self.globals.len() as u32;
        self.globals.push(Global {
            kind: GKind::Capture(d, ty),
            state: GState::Unresolved,
            slot: 0,
        });
        i
    }

    /// A global for variable `d` named where its value is not
    /// constexpr-representable ([`GKind::Unrepresentable`]): one per
    /// compiled name.
    pub(crate) fn unrepresentable_global(&mut self, d: DeclId) -> u32 {
        let i = self.globals.len() as u32;
        self.globals.push(Global {
            kind: GKind::Unrepresentable(d),
            state: GState::Unresolved,
            slot: 0,
        });
        i
    }

    /// The string literal object of `StringLiteral` expr `e`: one object
    /// per expression, so `"a" == "a"` compares distinct objects (the
    /// pool's ids are storage dedup only; spec/ast.md §9.1).
    pub(crate) fn string_expr_index(&mut self, e: ExprId, s: StringLitId, ty: OTy) -> u32 {
        if let Some(&i) = self.lit_exprs.get(&e) {
            return i;
        }
        let i = self.globals.len() as u32;
        self.globals.push(Global {
            kind: GKind::Str(s, ty, Some(e)),
            state: GState::Unresolved,
            slot: 0,
        });
        self.lit_exprs.insert(e, i);
        i
    }

    /// Compiles a top-level thunk evaluating `e`: a scalar result in
    /// register 0, or the address of the result object (whose origin is
    /// `object`, else a temporary) in register 0. With `addr` (a glvalue
    /// immediate invocation, [`Oven::evaluate`]), the address of the
    /// entity glvalue `e` designates, as for a reference's initializer.
    pub(crate) fn compile_thunk(
        &mut self,
        b: &mut dyn SemaBridge,
        e: ExprId,
        object: Option<DeclId>,
        addr: bool,
    ) -> u32 {
        let root = self.srcloc_root.take();
        if let Some(s) = root {
            // A fold of a part of the use's initializer is made once per
            // use ([`Oven::fold_rvalue_in`]): neither read nor kept here.
            if s.own_pos
                && let Some(&f) = self.thunks_at.get(&(e, s.at, addr))
            {
                return f;
            }
        } else if let Some(&f) = self.thunks.get(&(e, object, addr)) {
            // Keyed by the object too: a variable's initializer compiles
            // differently from a fold of the same expression (a
            // reference's binds its referent's address where the fold
            // reads its value; extended temporaries are the variable's).
            // A fold first (sema's check of an initializer's immediate
            // invocations) must not answer for the initialization (WP-640).
            return f;
        }
        #[cfg(feature = "op-stats")]
        crate::trial_stats::note_thunk();
        let idx = self.funcs.len() as u32;
        self.funcs.push(Func {
            decl: None,
            entry: UNCOMPILED,
            state: FState::Stub,
            nregs: 0,
            ret: RetKind::Void,
            params: Vec::new(),
            memo: false,
            this_reg: None,
            this_ty: None,
            base_obj: false,
            structor: false,
            light: false,
            code_end: 0,
            inline: false,
        });
        let glvalue = b.ast().exprs.get(e).value_category().is_glvalue();
        let ref_ty = match object.filter(|&d| is_reference_var(b.ast(), d)) {
            // A reference's initializer: the address of its referent.
            Some(d) => Some(b.ast().decls.get(d).ty().unwrap_or(QualType::INT)),
            // A glvalue immediate invocation: the address it designates.
            None if addr && glvalue && object.is_none() => {
                let q = b.ast().exprs.get(e).ty();
                b.lvalue_ref_to(q)
            }
            None => None,
        };
        let mut c = Compiler::new(self, b);
        c.srcloc = root;
        let entry = c.here();
        let ty = c.ety(e);
        if let Some(d) = object {
            c.begin_static_extended(e, d);
            if ref_ty.is_none() {
                c.decl_lambda = decl_lambda(c.b.ast(), e);
            }
        }

        let ret = if let Some(q) = ref_ty {
            let rt = c.ty(q);
            let r = c.reg();
            c.bind_ref(e, r);
            c.emit(Op::Ret, 1, &[r]);
            RetKind::Scalar(rt)
        } else if c.o.types.has_opaque(ty) {
            c.trap(e, "");
            c.emit(Op::Ret, 0, &[0]);
            RetKind::Void
        } else if c.o.types.is_aggregate(ty) {
            let origin = match object {
                Some(d) => Origin::Var(d),
                None => Origin::Temp(e),
            };
            let r = c.reg();
            c.alloc(r, ty, origin, false, e);
            if glvalue {
                let p = c.lv_mem(e, Access::Read);
                c.emit_at(Op::Copy, 1, &[r, p, ty.0], e);
            } else {
                if let Some(d) = object {
                    // While its initializer runs, the variable names the
                    // object under construction (WP-1100, [basic.life]/1):
                    // its members initialized so far can be read
                    // (`constexpr P p{1, p.x + 1};`).
                    let g = c.o.global_index(c.b.ast(), d);
                    c.emit(Op::BindObject, 0, &[r, g]);
                }
                c.init(e, r, ty);
            }
            c.emit(Op::Ret, 0, &[r]);
            RetKind::Sret(ty)
        } else if c.o.types.kind(ty) == TyKind::Void {
            c.effect(e);
            c.emit(Op::Ret, 0, &[0]);
            RetKind::Void
        } else if glvalue {
            // The value of a scalar glvalue (sema's speculative folds of
            // an operand before its lvalue-to-rvalue conversion).
            let r = c.reg();
            let p = c.lv(e, Access::Read);
            c.load(p, ty, ak::READ, e, r);
            c.emit(Op::Ret, 1, &[r]);
            RetKind::Scalar(ty)
        } else {
            let r = c.reg();
            c.addr_int_target(e);
            c.rv_into(e, r);
            c.addr_int_at = None;
            c.addr_int_ops.clear();
            c.emit(Op::Ret, 1, &[r]);
            RetKind::Scalar(ty)
        };
        let nregs = c.end_unit();
        let f = &mut self.funcs[idx as usize];
        f.entry = entry;
        f.state = FState::Ready;
        f.nregs = nregs;
        f.ret = ret;
        match root {
            Some(s) => {
                if s.own_pos {
                    self.thunks_at.insert((e, s.at, addr), idx);
                }
                self.last_thunk = None;
            }
            None => {
                self.thunks.insert((e, object, addr), idx);
                self.note_thunk(idx, (e, object, addr));
            }
        }
        idx
    }

    /// The function of [`Oven::evaluate_chars`]: in one scope, `size`,
    /// then `data` (a pointer to characters), then `bi::MSG_CHARS`;
    /// returns the size. Not cached (a failed `static_assert` is
    /// evaluated once).
    pub(crate) fn compile_chars(
        &mut self,
        b: &mut dyn SemaBridge,
        size: ExprId,
        data: ExprId,
    ) -> u32 {
        let idx = self.funcs.len() as u32;
        self.funcs.push(Func {
            decl: None,
            entry: UNCOMPILED,
            state: FState::Stub,
            nregs: 0,
            ret: RetKind::Void,
            params: Vec::new(),
            memo: false,
            this_reg: None,
            this_ty: None,
            base_obj: false,
            structor: false,
            light: false,
            code_end: 0,
            inline: false,
        });
        let mut c = Compiler::new(self, b);
        let entry = c.here();
        let size_ty = c.ety(size);
        let data_ty = c.ety(data);
        let ct = match c.kind(data_ty) {
            TyKind::Ptr(t) => t,
            _ => data_ty,
        };
        c.open_scope(&[], true);
        let n = c.reg();
        c.rv_into(size, n);
        let p = c.reg();
        c.rv_into(data, p);
        let loc = c.begin(data);
        c.emit_site(Op::Builtin, crate::kbc::bi::MSG_CHARS, &[n, n, p, p, ct.0, 0], data, loc);
        c.close_scope();
        c.emit(Op::Ret, 1, &[n]);
        let nregs = c.end_unit();
        let f = &mut self.funcs[idx as usize];
        f.entry = entry;
        f.state = FState::Ready;
        f.nregs = nregs;
        f.ret = RetKind::Scalar(size_ty);
        idx
    }

    /// The function of [`Oven::fold_object_size`] (WP-808): in one
    /// scope, clang's `tryEvaluateBuiltinObjectSize` of pointer `p` for
    /// type `ty` ([`Compiler::object_size`] without the side-effect
    /// default); returns the size as a `size_t`. Not cached (each
    /// `pass_object_size` argument is folded once).
    pub(crate) fn compile_object_size(
        &mut self,
        b: &mut dyn SemaBridge,
        p: ExprId,
        ty: u32,
    ) -> u32 {
        let idx = self.funcs.len() as u32;
        self.funcs.push(Func {
            decl: None,
            entry: UNCOMPILED,
            state: FState::Stub,
            nregs: 0,
            ret: RetKind::Void,
            params: Vec::new(),
            memo: false,
            this_reg: None,
            this_ty: None,
            base_obj: false,
            structor: false,
            light: false,
            code_end: 0,
            inline: false,
        });
        let size_t = QualType::unqual(b.ast().types.target().size_t);
        let mut c = Compiler::new(self, b);
        let entry = c.here();
        let st = c.ty(size_t);
        c.open_scope(&[], true);
        let t = c.reg();
        c.konst(t, u128::from(ty & 3));
        let n = c.reg();
        let begin = c.begin(p);
        c.object_size(p, p, t, n, begin, false, Some(ty & 3));
        c.close_scope();
        c.emit(Op::Ret, 1, &[n]);
        let nregs = c.end_unit();
        let f = &mut self.funcs[idx as usize];
        f.entry = entry;
        f.state = FState::Ready;
        f.nregs = nregs;
        f.ret = RetKind::Scalar(st);
        idx
    }

    /// The function of [`Oven::evaluate_with_params`]: in one scope, each
    /// parameter of `binds` initialized from its argument (a reference
    /// bound, an object initialized as a local variable), then `cond`
    /// (`None`: `true`); returns its value. Not cached.
    pub(crate) fn compile_subst(
        &mut self,
        b: &mut dyn SemaBridge,
        cond: Option<ExprId>,
        binds: &[(DeclId, ExprId)],
    ) -> u32 {
        let idx = self.funcs.len() as u32;
        self.funcs.push(Func {
            decl: None,
            entry: UNCOMPILED,
            state: FState::Stub,
            nregs: 0,
            ret: RetKind::Void,
            params: Vec::new(),
            memo: false,
            this_reg: None,
            this_ty: None,
            base_obj: false,
            structor: false,
            light: false,
            code_end: 0,
            inline: false,
        });
        let mut c = Compiler::new(self, b);
        let entry = c.here();
        let n = c.reg();
        c.open_scope(&[], true);
        for &(d, arg) in binds {
            let q = c.b.ast().decls.get(d).ty().unwrap_or(QualType::INT);
            let r = c.reg();
            if c.b.ast().types.is_reference(q) {
                c.bind_ref(arg, r);
            } else {
                let ty = c.ty(q);
                c.alloc_var(r, ty, d, false);
                c.init(arg, r, ty);
                c.end_local_init(d, r, ty);
            }
            c.locals.insert(d, Local::Mem(r));
        }
        let ty = match cond {
            Some(e) => {
                let ty = c.ety(e);
                c.rv_into(e, n);
                ty
            }
            None => {
                c.konst(n, 1);
                c.ty(QualType::BOOL)
            }
        };
        c.close_scope();
        c.emit(Op::Ret, 1, &[n]);
        let nregs = c.end_unit();
        let f = &mut self.funcs[idx as usize];
        f.entry = entry;
        f.state = FState::Ready;
        f.nregs = nregs;
        f.ret = RetKind::Scalar(ty);
        idx
    }

    /// Compiles `cond` with local scalar variable `var` initialized from
    /// parameter register 0 (supplied in `regs[fb]` by [`Oven::eval_with_int`]).
    /// Not cached.
    pub(crate) fn compile_with_int(
        &mut self,
        b: &mut dyn SemaBridge,
        cond: ExprId,
        var: DeclId,
    ) -> u32 {
        let idx = self.funcs.len() as u32;
        self.funcs.push(Func {
            decl: None,
            entry: UNCOMPILED,
            state: FState::Stub,
            nregs: 0,
            ret: RetKind::Void,
            params: Vec::new(),
            memo: false,
            this_reg: None,
            this_ty: None,
            base_obj: false,
            structor: false,
            light: false,
            code_end: 0,
            inline: false,
        });
        let mut c = Compiler::new(self, b);
        let entry = c.here();
        let p = c.reg();
        let q = c.b.ast().decls.get(var).ty().unwrap_or(QualType::INT);
        let vty = c.ty(q);
        debug_assert!(
            c.o.types.size(vty) <= 16,
            "compile_with_int requires a scalar integer type <= 128 bits"
        );
        let m = c.reg();
        let out = c.reg();
        c.open_scope(&[], true);
        c.alloc_var(m, vty, var, false);
        c.emit(Op::InitStore, 0, &[m, p, vty.0]);
        c.end_local_init(var, m, vty);
        c.locals.insert(var, Local::Mem(m));
        let ty = c.ety(cond);
        c.rv_into(cond, out);
        c.close_scope();
        c.emit(Op::Ret, 1, &[out]);
        let nregs = c.end_unit();
        let f = &mut self.funcs[idx as usize];
        f.entry = entry;
        f.state = FState::Ready;
        f.nregs = nregs;
        f.ret = RetKind::Scalar(ty);
        f.code_end = self.code.len() as u32;
        idx
    }

    /// The function of a potential-constant frame job (`frame.rs`,
    /// WP-1150): register 0 its result, registers 1 to `decls.len()` the
    /// addresses of the objects of `decls` (each variable designates its
    /// object), then the object [`crate::frame::FrameHow::Init`]
    /// initializes. Returns `e`'s value, or `true` once `e` is evaluated
    /// for its side effects or has initialized the object.
    pub(crate) fn compile_frame(
        &mut self,
        b: &mut dyn SemaBridge,
        e: ExprId,
        decls: &[DeclId],
        how: crate::frame::FrameHow,
    ) -> u32 {
        use crate::frame::FrameHow;
        let idx = self.funcs.len() as u32;
        self.funcs.push(Func {
            decl: None,
            entry: UNCOMPILED,
            state: FState::Stub,
            nregs: 0,
            ret: RetKind::Void,
            params: Vec::new(),
            memo: false,
            this_reg: None,
            this_ty: None,
            base_obj: false,
            structor: false,
            light: false,
            code_end: 0,
            inline: false,
        });
        let mut c = Compiler::new(self, b);
        let entry = c.here();
        let n = c.reg();
        for &d in decls {
            let r = c.reg();
            c.locals.insert(d, Local::Mem(r));
        }
        let target = c.reg();
        c.open_scope(&[], true);
        let ty = match how {
            FrameHow::Value => {
                let ty = c.ety(e);
                c.rv_into(e, n);
                ty
            }
            FrameHow::Discard => {
                c.effect(e);
                c.konst(n, 1);
                c.ty(QualType::BOOL)
            }
            FrameHow::Init(d, ty) => {
                c.locals.insert(d, Local::Mem(target));
                c.init(e, target, ty);
                c.konst(n, 1);
                c.ty(QualType::BOOL)
            }
            FrameHow::Loop(s) => {
                // The loop's own locals live where a function body's
                // would (WP-1163).
                c.scan(s, &[]);
                c.stmt(s);
                c.konst(n, 1);
                c.ty(QualType::BOOL)
            }
        };
        c.close_scope();
        c.emit(Op::Ret, 1, &[n]);
        let nregs = c.end_unit();
        let f = &mut self.funcs[idx as usize];
        f.entry = entry;
        f.state = FState::Ready;
        f.nregs = nregs;
        f.ret = RetKind::Scalar(ty);
        idx
    }

    /// A function calling function `f` without arguments at `at`
    /// ([`crate::Oven::evaluate_call`]), returning what it returns: `None`
    /// if `f` has parameters or returns a reference, or an aggregate
    /// unless `aggregate` (an evaluation session's stub).
    pub(crate) fn compile_call(
        &mut self,
        b: &mut dyn SemaBridge,
        f: DeclId,
        at: Loc,
        aggregate: bool,
    ) -> Option<u32> {
        let ast = b.ast();
        let fty = ast.decls.get(f).ty()?;
        let TypeView::Function(p) = ast.types.canonical_view(fty) else { return None };
        let ret_q = p.ret();
        if p.num_params() != 0 || p.variadic() || ast.types.is_reference(ret_q) {
            return None;
        }
        let fi = self.func_index(b.ast(), f);
        let mut c = Compiler::new(self, b);
        let rty = c.ty(ret_q);
        let void = c.o.types.kind(rty) == TyKind::Void;
        if c.o.types.is_aggregate(rty) {
            if !aggregate {
                return None;
            }
            // A class result (an evaluation session's entry,
            // spec/eval-session.md §4.1): the stub's frame holds the
            // result object (the entry frame keeps its objects after
            // returning), whose address the stub returns.
            let entry = c.here();
            let r = c.reg();
            let base = c.reg();
            let oi = c.o.push_origin(Origin::None);
            c.emit_loc(Op::Alloc, 0, &[r, rty.0, oi], at);
            c.emit(Op::Mov, 0, &[base, r]);
            c.emit_loc(Op::Call, 0, &[fi, base], at);
            c.emit(Op::Ret, 0, &[r]);
            let nregs = c.end_unit();
            let idx = self.funcs.len() as u32;
            self.funcs.push(Func {
                decl: None,
                entry,
                state: FState::Ready,
                nregs,
                ret: RetKind::Sret(rty),
                params: Vec::new(),
                memo: false,
                this_reg: None,
                this_ty: None,
                base_obj: false,
                structor: false,
                light: false,
                code_end: 0,
                inline: false,
            });
            return Some(idx);
        }
        let entry = c.here();
        let n = c.reg();
        c.emit_loc(Op::Call, 0, &[fi, n], at);
        c.emit(Op::Ret, u32::from(!void), &[n]);
        let nregs = c.end_unit();
        let idx = self.funcs.len() as u32;
        self.funcs.push(Func {
            decl: None,
            entry,
            state: FState::Ready,
            nregs,
            ret: if void { RetKind::Void } else { RetKind::Scalar(rty) },
            params: Vec::new(),
            memo: false,
            this_reg: None,
            this_ty: None,
            base_obj: false,
            structor: false,
            light: false,
            code_end: 0,
            inline: false,
        });
        Some(idx)
    }

    /// A function destroying the object of type `ty` whose address is in
    /// its register 0 (the constant destruction of `constexpr` variable
    /// `d`, [dcl.constexpr]/6), or `None` if destroying it does nothing.
    pub(crate) fn compile_destroy(
        &mut self,
        b: &mut dyn SemaBridge,
        d: DeclId,
        ty: OTy,
    ) -> Option<u32> {
        let mut c = Compiler::new(self, b);
        let f = c.dtor_of(ty)?;
        let entry = c.here();
        let p = c.reg();
        debug_assert_eq!(p, 0);
        // clang's `in call to 'v.~T()'` points at the variable.
        let loc = c.b.ast().decls.get(d).loc();
        c.emit_loc(Op::PushCleanup, 0, &[p, f, ty.0], loc);
        c.emit(Op::Ret, 1, &[p]);
        let nregs = c.end_unit();
        let idx = self.funcs.len() as u32;
        self.funcs.push(Func {
            decl: None,
            entry,
            state: FState::Ready,
            nregs,
            ret: RetKind::Void,
            params: Vec::new(),
            memo: false,
            this_reg: None,
            this_ty: None,
            base_obj: false,
            structor: false,
            light: false,
            code_end: 0,
            inline: false,
        });
        Some(idx)
    }

    /// Compiles the conversion function `d` of a closure type to pointer to
    /// function: it returns the address of `target`
    /// ([expr.prim.lambda.closure]/8).
    fn compile_closure_conversion(
        &mut self,
        b: &mut dyn SemaBridge,
        idx: u32,
        d: DeclId,
        target: DeclId,
    ) {
        let ast = b.ast();
        let fty = ast.decls.get(d).ty().unwrap_or(QualType::INT);
        let ret_q = match ast.types.canonical_view(fty) {
            TypeView::Function(p) => p.ret(),
            _ => QualType::INT,
        };
        let f = self.func_index(b.ast(), target);
        let mut c = Compiler::new(self, b);
        let rty = c.ty(ret_q);
        let this_reg = c.reg();
        let entry = c.here();
        let r = c.reg();
        c.konst(r, u128::from(fn_ptr(f)));
        c.emit(Op::Ret, 1, &[r]);
        let nregs = c.end_unit();
        let cls = {
            let ast = c.b.ast();
            ast.decls.get(d).ctx().and_then(|k| ast.decls.get(ast.first(k)).ty())
        };
        let this_ty = cls.map(|q| c.ty(q));
        let f = &mut self.funcs[idx as usize];
        f.entry = entry;
        f.state = FState::Ready;
        f.nregs = nregs;
        f.ret = RetKind::Scalar(rty);
        f.params = Vec::new();
        f.memo = false;
        f.this_reg = Some(this_reg);
        f.this_ty = this_ty;
    }

    /// Compiles function `idx` if it can be: sets its state. In an
    /// evaluation session, through `Oven::session_compile`.
    pub(crate) fn compile_func(&mut self, b: &mut dyn SemaBridge, idx: u32) {
        if self.sess.is_some() {
            self.session_compile(b, idx);
            return;
        }
        self.compile_func_body(b, idx);
    }

    /// [`Oven::compile_func`] itself.
    pub(crate) fn compile_func_body(&mut self, b: &mut dyn SemaBridge, idx: u32) {
        #[cfg(feature = "op-stats")]
        crate::trial_stats::note_func();
        let Some(d) = self.funcs[idx as usize].decl else { return };
        let ast = b.ast();
        let Some(fd) = ast.decls.function(ast.latest(d)) else {
            self.funcs[idx as usize].state = FState::NotConstexpr;
            return;
        };
        let spec = fd.spec;
        if spec.is_deleted() {
            self.funcs[idx as usize].state = FState::Deleted;
            return;
        }
        // A closure's conversion function and static invoker have no body
        // (spec/sema-lambda.md §Evaluation): the conversion returns the
        // invoker; the invoker runs the call operator's body without `this`.
        let thunk = ast.closure_thunk(ast.latest(d));
        if let Some(ClosureThunk::Conversion { target }) = thunk {
            // Not constexpr before C++17 (WP-1666).
            if spec.constexpr_kind() == ConstexprKind::None {
                self.funcs[idx as usize].state = FState::NotConstexpr;
                return;
            }
            self.compile_closure_conversion(b, idx, d, target);
            return;
        }
        let (d, invoker) = match thunk {
            Some(ClosureThunk::Invoker { call_op }) => (call_op, true),
            _ => (d, false),
        };
        let ast = b.ast();
        let Some(fd) = ast.decls.function(ast.latest(d)) else {
            self.funcs[idx as usize].state = FState::NotConstexpr;
            return;
        };
        if fd.spec.constexpr_kind() == ConstexprKind::None {
            self.funcs[idx as usize].state = FState::NotConstexpr;
            return;
        }
        self.funcs[idx as usize].state = FState::Compiling;
        // The cost split (`crate::split`): instantiating the body is a
        // bridge callback, compiling it is not.
        let phase = self.hooks.split_phase(crate::split::Phase::Bridge);
        let body = b.ensure_body(d, self);
        if phase.is_some() {
            self.hooks.split_phase(crate::split::Phase::Compile);
        }
        let Some(body) = body else {
            self.funcs[idx as usize].state = FState::Undefined;
            return;
        };
        let ast = b.ast();
        let def = ast.definition(d).unwrap_or(d);
        let ast = b.ast();
        if ast.decls.get(def).has(kiln_ast::decl::DeclFlags::INVALID) {
            self.funcs[idx as usize].state = FState::Invalid;
            b.body_done(d, body);
            return;
        }
        let params: Vec<DeclId> = ast
            .decls
            .function(def)
            .map(|f| ast.lists.get(f.params).iter().map(|&p| DeclId::new(p)).collect())
            .unwrap_or_default();
        let fty = ast.decls.get(def).ty().unwrap_or(QualType::INT);
        let ret_q = match ast.types.canonical_view(fty) {
            TypeView::Function(p) => p.ret(),
            _ => QualType::INT,
        };
        let std_ice = is_std_is_constant_evaluated(ast, def);
        let std_construct =
            is_std_named(ast, def, "construct_at") || is_std_named(ast, def, "__construct_at");
        let base_obj = self.funcs[idx as usize].base_obj;
        let mut c = Compiler::new(self, b);
        c.base_obj = base_obj;
        c.std_ice = std_ice;
        c.std_construct = std_construct;
        let rty = c.ty(ret_q);
        let ret = if c.o.types.is_aggregate(rty) {
            RetKind::Sret(rty)
        } else if c.o.types.kind(rty) == TyKind::Void {
            RetKind::Void
        } else {
            RetKind::Scalar(rty)
        };
        c.ret = ret;
        c.ret_ref = c.b.ast().types.is_reference(ret_q);
        c.scan(body, &params);
        let contracts = c.scan_contracts(def);
        c.scan_inits(def);
        c.cur_fn = Some(def);
        c.cur_params.clone_from(&params);
        if matches!(ret, RetKind::Sret(_)) {
            c.reg();
        }
        let mut this_ty = None;
        if class::has_this(c.b.ast(), def) && !invoker {
            c.this_reg = Some(c.reg());
            let ast = c.b.ast();
            let cls = ast.decls.get(def).ctx().and_then(|k| ast.decls.get(ast.first(k)).ty());
            this_ty = cls.map(|q| c.ty(q));
        }
        let mut infos = Vec::with_capacity(params.len());
        for &p in &params {
            let q = c.b.ast().decls.get(p).ty().unwrap_or(QualType::INT);
            let ty = c.ty(q);
            let r = c.reg();
            let is_ref = c.b.ast().types.is_reference(q);
            let mem = !is_ref && (c.o.types.is_aggregate(ty) || c.mem_vars.contains(&p));
            infos.push(ParamInfo { decl: p, ty, reg: r, mem, is_ref });
        }
        let entry = c.here();
        for pi in &infos {
            if pi.is_ref || c.o.types.is_aggregate(pi.ty) {
                // The caller bound the reference or materialized the
                // argument; the register holds its address.
                c.locals.insert(pi.decl, Local::Mem(pi.reg));
            } else if pi.mem {
                let p = c.reg();
                c.alloc_var(p, pi.ty, pi.decl, false);
                c.emit(Op::InitStore, 0, &[p, pi.reg, pi.ty.0]);
                c.locals.insert(pi.decl, Local::Mem(p));
            } else {
                c.locals.insert(pi.decl, Local::Reg(pi.reg));
            }
        }
        // The function contract assertions ([dcl.contract.func]/7,
        // spec/contracts.md §6.4): the preconditions after the parameters
        // are initialized, before a constructor's ctor-initializers; the
        // postconditions at each return. A function without any pays
        // nothing.
        for (src, own) in std::mem::take(&mut c.contract_aliases) {
            if let Some(&l) = c.locals.get(&own) {
                c.locals.insert(src, l);
            }
        }
        for s in contracts {
            if c.b.ast().stmts.contract_kind(s) == kiln_ast::stmt::ContractKind::Pre {
                c.contract_check(s);
            } else {
                c.posts.push(s);
            }
        }
        let ast = c.b.ast();
        if ast.stmts.get(body).kind() == StmtKind::CXXTryStmt {
            // A function-try-block ([except.pre]/4): its handlers cover a
            // constructor's ctor-initializers and a destructor's
            // destruction of its subobjects ([except.handle]/13).
            let cdtor = matches!(
                ast.decls.get(def).kind(),
                DeclKind::CXXConstructor | DeclKind::CXXDestructor
            );
            c.lambda_prologue(def);
            c.try_stmt(body, cdtor.then_some(def));
        } else {
            c.member_prologue(def);
            c.lambda_prologue(def);
            c.stmt(body);
        }
        // Falling off the end ([stmt.return]/4).
        if ret == RetKind::Void {
            if !c.posts.is_empty() {
                c.check_posts(None);
            }
            c.emit(Op::Ret, 0, &[0]);
        } else {
            let ast = c.b.ast();
            let end = match ast.stmts.get(body).kind() {
                StmtKind::CXXTryStmt => {
                    let hs = ast.stmts.try_handlers(body);
                    let last = ast.lists.iter::<StmtId>(hs).last();
                    last.map_or(ast.stmts.try_block(body), |h| ast.stmts.catch_block(h))
                }
                _ => body,
            };
            let loc = ast.stmts.rbrace(end);
            c.trap_loc(loc, "control reached end of constexpr function".into());
        }
        let end = c.o.code.len();
        let nregs = c.end_unit();
        let this_reg = c.this_reg;
        let memo = c.o.budget.memo_entries > 0
            && !c.uses_cc
            && this_reg.is_none()
            && !matches!(ret, RetKind::Sret(_) | RetKind::Void)
            && infos.len() <= 4
            && infos.iter().all(|p| {
                // An `info` parameter is its id's bits, as stable a key as
                // an integer (spec/reflection.md §3.6).
                matches!(c.o.types.scal(p.ty), Some(Scal::Int { .. } | Scal::Bool | Scal::Float(_)))
                    || matches!(c.o.types.kind(p.ty), TyKind::Reflection)
            })
            && !matches!(ret, RetKind::Scalar(t) if c.o.types.scal(t) == Some(Scal::Ptr));
        let steps = std::mem::take(&mut c.ctor_steps);
        if steps.is_empty() {
            self.ctor_steps.remove(&idx);
        } else {
            self.ctor_steps.insert(idx, steps.into_boxed_slice());
        }
        let structor = matches!(
            b.ast().decls.get(def).kind(),
            DeclKind::CXXConstructor | DeclKind::CXXDestructor
        );
        b.body_done(d, body);
        let light = !structor && !crate::kbc::makes_frame_object(&self.code, entry as usize, end);
        let f = &mut self.funcs[idx as usize];
        f.entry = entry;
        f.state = FState::Ready;
        f.nregs = nregs;
        f.ret = ret;
        f.params = infos;
        f.memo = memo;
        f.this_reg = this_reg;
        f.this_ty = this_ty;
        f.structor = structor;
        f.light = light;
        f.code_end = end as u32;
        f.inline = light
            && !memo
            && f.decl.is_some()
            && crate::kbc::inline::inlinable(&self.code, entry as usize, end).is_ok();
    }
}

/// What [`Compiler::unsized_enter`] found, for [`Compiler::unsized_read`].
#[derive(Clone, Copy)]
pub(crate) struct UnsizedRead {
    /// Whether the lvalue is an element of an array of unknown bound.
    element: bool,
    /// [`Compiler::read_arms`] outside.
    outer: Option<(ExprId, bool)>,
}

/// The walk length past which [`Compiler::begin`] memoizes: only a
/// left-recursive chain is longer.
const BEGIN_SHALLOW: usize = kiln_ast::ast::BEGIN_SHALLOW;

pub(crate) struct Compiler<'a> {
    pub o: &'a mut Oven,
    pub b: &'a mut dyn SemaBridge,
    next: u32,
    pub max: u32,
    locals: FxHashMap<DeclId, Local>,
    mem_vars: FxHashSet<DeclId>,
    /// The locals declared without an initializer that the pre-scan
    /// proved assigned before any other use ([`regs::assigned_first`]).
    assigned_vars: FxHashSet<DeclId>,
    /// The block-scope reference variables whose reflection the body
    /// takes (`^^r`): each also gets a frame object holding its
    /// referent's address, made with its block and ended with it, so
    /// `extract` finds it ([`Oven::meta_ref_local`]; spec/oven.md
    /// "Reflected locals"), with the register of that object once its
    /// scope made it (`u32::MAX` before). Empty for a body that reflects
    /// no reference.
    refl_refs: FxHashMap<DeclId, u32>,
    /// The begins [`Compiler::begin`] found by long walks (every node of a
    /// left-recursive chain begins where its innermost operand does).
    begin_memo: std::cell::RefCell<FxHashMap<ExprId, Loc>>,
    /// The parameters the function contract assertions name, paired with
    /// the definition's, when they were written on another declaration.
    contract_aliases: Vec<(DeclId, DeclId)>,
    pending: Vec<Loc>,
    breakables: Vec<Breakable>,
    /// The enclosing statement expressions: the start of the statement of
    /// each being evaluated, and how many breakables were open outside it
    /// (a `return`, or a `break`/`continue` leaving it, is unsupported).
    stmt_exprs: Vec<(Loc, usize)>,
    /// The enclosing switch statements, innermost last: the labels of
    /// each nested in sub-statements of its body (`None`: all its labels
    /// are direct children of the body).
    switches: Vec<Option<NestedLabels>>,
    /// Mark registers of the open scopes (`None`: allocates nothing).
    scopes: Vec<Option<u32>>,
    ret: RetKind,
    /// The function returns a reference (`ret` is the address).
    ret_ref: bool,
    /// The body creates temporaries (scopes are needed per statement).
    has_temps: bool,
    /// The postconditions checked at each return (spec/contracts.md
    /// §6.4; empty unless the function has some and the semantic checks).
    posts: Vec<StmtId>,
    /// The operator location of the innermost read-modify-write being
    /// compiled (clang reports union active-member faults there).
    rmw_loc: Option<Loc>,
    /// The access kind of the innermost read-modify-write (`ak::ASSIGN`,
    /// `ak::INCREMENT`, or `ak::DECREMENT`).
    rmw_ak: u32,
    /// Deferred union member activations and active-member checks for the
    /// lvalue chain currently being compiled (WP-3947): emitted once the full
    /// lvalue (including every subscript index) has been evaluated, right
    /// before the store, load, or read-modify-write.
    pending_unions: Vec<PendingUnion>,
    /// The evaluated common expressions of the enclosing GNU binary
    /// conditionals, keyed by the expression (an `OpaqueValueExpr` names
    /// its source).
    opaque: FxHashMap<ExprId, Opaque>,
    /// The operand places of the [`Place::Cond`]s.
    cond_places: Vec<[Place; 2]>,
    /// The exception object a handler's parameter is being initialized
    /// from (`compile/except.rs`).
    catch_obj: Option<u32>,
    /// The function being compiled is `std::is_constant_evaluated`.
    std_ice: bool,
    /// The function being compiled is `std::construct_at` (or libc++'s
    /// `std::__construct_at`): its placement new constructs `*location`
    /// ([specialized.construct]/2), a `T` whatever designator the
    /// `void *` argument lost (libc++ passes it through `__voidify`).
    std_construct: bool,
    /// The code reads the evaluation context (`Op::IsConstEval`): the
    /// function is not memoized.
    uses_cc: bool,
    /// The register holding `this` (a non-static member function).
    this_reg: Option<u32>,
    /// The object a default member initializer of an aggregate is
    /// initializing (its `this`, [class.mem.general]/11).
    this_override: Option<u32>,
    /// In a lambda call operator capturing `this` or `*this`: the
    /// captured `this` (the `this` of its body; `closure_reg` is the
    /// closure).
    lambda_this: Option<u32>,
    /// The `this` expression being compiled as the object expression of
    /// a class member access while no `this` is known (P2280R4,
    /// [expr.const]/10.1: it then designates an object of unknown value,
    /// `Compiler::this_expr`).
    this_postfix: Option<ExprId>,
    /// In a lambda call operator: the closure object (`this_reg`, or the
    /// explicit object parameter as the closure type).
    closure_reg: Option<u32>,
    /// While a structured binding named in a lambda body outside a call
    /// of the lambda compiles its expression: the variable it reads
    /// through that is not constexpr-representable there
    /// ([`Compiler::unrepresentable_here`]), and the binding's name (the
    /// site of the faulting access).
    unrep_var: Option<(DeclId, ExprId)>,
    /// The storage of the lifetime-extended temporaries of the variable
    /// being initialized, allocated before its initializer's cleanups
    /// scope (keyed by the `MaterializeTemporaryExpr`).
    ext_temps: FxHashMap<ExprId, u32>,
    /// The arguments of the `std::min`/`max` call being compiled after
    /// its `bi::MINMAX` declined, already evaluated: each with the
    /// register holding the address its reference parameter binds to
    /// (`Compiler::minmax_value`, `bind_ref`).
    bound_args: Vec<(ExprId, u32)>,
    /// The decomposition being initialized by [`Compiler::decl_held`].
    held: Option<class::Held>,
    /// Flags of the `ext_temps` in a conditional operator's arm.
    ext_flags: FxHashMap<ExprId, u32>,
    /// Local class objects declared `const`: allocated modifiable, made
    /// const once initialized ([class.ctor.general]/5).
    late_const: FxHashSet<DeclId>,
    /// The function being compiled (`None`: a thunk).
    cur_fn: Option<DeclId>,
    /// Compiling the base-object variant of a constructor or destructor
    /// ([`Func::base_obj`]).
    base_obj: bool,
    /// Its parameters (forwarded by an inheriting constructor).
    cur_params: Vec<DeclId>,
    /// The index register of the innermost `ArrayInitLoopExpr`.
    array_index: Option<u32>,
    /// The outermost default argument being compiled that holds a
    /// source-location builtin: the builtins in it take the values of
    /// that use (clang `SourceLocExprScopeGuard`; spec/oven.md, Builtins).
    srcloc: Option<SrcLocScope>,
    /// The lambda-expression initializing the variable a top-level thunk
    /// evaluates (through cleanups, an elidable copy, a materialized
    /// temporary and parentheses): at C++14 the one closure object of
    /// non-literal type the evaluation may create (clang
    /// `CheckLiteralType`'s `EvaluatingDecl` exception). WP-1666.
    decl_lambda: Option<ExprId>,
    /// Comma left operands not evaluated: the ignored values of the
    /// `__builtin_object_size` trial being compiled (WP-302).
    skip_effects: Vec<ExprId>,
    /// The glvalue (parentheses skipped) being compiled whose lvalue is
    /// used only by the access itself and never escapes: the operand of
    /// an lvalue-to-rvalue load, or the left operand of a discarded-value
    /// assignment, compound assignment or increment ([`Compiler::effect`]).
    /// A `.` member access, a base class cast, a `.*` object and an array
    /// subscript's decayed array pass it on to their object
    /// (`Compiler::pass_light`), and nothing else does,
    /// so a subscript it names is tagged only for its element step
    /// ([`Compiler::tag_array_base`], WP-3904).
    light_lv: Option<ExprId>,
    /// The conditional operator whose chosen arm is read, or (`true`) is the
    /// pointer read through.
    read_arms: Option<(ExprId, bool)>,
    /// The construction progress of the constructor being compiled
    /// ([`Oven::ctor_steps`]).
    ctor_steps: Vec<crate::CtorStep>,
    /// The list initializing a constructor's member (or an element of
    /// it) that records element steps ([`Oven::ctor_steps`]).
    elem_track: Option<ElemTrack>,
    /// The pointer-to-integer cast whose value is stored or returned
    /// directly (an initializer's or a fold's whole value): a fold that
    /// codegen lets keep addresses ([`Oven::set_fold_addr_int`]) gives it
    /// the operand's address (`cce::ADDR_INT`).
    addr_int_at: Option<ExprId>,
    /// The integer additions, subtractions and conversions between
    /// [`Compiler::addr_int_at`]'s cast and the whole value, in C
    /// (`Op::AddrInt`: they displace the address, C23 6.6p9).
    addr_int_ops: FxHashSet<ExprId>,
}

/// A list whose elements record construction steps: it initializes entry
/// `field` of the constructor's class, at `off` bytes from `this`.
#[derive(Clone, Copy)]
pub(crate) struct ElemTrack {
    pub(crate) list: ExprId,
    pub(crate) field: u32,
    pub(crate) off: u64,
}

/// A deferred union active-member operation recorded while evaluating an
/// lvalue chain (WP-3947): emitted in outermost-to-innermost order once all
/// subexpressions of the lvalue (such as array subscript indices) have been
/// evaluated.
#[derive(Clone, Copy)]
struct PendingUnion {
    /// Register holding the address of the union object.
    p: u32,
    /// Field index within `rt`.
    idx: u32,
    /// Union type.
    rt: OTy,
    /// Member access expression.
    e: ExprId,
    /// Diagnostic location for `ActiveCheck`.
    loc: Loc,
    /// `true` => `Op::SetActive`, `false` => `Op::ActiveCheck`.
    activate: bool,
    /// Access kind (`ak::ASSIGN`, `ak::READ`, `ak::INCREMENT`, `ak::DECREMENT`).
    akind: u32,
}

/// The value an `OpaqueValueExpr` stands for.
#[derive(Clone, Copy)]
enum Opaque {
    Rv(u32),
    Lv(Place),
}

impl<'a> Compiler<'a> {
    fn new(o: &'a mut Oven, b: &'a mut dyn SemaBridge) -> Self {
        Compiler {
            o,
            b,
            next: 0,
            max: 0,
            locals: FxHashMap::default(),
            mem_vars: FxHashSet::default(),
            assigned_vars: FxHashSet::default(),
            refl_refs: FxHashMap::default(),
            begin_memo: std::cell::RefCell::default(),
            contract_aliases: Vec::new(),
            pending: Vec::new(),
            rmw_loc: None,
            rmw_ak: ak::ASSIGN,
            pending_unions: Vec::new(),
            opaque: FxHashMap::default(),
            cond_places: Vec::new(),
            catch_obj: None,
            breakables: Vec::new(),
            stmt_exprs: Vec::new(),
            switches: Vec::new(),
            scopes: Vec::new(),
            ret: RetKind::Void,
            ret_ref: false,
            has_temps: false,
            posts: Vec::new(),
            std_ice: false,
            std_construct: false,
            uses_cc: false,
            this_reg: None,
            this_override: None,
            lambda_this: None,
            this_postfix: None,
            closure_reg: None,
            unrep_var: None,
            ext_temps: FxHashMap::default(),
            bound_args: Vec::new(),
            held: None,
            ext_flags: FxHashMap::default(),
            late_const: FxHashSet::default(),
            cur_fn: None,
            base_obj: false,
            cur_params: Vec::new(),
            array_index: None,
            srcloc: None,
            decl_lambda: None,
            skip_effects: Vec::new(),
            light_lv: None,
            read_arms: None,
            ctor_steps: Vec::new(),
            elem_track: None,
            addr_int_at: None,
            addr_int_ops: FxHashSet::default(),
        }
    }

    // ---- emission -------------------------------------------------------

    /// Ends the unit: pads the code (`kbc::pad`, so the VM's fetch window
    /// of its last instruction is in bounds) and returns its register
    /// count.
    fn end_unit(&mut self) -> u32 {
        crate::kbc::pad(&mut self.o.code, &mut self.o.padded);
        self.max
    }

    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let idx = self.o.step_locs.len() as u32;
        let n = self.pending.len() as u32;
        self.o.step_locs.append(&mut self.pending);
        self.o.code.push(Op::Step as u32 | n << 8);
        self.o.code.push(idx);
    }

    fn emit(&mut self, op: Op, aux: u32, args: &[u32]) -> usize {
        debug_assert_eq!(args.len(), op.operands(), "{op:?}");
        self.flush();
        let pc = self.o.code.len();
        self.o.code.push(op as u32 | aux << 8);
        self.o.code.extend_from_slice(args);
        pc
    }

    /// The place of the operand `x` of read-modify-write `op_e`.
    fn lv_rmw(&mut self, x: ExprId, op_e: ExprId) -> Place {
        let ast = self.b.ast();
        let ak = if ast.exprs.get(op_e).kind() == ExprKind::UnaryOperator {
            match ast.exprs.unary_op(op_e) {
                UnaryOp::PreInc | UnaryOp::PostInc => ak::INCREMENT,
                UnaryOp::PreDec | UnaryOp::PostDec => ak::DECREMENT,
                _ => ak::ASSIGN,
            }
        } else {
            ak::ASSIGN
        };
        let saved = self.rmw_loc.replace(ast.exprs.get(op_e).loc());
        let saved_ak = std::mem::replace(&mut self.rmw_ak, ak);
        let p = self.lv(x, Access::Rmw);
        self.rmw_ak = saved_ak;
        self.rmw_loc = saved;
        p
    }

    /// Emits all deferred union member activations and active-member checks
    /// recorded while evaluating an lvalue chain (WP-3947).
    fn flush_union_ops(&mut self, ops: Vec<PendingUnion>) {
        for u in ops {
            if u.activate {
                self.emit_at(Op::SetActive, 0, &[u.p, u.idx, u.rt.0], u.e);
            } else {
                self.emit_site(Op::ActiveCheck, u.akind, &[u.p, u.idx, u.rt.0], u.e, u.loc);
            }
        }
    }

    fn emit_site(&mut self, op: Op, aux: u32, args: &[u32], e: ExprId, loc: Loc) -> usize {
        let pc = self.emit(op, aux, args);
        self.o.sites.push(Site { pc: pc as u32, loc, e: Some(e) });
        pc
    }

    fn sites_len(&self) -> usize {
        self.o.sites.len()
    }

    fn emit_at(&mut self, op: Op, aux: u32, args: &[u32], e: ExprId) -> usize {
        let pc = self.emit(op, aux, args);
        let loc = self.b.ast().exprs.get(e).loc();
        self.o.sites.push(Site { pc: pc as u32, loc, e: Some(e) });
        pc
    }

    /// Emits `PtrAdd` `[dst, p, idx, elem]` with `aux` (index width,
    /// signedness, negate) and the element step of [`ptr_add_aux`]: the
    /// size's shift plus one when it is a power of two that can no longer
    /// change (the type is not an incomplete class's `Opaque` slot), so
    /// the run loop steps within an array inline, reading no size.
    fn emit_ptr_add(&mut self, aux: u32, args: &[u32; 4], e: ExprId) -> usize {
        let elem = OTy(args[3]);
        let es = self.o.types.size(elem).max(1);
        let step = if aux & 0x1FF != 128
            && es.is_power_of_two()
            && es.trailing_zeros() < ptr_add_aux::MASK
            && !matches!(self.kind(elem), TyKind::Opaque)
        {
            es.trailing_zeros() + 1
        } else {
            0
        };
        self.emit_at(Op::PtrAdd, aux | step << ptr_add_aux::SHIFT, args, e)
    }

    /// The begin location of `e` (spec/ast.md: ranges are computed by
    /// walking to the leftmost child). clang reports an lvalue-to-rvalue
    /// conversion's notes at the begin of the converted expression.
    ///
    /// A walk longer than [`BEGIN_SHALLOW`] steps is a left-recursive
    /// chain (`x.f().f()...`, `a[0][0]...`), whose every node the
    /// compiler asks for in turn: it goes through [`Compiler::begin_memo`],
    /// so the chain costs O(N), not O(N^2) (WP-2201).
    fn begin(&self, e: ExprId) -> Loc {
        let mut x = e;
        for _ in 0..BEGIN_SHALLOW {
            match self.begin_step(x) {
                Ok(next) => x = next,
                Err(loc) => return loc,
            }
        }
        let mut memo = self.begin_memo.borrow_mut();
        let mut path = Vec::new();
        let mut x = e;
        let loc = loop {
            if let Some(&l) = memo.get(&x) {
                break l;
            }
            path.push(x);
            match self.begin_step(x) {
                Ok(next) => x = next,
                Err(l) => break l,
            }
        };
        memo.extend(path.into_iter().map(|p| (p, loc)));
        loc
    }

    /// One step of [`Compiler::begin`]: the operand `e` begins where
    /// (`Ok`), or where `e` itself begins (`Err`).
    fn begin_step(&self, e: ExprId) -> Result<ExprId, Loc> {
        kiln_ast::expr::note_walk_step();
        let ast = self.b.ast();
        let n = ast.exprs.get(e);
        Ok(match n.kind() {
            ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::ConditionalOperator
            | ExprKind::MaterializeTemporaryExpr => ExprId::new(n.a()),
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr => ast.exprs.callee(e),
            // A prefix unary operator begins at its token.
            ExprKind::CXXOperatorCallExpr => {
                use kiln_ast::names::OverloadedOperator as O;
                let args = ast.exprs.call_args(e);
                let prefix = ast.lists.get(args).len() == 1
                    && !matches!(ast.exprs.operator_call_op(e), O::Call | O::Subscript | O::Arrow);
                match ast.lists.at::<ExprId>(args, 0) {
                    Some(a) if !prefix => a,
                    _ => return Err(n.loc()),
                }
            }
            ExprKind::CXXRewrittenBinaryOperator => ast.exprs.rewritten_semantic(e),
            ExprKind::PseudoObjectExpr => ast.exprs.pseudo_syntactic(e, &ast.lists),
            ExprKind::CXXBindTemporaryExpr | ExprKind::ExprWithCleanups => ast.exprs.operand(e),
            ExprKind::BinaryConditionalOperator => {
                ast.exprs.binary_conditional_operands(e, &ast.lists)[0]
            }
            ExprKind::ImplicitCastExpr
            | ExprKind::ConstantExpr
            | ExprKind::ExtVectorElementExpr => ast.exprs.operand(e),
            ExprKind::MemberExpr => {
                let base = ast.exprs.operand(e);
                // An implicit `this` has no source of its own; an
                // implicit anonymous-member step does (its base).
                if ast.exprs.get(base).kind() == ExprKind::CXXThisExpr
                    && ast.exprs.this_is_implicit(base)
                {
                    return Err(n.loc());
                }
                base
            }
            ExprKind::UnaryOperator if ast.exprs.unary_op(e).is_postfix() => ast.exprs.operand(e),
            // A qualified name begins at its qualifier (`::operator
            // new`, `std::construct_at`; clang's `getBeginLoc`), which
            // sema records when it is not the name's own location.
            ExprKind::DeclRefExpr => {
                return Err(ast.templates.expr_begin.get(e).copied().unwrap_or(n.loc()));
            }
            _ => return Err(n.loc()),
        })
    }

    fn emit_loc(&mut self, op: Op, aux: u32, args: &[u32], loc: Loc) -> usize {
        let pc = self.emit(op, aux, args);
        self.o.sites.push(Site { pc: pc as u32, loc, e: None });
        pc
    }

    /// The current position as a jump target.
    fn here(&mut self) -> u32 {
        // A unit's first `here` is its entry: emit it over the previous
        // unit's padding (`kbc::unpad`; a no-op mid-unit, where the code
        // does not end in padding).
        crate::kbc::unpad(&mut self.o.code, &mut self.o.padded);
        self.flush();
        self.o.code.len() as u32
    }

    /// Emits a jump; returns the index of its target word.
    fn jmp(&mut self) -> usize {
        self.emit(Op::Jmp, 0, &[0]) + 1
    }

    fn jmp_if(&mut self, cond: u32, when: bool) -> usize {
        self.emit(if when { Op::JmpIf } else { Op::JmpIfNot }, 0, &[cond, 0]) + 2
    }

    fn patch(&mut self, at: usize, target: u32) {
        self.o.code[at] = target;
    }

    fn patch_here(&mut self, at: usize) {
        let t = self.here();
        self.patch(at, t);
    }

    fn trap_loc(&mut self, loc: Loc, msg: String) {
        self.trap_notes(loc, msg, Vec::new());
    }

    fn trap_notes(&mut self, loc: Loc, msg: String, extra: Vec<Note>) {
        let i = self.o.traps.len() as u32;
        self.o.traps.push(TrapInfo { loc, msg, extra });
        self.emit_loc(Op::Trap, 0, &[i], loc);
    }

    /// Registers the note of a conditional trap (`Op::Cce`).
    fn trap_index(&mut self, loc: Loc, msg: String) -> u32 {
        let i = self.o.traps.len() as u32;
        self.o.traps.push(TrapInfo { loc, msg, extra: Vec::new() });
        i
    }

    fn trap(&mut self, e: ExprId, msg: &str) {
        let loc = self.b.ast().exprs.get(e).loc();
        self.trap_loc(loc, msg.to_owned());
    }

    /// Fails the evaluation without a note at `e` if it is type- or
    /// value-dependent ([`is_dependent_valid`]); returns whether it did.
    /// Checked where each expression is compiled (`rv`, `rv_inner`,
    /// `init_inner`, `lv`, `effect`), so no dependent form reaches their
    /// kind matches (WP-3845).
    fn dependent_trap(&mut self, e: ExprId) -> bool {
        if !is_dependent_valid(self.b.ast(), e) {
            return false;
        }
        self.trap(e, "");
        true
    }

    /// [expr.const]/10.22 (before C++26 and P3068, as clang 19):
    /// evaluating a throw-expression is not a core constant expression;
    /// the generic note at the `throw`.
    /// A variably modified type never reaches evaluation (spec/oven.md,
    /// "Variable length arrays"): its size is a run-time value, which the Oven has no way to
    /// know -- it lays a variable length array out as an opaque, zero-size
    /// type. So an expression of such a type traps with clang's generic
    /// note, except the ones that only name or carry a pointer value (a
    /// variable, a cast: its load, its decay, a null pointer conversion),
    /// which need no size:
    /// `int (*p)[n] = nullptr; p == nullptr` is constant, as in clang.
    /// Pointer arithmetic, a dereference and a subscript trap. Returns
    /// whether it trapped.
    fn variably_modified(&mut self, e: ExprId) -> bool {
        let ast = self.ast();
        let n = ast.exprs.get(e);
        if !ast.types.qflags(n.ty()).contains(kiln_ast::types::TypeFlags::VARIABLY_MODIFIED) {
            return false;
        }
        // A cast keeps its own rules (one to a pointer to a VLA from
        // another pointer type is a reinterpret_cast).
        let benign =
            matches!(n.kind(), ExprKind::DeclRefExpr | ExprKind::ParenExpr) || n.kind().is_cast();
        if benign {
            return false;
        }
        // clang's note sits at the expression location (`+` of `p + 1`),
        // which for a subscript is its base's (`ArraySubscriptExpr::
        // getExprLoc`).
        let mut at = e;
        while ast.exprs.get(at).kind() == ExprKind::ArraySubscriptExpr {
            at = skip_parens(ast, ast.exprs.operands(at)[0]);
        }
        self.throw_invalid(at);
        true
    }

    fn throw_invalid(&mut self, e: ExprId) {
        self.trap(e, "subexpression not valid in a constant expression");
    }

    /// clang `LValue::addUnsizedArray`: a subobject of array of unknown
    /// bound (a flexible array member, spec/sema.md §5.8) does not decay
    /// in a constant expression. Traps (with clang's note at `op`'s
    /// begin) and returns true for such an operand `op` of a decay.
    fn unsized_member_decay(&mut self, op: ExprId) -> bool {
        let ast = self.b.ast();
        let inner = skip_parens(ast, op);
        if !matches!(ast.types.canonical_view(ast.exprs.get(op).ty()), TypeView::IncompleteArray(_))
            || ast.exprs.get(inner).kind() != ExprKind::MemberExpr
        {
            return false;
        }
        let at = self.begin(op);
        let msg = "array-to-pointer decay of array member without known bound is not supported";
        if ast.lang_c {
            // clang's note is a CCEDiag, which C's initializer evaluation
            // ignores (`&config.searchconfig[0]`, WP-1304): fails outside
            // a fold, a fold decays.
            let t = self.trap_index(at, msg.to_owned());
            self.emit_loc(Op::Cce, cce::CHECK, &[0, 0, t], at);
            return false;
        }
        self.trap_loc(at, msg.to_owned());
        true
    }

    /// Before lvalue `op`, of which a scalar is read, is evaluated: a lax
    /// fold has no value if `op` is an element of an array of unknown bound
    /// itself ([`unsized_element`]). [`Self::unsized_read`] takes the result.
    pub(crate) fn unsized_enter(&mut self, op: ExprId) -> UnsizedRead {
        self.unsized_enter_at(op, false)
    }

    fn unsized_enter_at(&mut self, op: ExprId, pointer: bool) -> UnsizedRead {
        let found = unsized_element(self.b.ast(), op, pointer);
        let arms = match found {
            UnsizedElement::ByArm(e, pointer) => Some((e, pointer)),
            UnsizedElement::No | UnsizedElement::Yes => None,
        };
        let outer = std::mem::replace(&mut self.read_arms, arms);
        UnsizedRead { element: found == UnsizedElement::Yes, outer }
    }

    /// The same for arm `arm` of conditional operator `e`, if what is read
    /// is the chosen arm.
    fn unsized_enter_arm(&mut self, e: ExprId, arm: ExprId) -> Option<UnsizedRead> {
        let (_, pointer) = self.read_arms.filter(|a| a.0 == e)?;
        Some(self.unsized_enter_at(arm, pointer))
    }

    /// After arm `arm`.
    fn unsized_arm(&mut self, read: Option<UnsizedRead>, arm: ExprId) {
        if let Some(read) = read {
            self.unsized_read(read, arm);
        }
    }

    /// After lvalue `op`, before the read.
    pub(crate) fn unsized_read(&mut self, read: UnsizedRead, op: ExprId) {
        self.read_arms = read.outer;
        if read.element {
            let at = self.begin(op);
            let msg = "read of element of array without known bound is not allowed in a constant expression";
            let t = self.trap_index(at, msg.to_owned());
            self.emit_loc(Op::Cce, cce::UNSIZED, &[0, 0, t], at);
        }
    }

    fn reg(&mut self) -> u32 {
        let r = self.next;
        self.next += 1;
        self.max = self.max.max(self.next);
        r
    }

    pub fn ty(&mut self, q: QualType) -> OTy {
        self.o.types.intern(&mut *self.b, q)
    }

    pub fn ety(&mut self, e: ExprId) -> OTy {
        let q = self.b.ast().exprs.get(e).ty();
        self.ty(q)
    }

    fn konst(&mut self, dst: u32, v: u128) {
        if v == (v as i64) as i128 as u128 {
            self.emit(Op::Const, 1, &[dst, v as u32, (v >> 32) as u32]);
        } else if v >> 64 == 0 {
            self.emit(Op::Const, 0, &[dst, v as u32, (v >> 32) as u32]);
        } else {
            self.emit(
                Op::Const2,
                0,
                &[dst, v as u32, (v >> 32) as u32, (v >> 64) as u32, (v >> 96) as u32],
            );
        }
    }

    fn alloc(&mut self, dst: u32, ty: OTy, origin: Origin, is_const: bool, e: ExprId) {
        let oi = self.o.push_origin(origin);
        let fl = u32::from(is_const) | self.volatile_flag(ty, origin);
        self.emit_at(Op::Alloc, fl, &[dst, ty.0, oi], e);
    }

    fn alloc_var(&mut self, dst: u32, ty: OTy, d: DeclId, is_const: bool) {
        let oi = self.o.push_origin(Origin::Var(d));
        let loc = self.b.ast().decls.get(d).loc();
        let fl = u32::from(is_const) | self.volatile_flag(ty, Origin::Var(d));
        self.emit_loc(Op::Alloc, fl, &[dst, ty.0, oi], loc);
    }

    /// The [`flags::VOLATILE`] bit of a frame object of type `ty` made
    /// for `origin`: a volatile variable or temporary (recorded as such
    /// for `Oven::volatile_path`), or one holding a volatile member
    /// (WP-1019).
    fn volatile_flag(&mut self, ty: OTy, origin: Origin) -> u32 {
        let ast = self.b.ast();
        let whole = match origin {
            Origin::Var(d) => {
                ast.decls.get(d).ty().is_some_and(|q| ast.types.effective_quals(q).is_volatile())
            }
            Origin::Temp(e) => ast.types.effective_quals(ast.exprs.get(e).ty()).is_volatile(),
            _ => false,
        };
        match origin {
            Origin::Var(d) if whole => {
                self.o.volatile_decls.insert(d);
            }
            Origin::Temp(e) if whole => {
                self.o.volatile_exprs.insert(e);
            }
            _ => {}
        }
        if whole || self.o.types.info(ty).has_volatile { u32::from(flags::VOLATILE) } else { 0 }
    }
}

/// Whether an object of type `q` is const: its type, or for an array its
/// element type, is const-qualified ([basic.type.qualifier]/3).
pub(crate) fn const_object(ast: &kiln_ast::Ast, q: QualType) -> bool {
    let mut c = ast.types.canonical(q);
    while let Some(e) = ast.types.element(c) {
        c = ast.types.canonical(e);
    }
    c.has_const_bit()
}

/// clang's `note_constexpr_invalid_cast` for a conversion a
/// `reinterpret_cast` performs ([expr.const]/5.15).
const REINTERPRET_CONV: &str = "cast that performs the conversions of a reinterpret_cast is not allowed in a constant expression";

/// GCC's note for a contract violation in a constant evaluation
/// ([basic.contract.eval]/8, spec/contracts.md §6.4).
const CONTRACT_FALSE: &str = "contract predicate is false in constant expression";

/// clang's `note_constexpr_stmt_expr_unsupported`.
const STMT_EXPR_UNSUPPORTED: &str =
    "this use of statement expressions is not supported in a constant expression";

// ---- pre-scan: which locals need an address ----------------------------

struct Scan<'x> {
    ast: &'x kiln_ast::Ast,
    mem: &'x mut FxHashSet<DeclId>,
    /// The locals declared without an initializer that are assigned
    /// before any other use ([`regs::assigned_first`]).
    assigned: &'x mut FxHashSet<DeclId>,
    /// The reflected block-scope references ([`Compiler::refl_refs`]).
    refl: &'x mut FxHashMap<DeclId, u32>,
    cur: Option<DeclId>,
    temps: bool,
}

impl Scan<'_> {
    fn stmt(&mut self, s: StmtId) {
        let ast = self.ast;
        let n = *ast.stmts.get(s);
        match n.kind() {
            StmtKind::CompoundStmt => {
                let body: Vec<StmtId> =
                    ast.lists.iter::<StmtId>(ast.stmts.compound_body(s)).collect();
                for (i, &c) in body.iter().enumerate() {
                    if ast.stmts.get(c).kind() == StmtKind::DeclStmt {
                        self.uninit_decls(c, &body[i + 1..]);
                    }
                    self.stmt(c);
                }
            }
            StmtKind::DeclStmt => {
                for &d in ast.lists.get(ast.stmts.decl_stmt_decls(s)) {
                    self.decl(DeclId::new(d));
                }
            }
            StmtKind::ExprStmt => self.expr(ast.stmts.expr_stmt_expr(s), true),
            StmtKind::IfStmt => {
                let d = *ast.stmts.if_data(s);
                d.init.into_iter().for_each(|x| self.stmt(x));
                d.cond_var.into_iter().for_each(|x| self.decl(x));
                d.cond.into_iter().for_each(|x| self.expr(x, false));
                d.then.into_iter().for_each(|x| self.stmt(x));
                d.els.into_iter().for_each(|x| self.stmt(x));
            }
            StmtKind::SwitchStmt => {
                let d = *ast.stmts.switch_data(s);
                d.init.into_iter().for_each(|x| self.stmt(x));
                d.cond_var.into_iter().for_each(|x| self.decl(x));
                self.expr(d.cond, false);
                self.stmt(d.body);
            }
            StmtKind::CaseStmt => self.stmt(ast.stmts.case_data(s).sub),
            StmtKind::DefaultStmt => self.stmt(ast.stmts.default_sub(s)),
            StmtKind::LabelStmt => self.stmt(StmtId::new(n.b())),
            StmtKind::AttributedStmt => {
                for a in ast.lists.iter::<kiln_ast::AttrId>(ast.stmts.stmt_attrs(s)) {
                    let node = *ast.attrs.get(a);
                    if node.kind == kiln_ast::attr::AttrKind::ASSUME
                        && let Some(e) = <ExprId as kiln_ast::ids::RawId>::from_raw(node.a)
                    {
                        self.expr(e, false);
                    }
                }
                self.stmt(ast.stmts.sub_stmt(s));
            }
            StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                let d = *ast.stmts.loop_data(s);
                d.init.into_iter().for_each(|x| self.stmt(x));
                d.cond_var.into_iter().for_each(|x| self.decl(x));
                d.cond.into_iter().for_each(|x| self.expr(x, false));
                d.inc.into_iter().for_each(|x| self.expr(x, true));
                d.body.into_iter().for_each(|x| self.stmt(x));
            }
            StmtKind::CXXForRangeStmt => {
                let d = *ast.stmts.range_for_data(s);
                d.init.into_iter().for_each(|x| self.stmt(x));
                self.decl(d.range);
                d.begin.into_iter().chain(d.end).for_each(|x| self.decl(x));
                d.cond.into_iter().for_each(|x| self.expr(x, false));
                d.inc.into_iter().for_each(|x| self.expr(x, true));
                self.decl(d.loop_var);
                self.stmt(d.body);
            }
            StmtKind::CXXExpansionStmt if ast.stmts.expansion_expanded(s) => {
                let d = *ast.stmts.expansion_data(s);
                d.init.into_iter().for_each(|x| self.stmt(x));
                for &x in ast.lists.get(d.prelude).iter().chain(ast.lists.get(d.expansions)) {
                    self.stmt(StmtId::new(x));
                }
            }
            StmtKind::ReturnStmt => {
                if let Some(v) = ast.stmts.return_value(s) {
                    self.expr(v, false);
                }
            }
            StmtKind::ContractAssertStmt => self.expr(ast.stmts.contract_cond(s), false),
            StmtKind::CXXTryStmt => {
                self.stmt(ast.stmts.try_block(s));
                for h in ast.lists.iter::<StmtId>(ast.stmts.try_handlers(s)) {
                    ast.stmts.catch_var(h).into_iter().for_each(|x| self.decl(x));
                    self.stmt(ast.stmts.catch_block(h));
                }
            }
            _ => {}
        }
    }

    /// Records in `assigned` the locals of declaration statement `s`
    /// (directly in a compound statement, before the statements `rest`)
    /// declared without an initializer and assigned before any other use.
    fn uninit_decls(&mut self, s: StmtId, rest: &[StmtId]) {
        let ast = self.ast;
        let decls: Vec<DeclId> = ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(s)).collect();
        for (i, &d) in decls.iter().enumerate() {
            if ast.decls.get(d).kind() == DeclKind::Var
                && is_local_var(ast, d)
                && !ast.decls.is_decomposition(d)
                && ast.decls.var(d).is_some_and(|v| v.init.is_none())
                && regs::assigned_first(ast, d, &decls[i + 1..], rest)
            {
                self.assigned.insert(d);
            }
        }
    }

    fn decl(&mut self, d: DeclId) {
        let ast = self.ast;
        if ast.decls.get(d).kind() != DeclKind::Var {
            return;
        }
        self.decl_one(d);
        for h in holding_vars(ast, d) {
            self.decl_one(h);
        }
    }

    fn decl_one(&mut self, d: DeclId) {
        let ast = self.ast;
        if let Some(init) = ast.decls.var(d).and_then(|v| v.init) {
            // A `__builtin_bit_cast` result may be indeterminate
            // ([bit.cast]/2): the variable is built in memory.
            let mut x = init;
            while matches!(ast.exprs.get(x).kind(), ExprKind::ParenExpr | ExprKind::ConstantExpr) {
                x = ast.exprs.operand(x);
            }
            if ast.exprs.get(x).kind() == ExprKind::BuiltinBitCastExpr {
                self.mem.insert(d);
            }
            let saved = self.cur.replace(d);
            self.expr(init, false);
            self.cur = saved;
        }
    }

    fn expr(&mut self, e: ExprId, ok: bool) {
        let ast = self.ast;
        let n = *ast.exprs.get(e);
        if matches!(ast.types.canonical_view(n.ty()), TypeView::Vector { .. }) {
            // A vector operation may materialize its operands (WP-173).
            self.temps = true;
        }
        match n.kind() {
            ExprKind::DeclRefExpr => {
                let d = ast.exprs.decl(e);
                // A result binding whose address is taken (a lambda in
                // its postcondition captures it by reference) is copied
                // to memory (`check_posts`, spec/contracts.md §6.4).
                if (!ok || self.cur == Some(d))
                    && (is_local_var(ast, d)
                        || ast.decls.get(d).kind() == DeclKind::ContractResultName)
                {
                    self.mem.insert(d);
                }
            }
            ExprKind::ParenExpr => self.expr(ast.exprs.operand(e), ok),
            // `__builtin_choose_expr` / `_Generic`: only the chosen
            // operand is evaluated.
            ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr => {
                if let Some(c) = ast.exprs.selected_operand(e) {
                    self.expr(c, ok);
                }
            }
            ExprKind::SubstNonTypeTemplateParmExpr => self.expr(ast.exprs.subst_replacement(e), ok),
            ExprKind::CXXDefaultArgExpr => {
                if let Some(d) = default_arg_of(ast, e) {
                    self.expr(d, false);
                }
            }
            k if k.is_cast() => {
                let op = ast.exprs.operand(e);
                match ast.exprs.cast_kind(e) {
                    // The arguments of `std::min`/`max` read for its value
                    // are read, not bound (`Compiler::minmax_value`).
                    CastKind::LValueToRValue => match fast::minmax_args(ast, op) {
                        Some(args) => {
                            for c in ast.exprs.children(skip_parens(ast, op), &ast.lists) {
                                let read = args.contains(&c)
                                    && ast.exprs.get(fast::bare_lvalue(ast, c)).kind()
                                        == ExprKind::DeclRefExpr;
                                self.expr(c, read);
                            }
                        }
                        None => self.expr(op, true),
                    },
                    // A glvalue cast that drops `const` (`const_cast<int&>(c)
                    // = 2`) may write the variable: it lives in memory, whose
                    // const flag faults that write ([dcl.type.cv]/4; WP-465).
                    CastKind::NoOp
                        if n.value_category().is_glvalue()
                            && (!const_object(ast, ast.exprs.get(op).ty())
                                || const_object(ast, n.ty())) =>
                    {
                        self.expr(op, ok);
                    }
                    CastKind::ToVoid => self.expr(op, true),
                    _ => self.expr(op, false),
                }
            }
            ExprKind::UnaryOperator => {
                let op = ast.exprs.unary_op(e);
                let x = ast.exprs.operand(e);
                match op {
                    UnaryOp::PreInc | UnaryOp::PreDec | UnaryOp::Extension => self.expr(x, ok),
                    UnaryOp::PostInc | UnaryOp::PostDec => self.expr(x, true),
                    _ => self.expr(x, false),
                }
            }
            ExprKind::BinaryOperator => {
                // R-WALK: binary spines of any depth, with a worklist
                // (the scan only collects a set, so order is free).
                let mut work = vec![(e, ok)];
                while let Some((x, ok)) = work.pop() {
                    let k = ast.exprs.get(x).kind();
                    if k == ExprKind::ParenExpr {
                        work.push((ast.exprs.operand(x), ok));
                        continue;
                    }
                    if k != ExprKind::BinaryOperator {
                        self.expr(x, ok);
                        continue;
                    }
                    let [a, b] = ast.exprs.operands(x);
                    match ast.exprs.binary_op(x) {
                        BinaryOp::Assign => work.extend([(a, ok), (b, false)]),
                        BinaryOp::Comma => work.extend([(a, true), (b, ok)]),
                        _ => work.extend([(a, false), (b, false)]),
                    }
                }
            }
            // A reflected local lives in memory: `extract` reads it there
            // (spec/reflection-values.md §2); a reflected block-scope
            // reference gets an object holding its referent's address.
            ExprKind::CXXReflectExpr => {
                if let kiln_ast::reflect::Reflectee::Decl(d) = ast.exprs.reflect_operand(e)
                    && matches!(ast.decls.get(d).kind(), DeclKind::Var | DeclKind::ParmVar)
                {
                    self.mem.insert(d);
                    if ast.decls.get(d).kind() == DeclKind::Var && is_reference_var(ast, d) {
                        self.refl.insert(d, u32::MAX);
                    }
                }
                // A reflected structured binding of an automatic
                // decomposition gets, like a reflected reference, an
                // object holding the address of what it names
                // (`Compiler::bind_reflected`; WP-2161).
                if let kiln_ast::reflect::Reflectee::Decl(b) = ast.exprs.reflect_operand(e)
                    && is_local_binding(ast, b)
                {
                    self.refl.insert(b, u32::MAX);
                }
            }
            ExprKind::CompoundAssignOperator => {
                self.expr(ExprId::new(n.a()), ok);
                self.expr(ast.exprs.compound_assign(e).rhs, false);
            }
            ExprKind::UnaryExprOrTypeTraitExpr
            | ExprKind::CXXNoexceptExpr
            | ExprKind::OffsetOfExpr
            | ExprKind::TypeTraitExpr
            | ExprKind::ArrayTypeTraitExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::ConceptSpecializationExpr
            | ExprKind::RequiresExpr => {}
            ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::CXXConstructExpr
            | ExprKind::CXXTemporaryObjectExpr => {
                let ty = n.ty();
                if matches!(
                    ast.types.canonical_view(ty),
                    TypeView::Record(_) | TypeView::ConstantArray(_)
                ) {
                    self.temps = true;
                }
                // `std::move(t)` and its kin are their operand's lvalue
                // (no call): transparent, as parentheses are.
                if let Some(x) = regs::std_cast_arg(ast, e) {
                    if matches!(
                        ast.types.canonical_view(ast.exprs.get(x).ty()),
                        TypeView::Record(_)
                    ) {
                        self.temps = true;
                    }
                    self.expr(x, ok);
                    return;
                }
                for c in ast.exprs.children(e, &ast.lists) {
                    let cty = ast.exprs.get(c).ty();
                    if matches!(ast.types.canonical_view(cty), TypeView::Record(_)) {
                        self.temps = true;
                    }
                    self.expr(c, false);
                }
            }
            ExprKind::StmtExpr => self.stmt(ast.exprs.stmt_expr_body(e)),
            ExprKind::MaterializeTemporaryExpr
            | ExprKind::CompoundLiteralExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::CXXBindTemporaryExpr => {
                self.temps = true;
                for c in ast.exprs.children(e, &ast.lists) {
                    self.expr(c, false);
                }
            }
            _ => {
                for c in ast.exprs.children(e, &ast.lists) {
                    self.expr(c, false);
                }
            }
        }
    }
}

/// The steps clang charges while hunting for a `case` label through `s`
/// without finding it (`EvaluateStmt` with a non-null `Case`).
fn hunt_cost(ast: &kiln_ast::Ast, s: StmtId, locs: &mut Vec<Loc>) {
    let n = *ast.stmts.get(s);
    locs.push(n.loc());
    match n.kind() {
        StmtKind::CaseStmt => hunt_cost(ast, ast.stmts.case_data(s).sub, locs),
        StmtKind::DefaultStmt => hunt_cost(ast, ast.stmts.default_sub(s), locs),
        StmtKind::LabelStmt | StmtKind::AttributedStmt => hunt_cost(ast, StmtId::new(n.b()), locs),
        StmtKind::CompoundStmt => {
            for &c in ast.lists.get(ast.stmts.compound_body(s)) {
                hunt_cost(ast, StmtId::new(c), locs);
            }
        }
        StmtKind::DoStmt | StmtKind::WhileStmt | StmtKind::ForStmt => {
            if let Some(b) = ast.stmts.loop_data(s).body {
                hunt_cost(ast, b, locs);
            }
        }
        StmtKind::IfStmt => {
            let d = *ast.stmts.if_data(s);
            d.then.into_iter().chain(d.els).for_each(|x| hunt_cost(ast, x, locs));
        }
        _ => {}
    }
}

/// Whether `s` is an `AttributedStmt` (`[[likely]]`, `[[unlikely]]`)
/// directly on a `case`/`default` label: transparent to the switch's
/// label collection, charging its own step (clang `EvaluateStmt`).
fn attributed_label(ast: &kiln_ast::Ast, s: StmtId) -> bool {
    ast.stmts.get(s).kind() == StmtKind::AttributedStmt
        && matches!(
            ast.stmts.get(ast.stmts.sub_stmt(s)).kind(),
            StmtKind::CaseStmt | StmtKind::DefaultStmt
        )
}

/// The `case`/`default` labels of a switch nested in sub-statements of
/// its body ([stmt.switch]/2 places no restriction; Duff's device): the
/// dispatch reaches each through the scope entries of the statements
/// enclosing it (spec/oven.md "Switch dispatch").
struct NestedLabels {
    /// The selected label's index plus one while a jump descends through
    /// the enclosing statements' scope entries; 0 otherwise.
    sel: u32,
    labels: Vec<NestedLabel>,
    /// Each statement enclosing a nested label inside the switch body,
    /// with the indices of the labels in it.
    paths: FxHashMap<StmtId, Vec<usize>>,
}

struct NestedLabel {
    stmt: StmtId,
    /// The jumps toward the label not yet patched: each lands on the next
    /// hunt site of the label's path ([`Compiler::hunt_site`]), or on the
    /// label's pad once the label is compiled.
    open: Vec<usize>,
    /// The out-of-line pad clearing `sel` and jumping to the label: its
    /// pc and the operand of its jump.
    pad: u32,
    pad_jmp: usize,
    reached: bool,
}

/// Collects the `case`/`default` labels nested in `s` (not those of a
/// nested switch) in source order into `out`, recording in `paths` each
/// statement on the way to one (`path` holds the enclosing ones).
fn nested_labels(
    ast: &kiln_ast::Ast,
    s: StmtId,
    path: &mut Vec<StmtId>,
    out: &mut Vec<StmtId>,
    paths: &mut FxHashMap<StmtId, Vec<usize>>,
) {
    let n = *ast.stmts.get(s);
    match n.kind() {
        StmtKind::CaseStmt | StmtKind::DefaultStmt => {
            for &p in path.iter() {
                paths.entry(p).or_default().push(out.len());
            }
            out.push(s);
            let sub = if n.kind() == StmtKind::CaseStmt {
                ast.stmts.case_data(s).sub
            } else {
                ast.stmts.default_sub(s)
            };
            nested_labels(ast, sub, path, out, paths);
        }
        StmtKind::LabelStmt | StmtKind::AttributedStmt => {
            nested_labels(ast, StmtId::new(n.b()), path, out, paths);
        }
        StmtKind::CompoundStmt => {
            path.push(s);
            for &c in ast.lists.get(ast.stmts.compound_body(s)) {
                nested_labels(ast, StmtId::new(c), path, out, paths);
            }
            path.pop();
        }
        StmtKind::DoStmt | StmtKind::WhileStmt | StmtKind::ForStmt => {
            if let Some(b) = ast.stmts.loop_data(s).body {
                path.push(s);
                nested_labels(ast, b, path, out, paths);
                path.pop();
            }
        }
        StmtKind::IfStmt => {
            let d = *ast.stmts.if_data(s);
            path.push(s);
            for x in d.then.into_iter().chain(d.els) {
                nested_labels(ast, x, path, out, paths);
            }
            path.pop();
        }
        _ => {}
    }
}

/// The values a `case` label selects (`lo..=hi`; `None` for `default`).
fn case_range(ast: &kiln_ast::Ast, s: StmtId) -> Option<(u128, u128)> {
    if ast.stmts.get(s).kind() != StmtKind::CaseStmt {
        return None;
    }
    let cd = *ast.stmts.case_data(s);
    let lo = eval_int(ast, cd.lhs).unwrap_or(0);
    let hi = cd.rhs.and_then(|r| eval_int(ast, r)).unwrap_or(lo);
    Some((lo, hi))
}

/// The steps clang charges hunting for the label `target` nested in `s`
/// (`EvaluateStmt` with a non-null `Case`: it descends labels, compound
/// statements, loop bodies and `if` branches, stepping into a `for`'s or
/// an `if`'s init-statement on the way), pushed on `locs`; whether
/// `target` was found. The label's own step is charged at the label.
fn hunt_to(ast: &kiln_ast::Ast, s: StmtId, target: StmtId, locs: &mut Vec<Loc>) -> bool {
    if s == target {
        return true;
    }
    let n = *ast.stmts.get(s);
    locs.push(n.loc());
    match n.kind() {
        StmtKind::CaseStmt => hunt_to(ast, ast.stmts.case_data(s).sub, target, locs),
        StmtKind::DefaultStmt => hunt_to(ast, ast.stmts.default_sub(s), target, locs),
        StmtKind::LabelStmt | StmtKind::AttributedStmt => {
            hunt_to(ast, StmtId::new(n.b()), target, locs)
        }
        StmtKind::CompoundStmt => ast
            .lists
            .get(ast.stmts.compound_body(s))
            .iter()
            .any(|&c| hunt_to(ast, StmtId::new(c), target, locs)),
        StmtKind::DoStmt | StmtKind::WhileStmt | StmtKind::ForStmt => {
            let d = *ast.stmts.loop_data(s);
            if let Some(i) = d.init {
                hunt_to(ast, i, target, locs);
            }
            d.body.is_some_and(|b| hunt_to(ast, b, target, locs))
        }
        StmtKind::IfStmt => {
            let d = *ast.stmts.if_data(s);
            if let Some(i) = d.init {
                hunt_to(ast, i, target, locs);
            }
            d.then.into_iter().chain(d.els).any(|x| hunt_to(ast, x, target, locs))
        }
        _ => false,
    }
}

struct CaseTarget {
    stmt: StmtId,
    /// `None` for `default`.
    range: Option<(u128, u128)>,
    pre: Vec<Loc>,
    stub_jmp: usize,
    /// The index of a label nested in a sub-statement of the body
    /// ([`NestedLabels`]).
    nested: Option<usize>,
    /// A label of this switch in a statement the hunt does not enter:
    /// selecting it fails the evaluation.
    unhunted: bool,
}

impl Compiler<'_> {
    fn scan(&mut self, body: StmtId, params: &[DeclId]) {
        let ast = self.b.ast();
        let mut s = Scan {
            ast,
            mem: &mut self.mem_vars,
            assigned: &mut self.assigned_vars,
            refl: &mut self.refl_refs,
            cur: None,
            temps: false,
        };
        s.stmt(body);
        self.has_temps = s.temps;
        let _ = params;
    }

    /// The function contract assertions of `def` checked in a constant
    /// evaluation ([basic.contract.eval]; none under the ignore
    /// semantic), scanned as the body's statements are.
    fn scan_contracts(&mut self, def: DeclId) -> Vec<StmtId> {
        let ast = self.b.ast();
        let Some(l) = ast.function_contracts(def).filter(|_| ast.contract_semantic.checks()) else {
            return Vec::new();
        };
        // WP-1485: a kind neither side checks at run time is not checked
        // here either (-fcontracts-definition-check=off).
        let checks = self.b.contract_checks();
        let structor =
            matches!(ast.decls.get(def).kind(), DeclKind::CXXConstructor | DeclKind::CXXDestructor);
        let list: Vec<StmtId> = ast
            .lists
            .iter::<StmtId>(l)
            .filter(|&s| checks.evaluation_checks(ast.stmts.contract_kind(s), structor))
            .collect();
        let mut s = Scan {
            ast,
            mem: &mut self.mem_vars,
            assigned: &mut self.assigned_vars,
            refl: &mut self.refl_refs,
            cur: None,
            temps: false,
        };
        for &c in &list {
            s.stmt(c);
        }
        self.has_temps |= s.temps;
        // Written on another declaration: its parameters are `def`'s.
        for (src, own) in ast.contract_param_aliases(def) {
            if self.mem_vars.contains(&src) {
                self.mem_vars.insert(own);
            }
            self.contract_aliases.push((src, own));
        }
        list
    }

    /// A contract assertion `s` under a checking semantic
    /// ([basic.contract.eval]/4-8, spec/contracts.md §6.4): its predicate
    /// is evaluated in place (its temporaries in a scope of their own); a
    /// violation is `Op::ContractFail`'s. Under observe the predicate is a
    /// trial (`Op::ContractTrial`), so that one that is not a constant
    /// can be reported and evaluation go on.
    fn contract_check(&mut self, s: StmtId) {
        let ast = self.ast();
        let cond = ast.stmts.contract_cond(s);
        let loc = ast.stmts.get(s).loc();
        let observe = ast.contract_semantic == kiln_ast::stmt::ContractSemantic::Observe;
        let m = self.next;
        let skip = self.emit(Op::ContractSkip, 0, &[0]) + 1;
        let trap = self.trap_index(loc, CONTRACT_FALSE.into());
        let pred = |c: &mut Self| {
            if c.has_temps {
                c.open_scope(&[], true);
                let r = c.rv(cond);
                c.close_scope();
                r
            } else {
                c.rv(cond)
            }
        };
        if observe {
            let pc = self.emit_loc(Op::ContractTrial, 0, &[0, 0, trap], loc);
            let v = pred(self);
            self.emit(Op::Ret, 1, &[v]);
            let end = self.here();
            self.patch(pc + 1, v);
            self.patch(pc + 2, end);
        } else {
            let r = pred(self);
            let ok = self.jmp_if(r, true);
            self.emit_loc(Op::ContractFail, 0, &[trap], loc);
            self.patch_here(ok);
        }
        self.patch_here(skip);
        self.next = m;
    }

    /// The postconditions at a normal return ([dcl.contract.func]/7,
    /// spec/contracts.md §6.4): the locals are destroyed, then each is
    /// checked with its result name bound to the result object in place
    /// (`res`: the register holding the value, or for a reference or a
    /// class result its address).
    fn check_posts(&mut self, res: Option<u32>) {
        self.exit_scopes(0);
        let posts = std::mem::take(&mut self.posts);
        for &p in &posts {
            let ast = self.ast();
            if let (Some(rn), Some(r)) = (ast.stmts.contract_result_name(p), res) {
                let l = if self.ret_ref || matches!(self.ret, RetKind::Sret(_)) {
                    Local::Mem(r)
                } else if self.mem_vars.contains(&rn) {
                    // Its address is taken: a copy in memory.
                    let RetKind::Scalar(ty) = self.ret else { continue };
                    let q = self.reg();
                    self.alloc_var(q, ty, rn, true);
                    self.emit(Op::InitStore, 0, &[q, r, ty.0]);
                    Local::Mem(q)
                } else {
                    Local::Reg(r)
                };
                self.locals.insert(rn, l);
            }
            self.contract_check(p);
        }
        self.posts = posts;
    }

    /// Counts statement `s` as a step; the step-limit note is at its begin
    /// (clang's `Stmt::getBeginLoc`, the leftmost token of an expression
    /// statement).
    fn step(&mut self, s: StmtId) {
        let ast = self.b.ast();
        let loc = if ast.stmts.get(s).kind() == StmtKind::ExprStmt {
            self.begin(ast.stmts.expr_stmt_expr(s))
        } else {
            ast.stmts.get(s).loc()
        };
        self.pending.push(loc);
    }

    /// Whether local `d` of type `ty` lives in memory.
    fn needs_mem(&self, d: DeclId, ty: OTy) -> bool {
        if is_reference_var(self.b.ast(), d) {
            // A register holding the referent's address; a reflected one
            // also an object holding it ([`Self::refl_refs`]).
            return self.refl_refs.contains_key(&d);
        }
        if self.o.types.is_aggregate(ty) || self.mem_vars.contains(&d) {
            return true;
        }
        // A volatile variable's reads go to its allocation, which
        // diagnoses them ([expr.const]/10.8, WP-1019).
        let ast = self.b.ast();
        if ast.decls.get(d).ty().is_some_and(|q| ast.types.effective_quals(q).is_volatile()) {
            return true;
        }
        // A scalar declared without an initializer is in a register only
        // when it is assigned before any other use (spec/oven.md
        // "Register locals"); otherwise its memory diagnoses the read.
        self.b.ast().decls.var(d).is_some_and(|v| v.init.is_none())
            && !(self.assigned_vars.contains(&d)
                && matches!(
                    self.kind(ty),
                    TyKind::Bool
                        | TyKind::Int { .. }
                        | TyKind::Float(_)
                        | TyKind::Ptr(_)
                        | TyKind::NullPtr
                        | TyKind::MemPtr { .. }
                ))
    }

    /// Opens a scope allocating the memory locals among `decls`.
    fn open_scope(&mut self, decls: &[DeclId], force: bool) {
        let mut mem = Vec::new();
        let mut force = force;
        let ast = self.b.ast();
        let decls: Vec<DeclId> =
            decls.iter().flat_map(|&d| std::iter::once(d).chain(holding_vars(ast, d))).collect();
        for &d in &decls {
            let ast = self.b.ast();
            if !is_local_var(ast, d) || ast.decls.get(d).kind() != DeclKind::Var {
                continue;
            }
            // A reference may extend the lifetime of a temporary to the
            // end of this scope ([class.temporary]/6).
            // So may a non-reference one: an enumerating expansion
            // statement's element ([class.temporary]/8, CWG3043).
            force |= self.has_temps && (is_reference_var(ast, d) || extends_temporaries(ast, d));
            let q = ast.decls.get(d).ty().unwrap_or(QualType::INT);
            let mut is_const = const_object(ast, q);
            let ty = self.ty(q);
            if self.needs_mem(d, ty) {
                // A const class object is modifiable until its
                // constructor completes ([class.ctor.general]/5).
                if is_const && self.is_late_const(ty) {
                    is_const = false;
                    self.late_const.insert(d);
                }
                mem.push((d, ty, is_const));
            }
        }
        let bound = self.reflected_bindings(&decls);
        if mem.is_empty() && bound.is_empty() && !force {
            self.scopes.push(None);
            return;
        }
        let mark = self.reg();
        self.emit(Op::ScopeEnter, 0, &[mark]);
        for (d, ty, is_const) in mem {
            let p = self.reg();
            self.alloc_var(p, ty, d, is_const);
            self.locals.insert(d, Local::Mem(p));
            if let Some(slot) = self.refl_refs.get_mut(&d) {
                *slot = p;
            }
        }
        // A reflected binding's object, made with its block and ended
        // with it (`Self::bind_reflected` stores the address).
        for (b, ty) in bound {
            let p = self.reg();
            self.alloc_var(p, ty, b, false);
            if let Some(slot) = self.refl_refs.get_mut(&b) {
                *slot = p;
            }
        }
        self.scopes.push(Some(mark));
    }

    /// The reflected structured bindings ([`Self::refl_refs`]) of the
    /// decompositions among `decls`, each with the type of the object
    /// holding the address of what it names (a reference to its type).
    fn reflected_bindings(&mut self, decls: &[DeclId]) -> Vec<(DeclId, OTy)> {
        if self.refl_refs.is_empty() {
            return Vec::new();
        }
        let ast = self.b.ast();
        let bs: Vec<DeclId> = decls
            .iter()
            .filter_map(|&d| ast.decls.decomp_bindings(d))
            .flat_map(|l| ast.lists.iter::<DeclId>(l))
            .filter(|b| self.refl_refs.contains_key(b))
            .collect();
        bs.into_iter().filter_map(|b| Some((b, self.binding_slot_ty(b)?))).collect()
    }

    /// The type of the object holding the address of what reflected
    /// binding `b` names: a reference to the binding's type.
    fn binding_slot_ty(&mut self, b: DeclId) -> Option<OTy> {
        let t = self.b.ast().decls.get(b).ty().filter(|&t| t != QualType::ERROR)?;
        let r = self.b.lvalue_ref_to(t)?;
        Some(self.ty(r))
    }

    /// Stores, for each reflected binding of decomposition `d` (just
    /// initialized, its holding variables too), the address of the
    /// object it names into the object `open_scope` made for it (or one
    /// made here), so that `extract`/`constant_of` of its reflection
    /// read it while its block lasts ([`Oven::meta_ref_local`];
    /// [meta.reflection.extract]: the decomposition's lifetime began
    /// within the evaluation; WP-2161). Nothing for a body that reflects
    /// no binding of `d`.
    fn bind_reflected(&mut self, d: DeclId) {
        if self.refl_refs.is_empty() {
            return;
        }
        let ast = self.b.ast();
        let Some(l) = ast.decls.decomp_bindings(d) else { return };
        let bs: Vec<DeclId> =
            ast.lists.iter::<DeclId>(l).filter(|b| self.refl_refs.contains_key(b)).collect();
        for b in bs {
            let Some(x) = self.b.ast().decls.binding_expr(b) else { continue };
            let Some(ty) = self.binding_slot_ty(b) else { continue };
            let m = self.next;
            if let Place::Mem(p) = self.lv(x, Access::Addr) {
                let slot = match self.refl_refs.get(&b) {
                    Some(&s) if s != u32::MAX => s,
                    _ => {
                        let s = self.reg();
                        self.alloc_var(s, ty, b, false);
                        s
                    }
                };
                self.emit(Op::InitStore, 0, &[slot, p, ty.0]);
            }
            self.next = m;
        }
    }

    /// Opens the scope of the full-expression `e` (an
    /// `ExprWithCleanups`), unless it is the initializer of a held
    /// decomposition ([`Self::decl_held`]), whose scope is already open.
    /// Whether it opened one, for [`Self::close_ewc`].
    fn open_ewc(&mut self, e: ExprId) -> bool {
        if let Some(h) = self.held.as_mut()
            && h.ewc == Some(e)
        {
            h.ewc = None;
            return false;
        }
        self.open_scope(&[], true);
        true
    }

    fn close_ewc(&mut self, open: bool) {
        if open {
            self.close_scope();
        }
    }

    fn close_scope(&mut self) {
        if let Some(Some(mark)) = self.scopes.pop() {
            self.emit(Op::ScopeExit, 0, &[mark]);
        }
    }

    /// Releases the scopes from `depth` on (before a jump out of them).
    fn exit_scopes(&mut self, depth: usize) {
        if let Some(&Some(mark)) = self.scopes[depth..].iter().find(|m| m.is_some()) {
            self.emit(Op::ScopeExit, 0, &[mark]);
        }
    }

    /// A GNU statement expression (clang `VisitStmtExpr`): the statements
    /// of its block in order, then its last statement, which must be an
    /// expression statement, as the value (into `dst` when given). A
    /// statement that leaves it by `return`, `break` or `continue` is not
    /// supported, as in clang: the note is at that top-level statement.
    /// A class result initializes the object at `obj` (`(pointer, type)`)
    /// instead (WP-799).
    fn stmt_expr(&mut self, e: ExprId, dst: Option<u32>) {
        self.stmt_expr_to(e, dst, None);
    }

    fn stmt_expr_to(&mut self, e: ExprId, dst: Option<u32>, obj: Option<(u32, OTy)>) {
        let ast = self.b.ast();
        let body = ast.exprs.stmt_expr_body(e);
        let children = ast.lists.get(ast.stmts.compound_body(body)).to_vec();
        let Some((&last, init)) = children.split_last() else { return };
        let last = StmtId::new(last);
        let m = self.next;
        let decls = self.block_decls(&children);
        self.open_scope(&decls, false);
        for &c in init {
            let c = StmtId::new(c);
            let at = self.stmt_begin(c);
            self.stmt_exprs.push((at, self.breakables.len()));
            self.stmt(c);
            self.stmt_exprs.pop();
        }
        let ast = self.b.ast();
        if ast.stmts.get(last).kind() == StmtKind::ExprStmt {
            let x = ast.stmts.expr_stmt_expr(last);
            self.step(last);
            let temps = self.has_temps;
            if temps {
                self.open_scope(&[], true);
            }
            match (obj, dst) {
                (Some((p, ty)), _) => self.init(x, p, ty),
                (None, Some(dst)) => self.rv_into(x, dst),
                (None, None) => self.effect(x),
            }
            if temps {
                self.close_scope();
            }
        } else {
            let at = self.stmt_begin(last);
            self.trap_loc(at, STMT_EXPR_UNSUPPORTED.into());
        }
        self.close_scope();
        self.next = m;
    }

    /// Where statement `s` begins.
    fn stmt_begin(&self, s: StmtId) -> Loc {
        let ast = self.b.ast();
        if ast.stmts.get(s).kind() == StmtKind::ExprStmt {
            self.begin(ast.stmts.expr_stmt_expr(s))
        } else {
            ast.stmts.get(s).loc()
        }
    }

    fn block_decls(&self, children: &[u32]) -> Vec<DeclId> {
        let ast = self.b.ast();
        let mut v = Vec::new();
        for &c in children {
            let mut s = StmtId::new(c);
            // `l: int x = 1;` declares `x` in the enclosing block.
            while ast.stmts.get(s).kind() == StmtKind::LabelStmt {
                s = StmtId::new(ast.stmts.get(s).b());
            }
            if ast.stmts.get(s).kind() == StmtKind::DeclStmt {
                v.extend(
                    ast.lists.get(ast.stmts.decl_stmt_decls(s)).iter().map(|&d| DeclId::new(d)),
                );
            }
        }
        v
    }

    fn stmt_decls(&self, s: Option<StmtId>, var: Option<DeclId>) -> Vec<DeclId> {
        let mut v = match s {
            Some(s) => self.block_decls(&[s.index()]),
            None => Vec::new(),
        };
        v.extend(var);
        v
    }

    fn stmt(&mut self, s: StmtId) {
        self.step(s);
        let ast = self.b.ast();
        let n = *ast.stmts.get(s);
        let m = self.next;
        match n.kind() {
            StmtKind::CompoundStmt => {
                let children = ast.lists.get(ast.stmts.compound_body(s)).to_vec();
                let decls = self.block_decls(&children);
                let hunt = self.hunt_begin(s);
                self.open_scope(&decls, false);
                self.hunt_site(s, hunt);
                for c in children {
                    self.stmt(StmtId::new(c));
                }
                self.close_scope();
                self.next = m;
            }
            StmtKind::DeclStmt => {
                let decls = ast.lists.get(ast.stmts.decl_stmt_decls(s)).to_vec();
                for d in decls {
                    self.decl(DeclId::new(d));
                }
            }
            StmtKind::ExprStmt => {
                let e = ast.stmts.expr_stmt_expr(s);
                if self.has_temps {
                    self.open_scope(&[], true);
                    self.effect(e);
                    self.close_scope();
                } else {
                    self.effect(e);
                }
                self.next = m;
            }
            StmtKind::NullStmt => {}
            StmtKind::IfStmt => {
                let d = *ast.stmts.if_data(s);
                let kind = ast.stmts.if_kind(s);
                let decls = self.stmt_decls(d.init, d.cond_var);
                let hunt = self.hunt_begin(s);
                self.open_scope(&decls, false);
                self.hunt_site(s, hunt);
                if let Some(i) = d.init {
                    self.stmt(i);
                }
                if let Some(v) = d.cond_var {
                    self.decl_one(v);
                }
                match kind {
                    // `if consteval` takes its compound statement iff the
                    // evaluation is manifestly constant-evaluated
                    // ([stmt.if]/4): a run-time test of the evaluation's
                    // context, as `__builtin_is_constant_evaluated()`, since
                    // a trial fold runs the same code (spec/oven.md §9.1).
                    IfKind::Consteval | IfKind::NotConsteval => {
                        let r = self.reg();
                        // aux 16: the context alone (no -Wconstant-evaluated).
                        self.emit(Op::IsConstEval, 16, &[r]);
                        let j = self.jmp_if(r, kind == IfKind::NotConsteval);
                        if let Some(t) = d.then {
                            self.stmt(t);
                        }
                        if let Some(e) = d.els {
                            let end = self.jmp();
                            self.patch_here(j);
                            self.stmt(e);
                            self.patch_here(end);
                        } else {
                            self.patch_here(j);
                        }
                    }
                    _ => {
                        // [stmt.if]/2: the discarded substatement of an
                        // `if constexpr` is never executed (outside a
                        // template it may name what a lambda did not
                        // capture, [basic.def.odr]/5): only the taken one
                        // is compiled. The condition is still tested, as
                        // clang's `EvaluateStmt` does, for the step count.
                        // A value-dependent condition (in the body of a
                        // closure clang makes never dependent, though it
                        // names an open template parameter: a lambda in a
                        // default template argument) has no value: the
                        // evaluation fails without a note, as clang's
                        // `EvaluateCond` does (WP-3845).
                        if let Some(c) = d.cond
                            && is_dependent_valid(self.b.ast(), c)
                        {
                            self.trap(c, "");
                            self.close_scope();
                            self.next = m;
                            return;
                        }
                        let taken = match d.cond {
                            Some(c)
                                if kind == IfKind::Constexpr
                                    && self.node(c).kind() == ExprKind::ConstantExpr =>
                            {
                                self.stored_value(c)
                                    .and_then(|v| self.ast().consts.scalar(v))
                                    .and_then(|x| scalar_bits(&x))
                                    .map(|b| b != 0)
                            }
                            _ => None,
                        };
                        let (then, els) = match taken {
                            Some(true) => (d.then, d.els.and(None)),
                            Some(false) => (d.then.and(None), d.els),
                            None => (d.then, d.els),
                        };
                        let j = match d.cond {
                            Some(c) => {
                                let r = self.rv(c);
                                self.cond_bindings(d.cond_var);
                                Some(self.jmp_if(r, false))
                            }
                            None => None,
                        };
                        if let Some(t) = then {
                            self.stmt(t);
                        }
                        if let Some(e) = els {
                            let end = self.jmp();
                            if let Some(j) = j {
                                self.patch_here(j);
                            }
                            self.stmt(e);
                            self.patch_here(end);
                        } else if let Some(j) = j {
                            self.patch_here(j);
                        }
                    }
                }
                self.close_scope();
                self.next = m;
            }
            StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => {
                self.loop_stmt(s, n.kind());
                self.next = m;
            }
            StmtKind::SwitchStmt => {
                self.switch_stmt(s);
                self.next = m;
            }
            StmtKind::CXXForRangeStmt => {
                self.range_for_stmt(s);
                self.next = m;
            }
            StmtKind::CXXExpansionStmt if ast.stmts.expansion_expanded(s) => {
                self.expansion_stmt(s);
                self.next = m;
            }
            StmtKind::BreakStmt | StmtKind::ContinueStmt => {
                let brk = n.kind() == StmtKind::BreakStmt;
                let idx = if brk {
                    self.breakables.len().checked_sub(1)
                } else {
                    self.breakables.iter().rposition(|b| b.conts.is_some())
                };
                // A jump leaving a statement expression is unsupported
                // (clang `note_constexpr_stmt_expr_unsupported`): one in
                // a loop or switch header leaves it for the statement,
                // whose breakable is not open yet (spec/sema.md §7.4a).
                if let Some(&(at, outside)) = self.stmt_exprs.last()
                    && idx.is_none_or(|i| i < outside)
                {
                    self.trap_loc(at, STMT_EXPR_UNSUPPORTED.into());
                    return;
                }
                let Some(idx) = idx else {
                    self.trap_loc(n.loc(), "kiln: 'break' or 'continue' outside a loop".into());
                    return;
                };
                let depth =
                    if brk { self.breakables[idx].depth } else { self.breakables[idx].cont_depth };
                self.exit_scopes(depth);
                let j = self.jmp();
                let b = &mut self.breakables[idx];
                if brk {
                    b.breaks.push(j);
                } else if let Some(c) = &mut b.conts {
                    c.push(j);
                }
            }
            StmtKind::ReturnStmt => {
                if let Some(&(at, _)) = self.stmt_exprs.last() {
                    self.trap_loc(at, STMT_EXPR_UNSUPPORTED.into());
                    return;
                }
                let v = ast.stmts.return_value(s);
                // clang 22 drops a `return` whose operand has an error
                // (`containsErrors()`): evaluation goes on past it, to
                // "control reached end of constexpr function" when nothing
                // else returns (spec/oven.md "Erroneous expressions").
                if self.o.clang_compat >= 22
                    && v.is_some_and(|v| ast.exprs.is_erroneous_operand(v, &ast.lists))
                {
                    return;
                }
                let posts = !self.posts.is_empty();
                match (self.ret, v) {
                    (RetKind::Sret(ty), Some(v)) => {
                        self.init(v, 0, ty);
                        if posts {
                            self.check_posts(Some(0));
                        }
                        self.emit(Op::Ret, 0, &[0]);
                    }
                    (RetKind::Scalar(_), Some(v)) if self.ret_ref => {
                        let r = self.reg();
                        self.bind_ref(v, r);
                        if posts {
                            self.check_posts(Some(r));
                        }
                        self.emit(Op::Ret, 1, &[r]);
                    }
                    (RetKind::Scalar(_), Some(v)) => {
                        let r = self.rv(v);
                        if posts {
                            self.check_posts(Some(r));
                        }
                        self.emit(Op::Ret, 1, &[r]);
                    }
                    (_, v) => {
                        if let Some(v) = v {
                            self.effect(v);
                        }
                        if posts {
                            self.check_posts(None);
                        }
                        self.emit(Op::Ret, 0, &[0]);
                    }
                }
                self.next = m;
            }
            // [stmt.label]/1, [stmt.switch]/5: a label reached in order
            // evaluates its statement (clang `EvaluateStmt`, one step for
            // the label). A label nested in a sub-statement of the body is
            // also the target of a jump from its switch
            // ([`Compiler::nested_label`]); one in a statement the hunt
            // does not enter (a try-block, a range-based `for`, a
            // statement expression: ill-formed, [stmt.dcl]/3, [except.pre]/2)
            // fails as a target (`switch_stmt`) but not when flowed into.
            StmtKind::CaseStmt | StmtKind::DefaultStmt => {
                if self.is_nested_label(s) {
                    self.nested_label(s);
                }
                let ast = self.b.ast();
                let sub = if n.kind() == StmtKind::CaseStmt {
                    ast.stmts.case_data(s).sub
                } else {
                    ast.stmts.default_sub(s)
                };
                self.stmt(sub);
            }
            // [expr.const]/5: evaluating a goto statement is not a core
            // constant expression (clang: the generic note at the `goto`).
            // [dcl.asm]/1, [expr.const]/5: an asm statement is never a
            // core constant expression (clang: the generic note at `asm`;
            // spec/oven.md, WP-140).
            // A coroutine body or `co_return` ([dcl.constexpr]/3,
            // [expr.const]/5.23: a coroutine is never constexpr; clang's
            // `EvaluateStmt` has no case for either: the generic note at
            // the statement, spec/oven.md, WP-351).
            StmtKind::GotoStmt
            | StmtKind::IndirectGotoStmt
            | StmtKind::GCCAsmStmt
            | StmtKind::CoroutineBodyStmt
            | StmtKind::CoreturnStmt => {
                self.trap_loc(n.loc(), "subexpression not valid in a constant expression".into());
            }
            // A label is evaluated by evaluating its statement (clang
            // charges a step for each: `EvaluateStmt` recurses).
            StmtKind::LabelStmt => self.stmt(StmtId::new(n.b())),
            // [expr.const]/5.25 (C++20, P1002): a try-block is evaluated by
            // evaluating its compound statement (clang `EvaluateStmt`, one
            // step for the try itself); from C++26 (P3068) its handlers
            // catch exceptions thrown in it (`compile/except.rs`).
            StmtKind::CXXTryStmt => self.try_stmt(s, None),
            // [dcl.attr.assume]/1, [expr.const]/5.8: an assumption that
            // would evaluate to false is not a core constant expression;
            // one with possible side effects is ignored (clang
            // `EvaluateStmt`, `note_constexpr_assumption_failed` at the
            // assumption's `getExprLoc`).
            StmtKind::AttributedStmt => {
                let nodes: Vec<kiln_ast::attr::AttrNode> = ast
                    .lists
                    .iter::<kiln_ast::AttrId>(ast.stmts.stmt_attrs(s))
                    .map(|a| *ast.attrs.get(a))
                    .collect();
                let sub = ast.stmts.sub_stmt(s);
                for node in nodes {
                    if node.kind != kiln_ast::attr::AttrKind::ASSUME
                        || node.flags & kiln_ast::attr::AttrNode::ASSUME_IGNORED != 0
                    {
                        continue;
                    }
                    let Some(e) = <ExprId as kiln_ast::ids::RawId>::from_raw(node.a) else {
                        continue;
                    };
                    let r = if self.has_temps {
                        self.open_scope(&[], true);
                        let r = self.rv(e);
                        self.close_scope();
                        r
                    } else {
                        self.rv(e)
                    };
                    let ok = self.jmp_if(r, true);
                    self.trap_loc(Loc::from_raw(node.b), "assumption evaluated to false".into());
                    self.patch_here(ok);
                }
                self.stmt(sub);
            }
            // [stmt.contract.assert]: not evaluated under the ignore
            // semantic (spec/contracts.md §6.4).
            StmtKind::ContractAssertStmt => {
                if ast.contract_semantic.checks() {
                    self.contract_check(s);
                }
            }
            // An expansion statement is left unexpanded only where it is
            // dependent (`act_on_finish_expansion`): in a template pattern,
            // which the Oven never compiles, or in the body of a closure
            // clang makes never dependent though it names an open template
            // parameter (`is_dependent_valid`): the evaluation fails
            // without a note (WP-3845).
            StmtKind::CXXExpansionStmt => self.trap_loc(n.loc(), String::new()),
            StmtKind::CXXCatchStmt => unreachable!(
                "a handler is only ever a child of its try-block (`act_on_catch`'s results \
                 go to `act_on_try` alone), compiled by `try_stmt`"
            ),
        }
    }

    fn loop_stmt(&mut self, s: StmtId, kind: StmtKind) {
        let d = *self.b.ast().stmts.loop_data(s);
        let decls = self.stmt_decls(d.init, None);
        let hunt = self.hunt_begin(s);
        self.open_scope(&decls, false);
        self.hunt_site(s, hunt);
        if let Some(i) = d.init {
            self.stmt(i);
        }
        let top = self.here();
        let iter = self.has_temps || d.cond_var.is_some();
        let break_depth = self.scopes.len();
        if iter {
            let decls: Vec<DeclId> = d.cond_var.into_iter().collect();
            let hunt = self.hunt_begin(s).map(|_| top);
            self.open_scope(&decls, true);
            self.hunt_site(s, hunt);
        }
        let mut exit = None;
        if kind != StmtKind::DoStmt {
            if let Some(v) = d.cond_var {
                self.decl_one(v);
            }
            if let Some(c) = d.cond {
                let m = self.next;
                let r = self.rv(c);
                // The bindings' registers live as long as the loop (the
                // statement's caller resets `next`).
                if !self.cond_bindings(d.cond_var) {
                    self.next = m;
                }
                exit = Some(self.jmp_if(r, false));
            }
        }
        let cont_depth = self.scopes.len();
        self.breakables.push(Breakable {
            breaks: Vec::new(),
            conts: Some(Vec::new()),
            depth: break_depth,
            cont_depth,
        });
        if let Some(b) = d.body {
            self.stmt(b);
        }
        let b = self.breakables.pop().unwrap_or(Breakable {
            breaks: Vec::new(),
            conts: None,
            depth: 0,
            cont_depth: 0,
        });
        let cont = self.here();
        for j in b.conts.unwrap_or_default() {
            self.patch(j, cont);
        }
        if kind == StmtKind::DoStmt {
            let mut back = None;
            if let Some(c) = d.cond {
                let m = self.next;
                let r = self.rv(c);
                if iter {
                    let mark = self.scopes.last().copied().flatten().unwrap_or(0);
                    self.emit(Op::ScopeExit, 0, &[mark]);
                }
                back = Some(self.jmp_if(r, true));
                self.next = m;
            }
            if let Some(j) = back {
                self.patch(j, top);
            }
            if iter {
                self.scopes.pop();
            }
        } else {
            if let Some(i) = d.inc {
                let m = self.next;
                self.effect(i);
                self.next = m;
            }
            if iter {
                let mark = self.scopes.last().copied().flatten().unwrap_or(0);
                self.emit(Op::ScopeExit, 0, &[mark]);
            }
            let j = self.jmp();
            self.patch(j, top);
            if let Some(x) = exit {
                self.patch_here(x);
            }
            if iter {
                self.close_scope();
            }
        }
        let end = self.here();
        for j in b.breaks {
            self.patch(j, end);
        }
        self.close_scope();
    }

    /// A range-based `for` (clang `EvaluateStmt` on `CXXForRangeStmt`):
    /// the init-statement and `__range`, `__begin`, `__end` in the
    /// statement's scope; per iteration the condition, the loop variable
    /// and the body, then `++__begin` before the loop variable is
    /// destroyed. The temporaries of the for-range-initializer extended
    /// to `__range` (P2718) live in the statement's scope.
    fn range_for_stmt(&mut self, s: StmtId) {
        let ast = self.b.ast();
        let d = *ast.stmts.range_for_data(s);
        let loc = ast.stmts.get(s).loc();
        let (Some(begin), Some(end), Some(cond), Some(inc)) = (d.begin, d.end, d.cond, d.inc)
        else {
            // A dependent range (in a closure clang makes never dependent,
            // `is_dependent_valid`) has no iterators yet: the evaluation
            // fails without a note, as clang's (WP-3845).
            if ast
                .decls
                .var(d.range)
                .and_then(|v| v.init)
                .is_some_and(|i| is_dependent_valid(ast, i))
            {
                self.trap_loc(loc, String::new());
                return;
            }
            self.trap_loc(loc, "kiln: a range-based for statement without its iterators".into());
            return;
        };
        let mut decls = self.stmt_decls(d.init, None);
        decls.extend([d.range, begin, end]);
        self.open_scope(&decls, false);
        if let Some(i) = d.init {
            self.stmt(i);
        }
        // One step for each implicit declaration statement, as clang.
        for v in [d.range, begin, end] {
            self.pending.push(self.b.ast().decls.get(v).loc());
            self.decl(v);
        }
        let top = self.here();
        let break_depth = self.scopes.len();
        self.open_scope(&[d.loop_var], self.has_temps);
        let iter = self.scopes.last().copied().flatten();
        let m = self.next;
        let r = self.rv(cond);
        let exit = self.jmp_if(r, false);
        self.next = m;
        let cont_depth = self.scopes.len();
        self.breakables.push(Breakable {
            breaks: Vec::new(),
            conts: Some(Vec::new()),
            depth: break_depth,
            cont_depth,
        });
        self.pending.push(self.b.ast().decls.get(d.loop_var).loc());
        self.decl(d.loop_var);
        self.stmt(d.body);
        let b = self.breakables.pop().unwrap_or(Breakable {
            breaks: Vec::new(),
            conts: None,
            depth: 0,
            cont_depth: 0,
        });
        let cont = self.here();
        for j in b.conts.unwrap_or_default() {
            self.patch(j, cont);
        }
        let m = self.next;
        self.effect(inc);
        self.next = m;
        if let Some(mark) = iter {
            self.emit(Op::ScopeExit, 0, &[mark]);
        }
        let j = self.jmp();
        self.patch(j, top);
        self.patch_here(exit);
        self.close_scope();
        let end_pc = self.here();
        for j in b.breaks {
            self.patch(j, end_pc);
        }
        self.close_scope();
    }

    /// An expanded expansion statement ([stmt.expand]/5, P1306R5): the
    /// init-statement and the prelude in the statement's scope, then each
    /// element's block in order. `break` leaves the statement; `continue`
    /// ends the current element's block (the next one follows).
    fn expansion_stmt(&mut self, s: StmtId) {
        let ast = self.b.ast();
        let d = *ast.stmts.expansion_data(s);
        let prelude: Vec<u32> = ast.lists.get(d.prelude).to_vec();
        let elems: Vec<u32> = ast.lists.get(d.expansions).to_vec();
        let mut decls = self.stmt_decls(d.init, None);
        decls.extend(self.block_decls(&prelude));
        self.open_scope(&decls, false);
        if let Some(i) = d.init {
            self.stmt(i);
        }
        for p in prelude {
            self.stmt(StmtId::new(p));
        }
        let depth = self.scopes.len();
        let mut breaks = Vec::new();
        for e in elems {
            self.breakables.push(Breakable {
                breaks: Vec::new(),
                conts: Some(Vec::new()),
                depth,
                cont_depth: depth,
            });
            self.stmt(StmtId::new(e));
            let b = self.breakables.pop().unwrap_or(Breakable {
                breaks: Vec::new(),
                conts: None,
                depth: 0,
                cont_depth: 0,
            });
            let next = self.here();
            for j in b.conts.unwrap_or_default() {
                self.patch(j, next);
            }
            breaks.extend(b.breaks);
        }
        let end = self.here();
        for j in breaks {
            self.patch(j, end);
        }
        self.close_scope();
    }

    /// Where a hunt site of statement `s` begins ([`Compiler::hunt_site`]):
    /// `Some(pc)` before `s` opens a scope when `s` encloses a label
    /// nested in the innermost switch's body.
    fn hunt_begin(&mut self, s: StmtId) -> Option<u32> {
        let on_path = matches!(self.switches.last(), Some(Some(ns)) if ns.paths.contains_key(&s));
        on_path.then(|| self.here())
    }

    /// A hunt site: statement `s`, enclosing nested labels of the
    /// innermost switch, opened a scope from `begin`. A jump toward one
    /// of those labels lands at `begin`, so the scope's objects are
    /// allocated as on entry, then goes on toward its label (one test of
    /// `sel` on the ordinary path). Nothing is emitted when the scope
    /// allocated nothing: the jump goes on past it.
    fn hunt_site(&mut self, s: StmtId, begin: Option<u32>) {
        let Some(begin) = begin else { return };
        if self.o.code.len() as u32 == begin {
            return;
        }
        let Some(Some(ns)) = self.switches.last_mut() else { return };
        let Some(ks) = ns.paths.get(&s).cloned() else { return };
        let sel = ns.sel;
        let ks: Vec<usize> = ks.into_iter().filter(|&k| !ns.labels[k].reached).collect();
        if ks.is_empty() {
            return;
        }
        for &k in &ks {
            for j in std::mem::take(&mut ns.labels[k].open) {
                self.o.code[j] = begin;
            }
        }
        let skip = self.jmp_if(sel, false);
        let mut out = Vec::new();
        if let [k] = ks[..] {
            out.push((k, self.jmp()));
        } else {
            let t = self.reg();
            for &k in &ks {
                self.konst(t, k as u128 + 1);
                self.emit(Op::ICmp, int_aux(32, false) | cmp::EQ << 9, &[t, sel, t]);
                out.push((k, self.jmp_if(t, true)));
            }
        }
        self.patch_here(skip);
        if let Some(Some(ns)) = self.switches.last_mut() {
            for (k, j) in out {
                ns.labels[k].open.push(j);
            }
        }
    }

    /// Whether `s` is a label nested in a sub-statement of the innermost
    /// switch's body.
    fn is_nested_label(&self, s: StmtId) -> bool {
        matches!(self.switches.last(), Some(Some(ns)) if ns.labels.iter().any(|l| l.stmt == s))
    }

    /// The nested label `s` ([`Compiler::is_nested_label`]): the jumps
    /// toward it land on its pad, which clears `sel`.
    fn nested_label(&mut self, s: StmtId) {
        let Some(Some(ns)) = self.switches.last() else { return };
        let Some(k) = ns.labels.iter().position(|l| l.stmt == s) else { return };
        // The label is before its own step, as a direct child's.
        let own = self.pending.pop();
        let label = self.here();
        self.pending.extend(own);
        let Some(Some(ns)) = self.switches.last_mut() else { return };
        let l = &mut ns.labels[k];
        l.reached = true;
        let (pad, pad_jmp, open) = (l.pad, l.pad_jmp, std::mem::take(&mut l.open));
        self.o.code[pad_jmp] = label;
        for j in open {
            self.o.code[j] = pad;
        }
    }

    fn switch_stmt(&mut self, s: StmtId) {
        let ast = self.b.ast();
        let d = *ast.stmts.switch_data(s);
        let body = d.body;
        let body_is_compound = ast.stmts.get(body).kind() == StmtKind::CompoundStmt;
        let children: Vec<StmtId> = if body_is_compound {
            ast.lists.get(ast.stmts.compound_body(body)).iter().map(|&c| StmtId::new(c)).collect()
        } else {
            vec![body]
        };
        // Collect the case labels: direct children of the body and their
        // chains, then those nested in sub-statements of the body.
        let mut targets: Vec<CaseTarget> = Vec::new();
        let mut nested: Vec<StmtId> = Vec::new();
        let mut paths: FxHashMap<StmtId, Vec<usize>> = FxHashMap::default();
        let mut pre = Vec::new();
        if body_is_compound {
            pre.push(ast.stmts.get(body).loc());
        }
        for &c in &children {
            let mut chain = pre.clone();
            let mut cur = c;
            loop {
                let k = ast.stmts.get(cur).kind();
                let (range, sub) = match k {
                    StmtKind::CaseStmt => (case_range(ast, cur), ast.stmts.case_data(cur).sub),
                    StmtKind::DefaultStmt => (None, ast.stmts.default_sub(cur)),
                    // `[[likely]] case 1:`: one step on the way in.
                    _ if attributed_label(ast, cur) => {
                        chain.push(ast.stmts.get(cur).loc());
                        cur = ast.stmts.sub_stmt(cur);
                        continue;
                    }
                    _ => break,
                };
                targets.push(CaseTarget {
                    stmt: cur,
                    range,
                    pre: chain.clone(),
                    stub_jmp: 0,
                    nested: None,
                    unhunted: false,
                });
                chain.push(ast.stmts.get(cur).loc());
                cur = sub;
            }
            // The labels nested in the child's statement, each reached
            // after the steps of hunting through it.
            let first = nested.len();
            nested_labels(ast, cur, &mut Vec::new(), &mut nested, &mut paths);
            for (i, &l) in nested.iter().enumerate().skip(first) {
                let mut at = chain.clone();
                hunt_to(ast, cur, l, &mut at);
                let range = case_range(ast, l);
                targets.push(CaseTarget {
                    stmt: l,
                    range,
                    pre: at,
                    stub_jmp: 0,
                    nested: Some(i),
                    unhunted: false,
                });
            }
            hunt_cost(ast, c, &mut pre);
        }
        // The labels of this switch the hunt does not reach: those in a
        // try-block, a handler, a range-based `for`, a statement
        // expression (all ill-formed jumps, [stmt.dcl]/3, [except.pre]/2,
        // diagnosed by sema). Selecting one fails at the label, as clang's
        // `EvaluateSwitch` on `ESR_CaseNotFound`.
        for &l in ast.lists.get(d.cases) {
            let l = StmtId::new(l);
            if targets.iter().all(|t| t.stmt != l) {
                let range = case_range(ast, l);
                targets.push(CaseTarget {
                    stmt: l,
                    range,
                    pre: Vec::new(),
                    stub_jmp: 0,
                    nested: None,
                    unhunted: true,
                });
            }
        }
        let ctx_decls = self.stmt_decls(d.init, d.cond_var);
        self.open_scope(&ctx_decls, false);
        if let Some(i) = d.init {
            self.stmt(i);
        }
        if let Some(v) = d.cond_var {
            self.decl_one(v);
        }
        let cond_ty = self.ety(d.cond);
        let (cw, cs) = match self.o.types.kind(cond_ty) {
            TyKind::Int { width, signed } => (u32::from(width), signed),
            _ => (8, false),
        };
        let wide_cond = self.o.types.wide(cond_ty).is_some();
        let c = if wide_cond { self.wide_place(d.cond) } else { self.rv(d.cond) };
        // [stmt.pre]/4 (P0963): tuple-like bindings after the condition.
        self.cond_bindings(d.cond_var);
        let block_decls = if body_is_compound {
            let ch: Vec<u32> = children.iter().map(|s| s.index()).collect();
            self.block_decls(&ch)
        } else {
            Vec::new()
        };
        self.open_scope(&block_decls, false);
        // A label nested in a sub-statement is reached by a jump that
        // descends through the scope entries on its way: `sel` names it.
        let sel = if nested.is_empty() {
            None
        } else {
            let r = self.reg();
            self.konst(r, 0);
            Some(r)
        };
        // Dispatch.
        let t = self.reg();
        let mut stubs: Vec<(usize, usize)> = Vec::new();
        let aux_eq = int_aux(cw as u8, cs) | cmp::EQ << 9;
        for (i, tg) in targets.iter().enumerate() {
            let Some((lo, hi)) = tg.range else { continue };
            if wide_cond {
                // A wide condition: each case value compared in memory.
                let cd = *self.b.ast().stmts.case_data(tg.stmt);
                if let Some(rhs) = cd.rhs {
                    let u = self.reg();
                    self.wide_case_cmp(cmp::GE, u, c, cond_ty, cd.lhs);
                    let skip = self.jmp_if(u, false);
                    self.wide_case_cmp(cmp::LE, u, c, cond_ty, rhs);
                    let j = self.jmp_if(u, true);
                    stubs.push((i, j));
                    self.patch_here(skip);
                } else {
                    self.wide_case_cmp(cmp::EQ, t, c, cond_ty, cd.lhs);
                    let j = self.jmp_if(t, true);
                    stubs.push((i, j));
                }
                continue;
            }
            let (lo, hi) = (crate::arith::canon(lo, cw, cs), crate::arith::canon(hi, cw, cs));
            if lo == hi {
                self.konst(t, lo);
                self.emit(Op::ICmp, aux_eq, &[t, c, t]);
                let j = self.jmp_if(t, true);
                stubs.push((i, j));
            } else {
                let u = self.reg();
                self.konst(t, lo);
                self.emit(Op::ICmp, int_aux(cw as u8, cs) | cmp::GE << 9, &[u, c, t]);
                let skip = self.jmp_if(u, false);
                self.konst(t, hi);
                self.emit(Op::ICmp, int_aux(cw as u8, cs) | cmp::LE << 9, &[u, c, t]);
                let j = self.jmp_if(u, true);
                stubs.push((i, j));
                self.patch_here(skip);
            }
        }
        let default = targets.iter().position(|t| t.range.is_none());
        let none = self.jmp();
        if let Some(di) = default {
            stubs.push((di, none));
        }
        // Stubs charging the hunt's steps.
        let mut labels: Vec<NestedLabel> = nested
            .iter()
            .map(|&stmt| NestedLabel { stmt, open: Vec::new(), pad: 0, pad_jmp: 0, reached: false })
            .collect();
        for &(i, j) in &stubs {
            self.patch_here(j);
            if targets[i].unhunted {
                let loc = self.b.ast().stmts.get(targets[i].stmt).loc();
                self.trap_loc(loc, STMT_EXPR_UNSUPPORTED.into());
                continue;
            }
            let pre = targets[i].pre.clone();
            self.pending.extend(pre);
            match (targets[i].nested, sel) {
                (Some(k), Some(sel)) => {
                    self.konst(sel, k as u128 + 1);
                    let j = self.jmp();
                    labels[k].open.push(j);
                }
                _ => targets[i].stub_jmp = self.jmp(),
            }
        }
        // The nested labels' pads, out of line.
        if let Some(sel) = sel {
            for l in &mut labels {
                l.pad = self.here();
                self.konst(sel, 0);
                l.pad_jmp = self.jmp();
            }
        }
        let mut end_jumps = Vec::new();
        if default.is_none() {
            end_jumps.push(none);
        }
        // The body.
        let depth = self.scopes.len() - 1;
        self.breakables.push(Breakable {
            breaks: Vec::new(),
            conts: None,
            depth,
            cont_depth: depth,
        });
        self.switches.push(sel.map(|sel| NestedLabels { sel, labels, paths }));
        for &ch in &children {
            let mut cur = ch;
            loop {
                let ast = self.b.ast();
                let k = ast.stmts.get(cur).kind();
                let sub = match k {
                    StmtKind::CaseStmt => ast.stmts.case_data(cur).sub,
                    StmtKind::DefaultStmt => ast.stmts.default_sub(cur),
                    _ if attributed_label(ast, cur) => {
                        let sub = ast.stmts.sub_stmt(cur);
                        self.step(cur);
                        cur = sub;
                        continue;
                    }
                    _ => {
                        self.stmt(cur);
                        break;
                    }
                };
                let label = self.here();
                for tg in &targets {
                    if tg.stmt == cur && tg.stub_jmp != 0 {
                        self.o.code[tg.stub_jmp] = label;
                    }
                }
                self.step(cur);
                cur = sub;
            }
        }
        let b = self.breakables.pop().map(|b| b.breaks).unwrap_or_default();
        let ns = self.switches.pop().flatten();
        self.close_scope();
        let end = self.here();
        for j in b.into_iter().chain(end_jumps) {
            self.patch(j, end);
        }
        // A nested label the body did not compile (`nested_labels`
        // descends only statements `stmt` compiles, so none today): the
        // hunt did not find it, and selecting it fails at the label, as
        // clang's `EvaluateSwitch` on `ESR_CaseNotFound`.
        if let Some(ns) = ns
            && ns.labels.iter().any(|l| !l.reached)
        {
            let over = self.jmp();
            for l in ns.labels.iter().filter(|l| !l.reached) {
                let at = self.here();
                for &j in l.open.iter().chain([&l.pad_jmp]) {
                    self.patch(j, at);
                }
                let loc = self.b.ast().stmts.get(l.stmt).loc();
                self.trap_loc(loc, STMT_EXPR_UNSUPPORTED.into());
            }
            self.patch_here(over);
        }
        // A target whose stub was never reached by the linear pass (cannot
        // happen for direct children) would jump to 0: point it at the end.
        for tg in targets.iter().filter(|t| t.nested.is_none()) {
            if tg.stub_jmp != 0 && self.o.code[tg.stub_jmp] == 0 {
                self.o.code[tg.stub_jmp] = end;
            }
        }
        self.close_scope();
    }

    /// A declaration in a `DeclStmt` (or a condition variable); a
    /// decomposition's holding variables follow it.
    fn decl(&mut self, d: DeclId) {
        let hs = holding_vars(self.b.ast(), d);
        if let Some(init) = self.held_decomp_init(d, &hs) {
            self.decl_held(d, init, &hs);
        } else {
            self.decl_one(d);
            for h in hs {
                self.decl_one(h);
            }
        }
        self.bind_reflected(d);
    }

    /// The initializer of block-scope automatic decomposition `d` with
    /// holding variables `hs` whose temporaries must persist until they
    /// are initialized ([`Self::decl_held`]).
    fn held_decomp_init(&self, d: DeclId, hs: &[DeclId]) -> Option<ExprId> {
        let ast = self.b.ast();
        let v = ast.decls.var(d)?;
        let init = v.init?;
        let ok = !hs.is_empty()
            && self.held.is_none()
            && is_local_var(ast, d)
            && !v.spec.is_constexpr()
            && ast.exprs.get(init).kind() == ExprKind::ExprWithCleanups;
        ok.then_some(init)
    }

    /// CWG2867 ([dcl.struct.bind]/4, [class.temporary]/5): the `get`
    /// calls initializing the holding variables `hs` of decomposition `d`
    /// belong to the full-expression of its initializer `init`, so its
    /// temporaries are destroyed only after the last of them. The
    /// storage of every temporary the variables extend is allocated
    /// first, outside that full-expression's scope; their destructions,
    /// and `d`'s, are registered after it, in construction order.
    fn decl_held(&mut self, d: DeclId, init: ExprId, hs: &[DeclId]) {
        let mut inits = vec![init];
        inits.extend(hs.iter().filter_map(|&h| self.b.ast().decls.var(h).and_then(|v| v.init)));
        let ext: Vec<_> = inits.iter().map(|&i| self.begin_extended(i)).collect();
        self.held = Some(class::Held { d, ewc: Some(init), inits, local: None });
        self.open_scope(&[], true);
        self.decl_one(d);
        if let Some(h) = self.held.as_mut() {
            h.ewc = None;
        }
        for &h in hs {
            self.decl_one(h);
        }
        self.close_scope();
        let local = self.held.take().and_then(|h| h.local);
        for (i, e) in ext.iter().enumerate() {
            self.end_extended(e);
            if i == 0
                && let Some((p, ty)) = local
            {
                self.end_local_init(d, p, ty);
            }
        }
    }

    /// A condition variable's tuple-like bindings, initialized after the
    /// condition is evaluated ([stmt.pre]/4, P0963).
    /// Whether there were any.
    fn cond_bindings(&mut self, v: Option<DeclId>) -> bool {
        let hs = v.map(|v| holding_vars(self.b.ast(), v)).unwrap_or_default();
        for &h in &hs {
            self.decl_one(h);
        }
        if let Some(v) = v {
            self.bind_reflected(v);
        }
        !hs.is_empty()
    }

    fn decl_one(&mut self, d: DeclId) {
        // A constexpr local's initializer is a constant expression of its
        // own ([expr.const]/22): manifestly constant-evaluated, never
        // plainly (spec/consteval-blocks.md §3, spec/oven.md).
        let ast = self.b.ast();
        let n = *ast.decls.get(d);
        if n.kind() != DeclKind::Var || !is_local_var(ast, d) {
            return self.decl_one_var(d);
        }
        let Some(v) = ast.decls.var(d).copied() else {
            return self.decl_one_var(d);
        };
        if v.spec.is_constexpr() {
            // The value sema recorded when it checked the initializer at its
            // point (`check_constexpr_init`): materialized, the initializer is
            // not evaluated again (spec/oven.md "Constexpr locals", WP-1673).
            if let Some(how) = self.recorded_local(d)
                && self.decl_materialized(d, how)
            {
                return;
            }
            let saved = self.reg();
            self.emit(Op::IsConstEval, 4, &[saved]);
            self.decl_one_var(d);
            self.emit(Op::IsConstEval, 8, &[saved]);
            return;
        }
        // A block-scope variable potentially usable in constant expressions
        // ([expr.const]/4: `const` non-volatile integral/enumeration or
        // reference, including structured-binding decompositions and
        // tuple-like holding variables): materialize a recorded value if
        // present, and when its initializer can observe `const_context`, try
        // standalone constant initialization in non-manifest evaluations
        // (WP-3795). Under CWG 3135, a holding variable whose object is a
        // lifetime-extended temporary `t` has object type `T_i` (not a
        // reference): it is potentially-constant iff `T_i` is a `const`
        // non-volatile integral or enumeration type ([expr.const.init]/4).
        // Non-potentially-constant holding objects and held decompositions
        // with an unconditional automatic extended temporary stay on the
        // ambient path.
        if let Some(init) = v.init
            && let Some(q) = n.ty()
            && !n.has(kiln_ast::decl::DeclFlags::INVALID)
            && is_const_usable_type(ast, q)
        {
            if let Some(how) = self.recorded_local(d)
                && self.decl_materialized(d, how)
            {
                return;
            }
            let holding_mte = crate::value::holding_object_temp_mte(self.b.ast(), d);
            let holding_const_obj = holding_mte.and_then(|(t, mte)| {
                let tq = self.b.ast().decls.get(t).ty()?;
                (!self.b.ast().types.is_reference(tq) && is_const_usable_type(self.b.ast(), tq))
                    .then_some((t, tq, mte))
            });
            let binds_local_temp = (holding_mte.is_some() && holding_const_obj.is_none())
                || (self.held.is_some()
                    && self.extended_temps(init, StorageDuration::Automatic).iter().any(
                        |&(m, _, arm)| !arm && holding_const_obj.is_none_or(|(_, _, hm)| m != hm),
                    ));
            if !binds_local_temp && may_observe_const_context(self.b.ast(), init) {
                return self.decl_const_local(d, q, init, holding_const_obj);
            }
        }
        self.decl_one_var(d);
    }

    /// Initializes a non-`constexpr` block-scope potentially-constant local
    /// (`const` non-volatile integral/enumeration, reference, or CWG 3135
    /// holding object of `const` non-volatile integral/enumeration type) whose
    /// initializer may observe `const_context`: in a non-manifest evaluation,
    /// tries standalone constant initialization via `bi::CONST_LOCAL`, falling
    /// back to ambient-mode `decl_one_var` when the evaluation is already
    /// manifest or the initializer is not constant (WP-3795).
    fn decl_const_local(
        &mut self,
        d: DeclId,
        q: QualType,
        init: ExprId,
        holding_const_obj: Option<(DeclId, QualType, ExprId)>,
    ) {
        if let Some((t, tq, mte)) = holding_const_obj {
            let ty_t = self.ty(tq);
            if self.o.types.wide(ty_t).is_some() {
                return self.decl_one_var(d);
            }
            let ref_ty = self.ty(q);
            let g = self.o.global_index(self.b.ast(), d);
            let ok = self.reg();
            let val = self.reg();
            let loc = self.begin(init);
            self.emit_site(
                Op::Builtin,
                crate::kbc::bi::CONST_LOCAL | (2 << 8),
                &[ok, val, 0, 0, g, ty_t.0],
                init,
                loc,
            );
            let res = self.reg();
            let to_fallback = self.jmp_if(ok, false);
            let p = self.ext_temps.get(&mte).copied().unwrap_or_else(|| {
                let r = self.reg();
                self.alloc_var(r, ty_t, t, true);
                r
            });
            self.emit_at(Op::InitStore, 0, &[p, val, ty_t.0], init);
            if let Some(&slot) = self.refl_refs.get(&d) {
                let sp = if slot == u32::MAX {
                    let sp = self.reg();
                    self.alloc_var(sp, ref_ty, d, false);
                    sp
                } else {
                    slot
                };
                self.emit(Op::InitStore, 0, &[sp, p, ref_ty.0]);
            }
            self.emit(Op::Mov, 0, &[res, p]);
            let to_done = self.jmp();
            self.patch_here(to_fallback);
            self.decl_one_var(d);
            if let Some(Local::Mem(r2)) = self.locals.get(&d).copied() {
                self.emit(Op::Mov, 0, &[res, r2]);
            }
            self.patch_here(to_done);
            self.locals.insert(d, Local::Mem(res));
            return;
        }
        let is_ref = is_reference_var(self.b.ast(), d);
        let ty = self.ty(q);
        if self.o.types.wide(ty).is_some() {
            return self.decl_one_var(d);
        }
        let g = self.o.global_index(self.b.ast(), d);
        let ok = self.reg();
        let val = self.reg();
        let loc = self.begin(init);
        self.emit_site(
            Op::Builtin,
            crate::kbc::bi::CONST_LOCAL | u32::from(is_ref) << 8,
            &[ok, val, 0, 0, g, ty.0],
            init,
            loc,
        );
        if is_ref {
            let to_fallback = self.jmp_if(ok, false);
            if let Some(&slot) = self.refl_refs.get(&d) {
                let p = if slot == u32::MAX {
                    let p = self.reg();
                    self.alloc_var(p, ty, d, false);
                    p
                } else {
                    slot
                };
                self.emit(Op::InitStore, 0, &[p, val, ty.0]);
            }
            let to_done = self.jmp();
            self.patch_here(to_fallback);
            self.decl_one_var(d);
            if let Some(Local::Mem(r2)) = self.locals.get(&d).copied() {
                self.emit(Op::Mov, 0, &[val, r2]);
            }
            self.patch_here(to_done);
            self.locals.insert(d, Local::Mem(val));
            return;
        }
        let mem_p = match self.locals.get(&d).copied() {
            Some(Local::Mem(p)) => Some(p),
            _ if self.needs_mem(d, ty) => {
                let mut is_const = const_object(self.b.ast(), q);
                if is_const && self.is_late_const(ty) {
                    is_const = false;
                    self.late_const.insert(d);
                }
                let p = self.reg();
                self.alloc_var(p, ty, d, is_const);
                self.locals.insert(d, Local::Mem(p));
                Some(p)
            }
            _ => None,
        };
        let to_fallback = self.jmp_if(ok, false);
        if let Some(p) = mem_p {
            self.emit_at(Op::InitStore, 0, &[p, val, ty.0], init);
            self.end_local_init(d, p, ty);
        }
        let to_done = self.jmp();
        self.patch_here(to_fallback);
        self.decl_one_var(d);
        if mem_p.is_none() {
            if let Some(Local::Reg(r2)) = self.locals.get(&d).copied() {
                self.emit(Op::Mov, 0, &[val, r2]);
            }
            self.locals.insert(d, Local::Reg(val));
        }
        self.patch_here(to_done);
    }

    fn decl_one_var(&mut self, d: DeclId) {
        let ast = self.b.ast();
        let n = *ast.decls.get(d);
        if n.kind() != DeclKind::Var {
            return;
        }
        let Some(v) = ast.decls.var(d).copied() else { return };
        if !is_local_var(ast, d) {
            // clang `EvaluateStmt`: a static or thread-local variable not
            // usable in constant expressions; a `const` integral or
            // enumeration one is taken as usable (its initializer is
            // checked where it is read). WP-1123.
            let tls = v.spec.tls() != kiln_ast::decl::TlsKind::None;
            let usable = v.spec.is_constexpr()
                || n.ty().is_some_and(|q| {
                    let quals = ast.types.effective_quals(q);
                    quals.is_const()
                        && !quals.is_volatile()
                        && (ast.types.is_integral(q)
                            || matches!(ast.types.canonical_view(q), TypeView::Enum(_)))
                });
            // A block-scope `extern` declaration defines nothing
            // (CWG2552, [dcl.constexpr]/3; WP-1468).
            let decl_only = v.spec.storage() == VarStorage::Extern;
            if (tls || v.spec.storage() == VarStorage::Static) && !usable && !decl_only {
                let what = if tls { "thread_local" } else { "static" };
                self.trap_loc(
                    n.loc(),
                    format!("control flows through the definition of a {what} variable"),
                );
            }
            return;
        }
        if n.has(kiln_ast::decl::DeclFlags::INVALID) {
            // A variable whose declaration sema already diagnosed (no
            // viable constructor, say): the evaluation fails with no note,
            // as clang's on the erroneous declaration.
            self.trap_loc(n.loc(), String::new());
            return;
        }
        if is_reference_var(ast, d) {
            let r = self.reg();
            if let Some(init) = v.init {
                let m = self.next;
                let ext = self.begin_extended(init);
                self.bind_ref(init, r);
                self.ref_chk(r, n.ty().unwrap_or(QualType::INT), init);
                self.end_extended(&ext);
                self.next = m;
            }
            if let Some(&slot) = self.refl_refs.get(&d) {
                // The object `open_scope` made for it (ended with its
                // block), or one made here (a condition variable).
                let ty = self.ty(n.ty().unwrap_or(QualType::INT));
                let p = if slot == u32::MAX {
                    let p = self.reg();
                    self.alloc_var(p, ty, d, false);
                    p
                } else {
                    slot
                };
                self.emit(Op::InitStore, 0, &[p, r, ty.0]);
            }
            self.locals.insert(d, Local::Mem(r));
            return;
        }
        let q = n.ty().unwrap_or(QualType::INT);
        if let Some(init) = v.init
            && self.cur_fn.is_some()
            && !self.literal_check_relaxed()
            && !is_literal_type(ast, q)
        {
            // clang `CheckLiteralType` (from `EvaluateInPlace`): a local
            // variable of non-literal type, named with its initializer's
            // whole (array) type. clang 22 drops the check from C++23 on
            // (P2448R2: [basic.types.general]/10 no longer constrains
            // constant evaluation): its constructor or destructor decides.
            let t = Oven::type_name(ast, ast.exprs.get(init).ty().without_quals());
            self.trap(
                init,
                &format!("non-literal type '{t}' cannot be used in a constant expression"),
            );
        }
        let ty = self.ty(q);
        let local = self.locals.get(&d).copied();
        match local {
            Some(Local::Mem(p)) => {
                let m = self.next;
                let ext = v.init.map(|i| self.begin_extended(i)).unwrap_or_default();
                if let Some(init) = v.init {
                    self.init(init, p, ty);
                }
                self.end_extended(&ext);
                self.end_local_init(d, p, ty);
                self.next = m;
            }
            _ => {
                if self.needs_mem(d, ty) {
                    // Not hoisted (a condition variable of a loop iteration).
                    let mut is_const = const_object(self.b.ast(), q);
                    if is_const && self.is_late_const(ty) {
                        is_const = false;
                        self.late_const.insert(d);
                    }
                    let p = self.reg();
                    self.alloc_var(p, ty, d, is_const);
                    self.locals.insert(d, Local::Mem(p));
                    let m = self.next;
                    let ext = v.init.map(|i| self.begin_extended(i)).unwrap_or_default();
                    if let Some(init) = v.init {
                        self.init(init, p, ty);
                    }
                    self.end_extended(&ext);
                    self.end_local_init(d, p, ty);
                    self.next = m;
                } else {
                    let r = self.reg();
                    if let Some(init) = v.init {
                        let m = self.next;
                        // A scalar's initializer extends temporaries only
                        // in an enumerating expansion statement's element
                        // ([class.temporary]/8, CWG3043).
                        let ext = self.begin_extended(init);
                        self.rv_into(init, r);
                        self.end_extended(&ext);
                        self.next = m;
                    }
                    self.locals.insert(d, Local::Reg(r));
                }
            }
        }
    }

    /// How constexpr local `d` is materialized from the value sema
    /// recorded for it (spec/oven.md "Constexpr locals", WP-1673), or
    /// `None` for one compiled from its initializer as before: no recorded
    /// value (a dependent initializer, a failed check, an image without
    /// it), a reference, a structured binding's variable, an invalid or
    /// non-literal declaration, and the values whose copy is not
    /// certainly the object the initializer would make: a vector, complex
    /// or wide integer, a member pointer, a class with a `mutable` member
    /// or a virtual table pointer, and a pointer to a temporary or a
    /// label.
    fn recorded_local(&mut self, d: DeclId) -> Option<Recorded> {
        let ast = self.b.ast();
        let n = *ast.decls.get(d);
        if n.has(kiln_ast::decl::DeclFlags::INVALID)
            || ast.decls.is_decomposition(d)
            || ast.decls.is_holding_var(d)
            || is_reference_var(ast, d)
        {
            return None;
        }
        let v = ast.decls.var(d)?;
        v.init?;
        let kiln_ast::decl::VarEvalState::Value(cv) = ast.var_eval_state(d)? else { return None };
        let q = n.ty()?;
        if !is_literal_type(ast, q) {
            return None;
        }
        let ty = self.ty(q);
        let ast = self.b.ast();
        // A pointer to an automatic object (the local itself, which sema
        // evaluated as an object of its own) is not one the copy can
        // reproduce: each call has its own.
        let plain_ptr = |c: kiln_ast::ConstValueId| match ast.consts.scalar(c) {
            Some(Scalar::Pointer { base: PtrBase::Decl(x), .. }) => !is_local_var(ast, x),
            Some(Scalar::Pointer { base, .. }) => !matches!(
                base,
                PtrBase::Temporary(_) | PtrBase::Label { .. } | PtrBase::LabelDiff { .. }
            ),
            _ => true,
        };
        if let Some(s) = ast.consts.scalar(cv) {
            if self.o.types.is_aggregate(ty)
                || self.o.types.wide(ty).is_some()
                || self.lanes(ty).is_some()
                || self.cx_elem(ty).is_some()
            {
                return None;
            }
            return match s {
                Scalar::Pointer { .. } if plain_ptr(cv) => Some(Recorded::Ptr(cv)),
                Scalar::Pointer { .. } => None,
                s => scalar_bits(&s).map(Recorded::Bits),
            };
        }
        let img = ast.consts.aggregate(cv)?;
        let info = self.o.types.info(ty);
        let shape = matches!(info.kind, TyKind::Record { .. } | TyKind::Array { .. });
        (shape
            && !info.has_mutable
            && !info.has_vptr
            && img.relocs.iter().all(|r| plain_ptr(r.value)))
        .then_some(Recorded::Obj(cv))
    }

    /// Defines constexpr local `d` from its recorded value `how`: the
    /// object is allocated (or the register taken) as for an initializer,
    /// and filled from the value; no part of the initializer runs, so no
    /// nested evaluation is opened. False, with nothing emitted, for an
    /// object value of a variable kept in a register.
    fn decl_materialized(&mut self, d: DeclId, how: Recorded) -> bool {
        let ast = self.b.ast();
        let n = *ast.decls.get(d);
        let Some(init) = ast.decls.var(d).and_then(|v| v.init) else { return false };
        let rej = ast.var_value_rejected(d);
        let q = n.ty().unwrap_or(QualType::INT);
        let ty = self.ty(q);
        let p = match self.locals.get(&d).copied() {
            Some(Local::Mem(p)) => p,
            _ if self.needs_mem(d, ty) => {
                // Not hoisted (a condition variable of a loop iteration).
                let mut is_const = const_object(self.b.ast(), q);
                if is_const && self.is_late_const(ty) {
                    is_const = false;
                    self.late_const.insert(d);
                }
                let p = self.reg();
                self.alloc_var(p, ty, d, is_const);
                self.locals.insert(d, Local::Mem(p));
                p
            }
            _ => {
                let r = self.reg();
                match how {
                    Recorded::Bits(v) => self.konst(r, v),
                    Recorded::Ptr(cv) => self.thaw_ptr_into(init, cv, r, ty),
                    Recorded::Obj(_) => return false,
                }
                self.emit_note_rejected(rej);
                self.locals.insert(d, Local::Reg(r));
                return true;
            }
        };
        let m = self.next;
        match how {
            Recorded::Obj(cv) => self.thaw_obj_init(init, cv, p, ty),
            Recorded::Bits(v) => {
                let r = self.reg();
                self.konst(r, v);
                self.emit_at(Op::InitStore, 0, &[p, r, ty.0], init);
            }
            Recorded::Ptr(cv) => {
                let r = self.reg();
                self.thaw_ptr_into(init, cv, r, ty);
                self.emit_at(Op::InitStore, 0, &[p, r, ty.0], init);
            }
        }
        self.emit_note_rejected(rej);
        self.end_local_init(d, p, ty);
        self.next = m;
        true
    }

    /// Emits `bi::NOTE_REJECTED` when `bits != 0` (compat-19 pre-evaluated
    /// constants or dialect acceptances; WP-3772). No-op when `bits == 0`.
    #[inline]
    pub(super) fn emit_note_rejected(&mut self, bits: u8) {
        if bits != 0 {
            self.emit_note_rejected_cold(bits);
        }
    }

    #[cold]
    #[inline(never)]
    fn emit_note_rejected_cold(&mut self, bits: u8) {
        let r = self.reg();
        self.emit(Op::Builtin, crate::kbc::bi::NOTE_REJECTED, &[r, r, r, r, u32::from(bits), 0]);
    }

    /// `dst` = the pointer stored as constant `cv`, of pointer type `ty`,
    /// thawed (`bi::THAW_PTR`).
    fn thaw_ptr_into(&mut self, e: ExprId, cv: kiln_ast::ConstValueId, dst: u32, ty: OTy) {
        let raw = kiln_ast::RawId::raw(cv);
        let loc = self.begin(e);
        self.emit_site(
            Op::Builtin,
            crate::kbc::bi::THAW_PTR,
            &[dst, dst, dst, dst, raw, ty.0],
            e,
            loc,
        );
    }
}

/// How a constexpr local is materialized from its recorded value
/// ([`Compiler::recorded_local`]).
#[derive(Clone, Copy)]
enum Recorded {
    /// A scalar with these bits.
    Bits(u128),
    /// A pointer, thawed (`bi::THAW_PTR`).
    Ptr(kiln_ast::ConstValueId),
    /// A class or array object, copied from its thawed static object.
    Obj(kiln_ast::ConstValueId),
}

/// Whether a non-`constexpr` variable of type `q` is potentially usable in
/// constant expressions (`[expr.const]/4`): a reference, or a `const`
/// non-volatile integral or enumeration type.
fn is_const_usable_type(ast: &kiln_ast::Ast, q: QualType) -> bool {
    if ast.types.is_reference(q) {
        return true;
    }
    let quals = ast.types.effective_quals(q);
    quals.is_const()
        && !quals.is_volatile()
        && (ast.types.is_integral(q) || matches!(ast.types.canonical_view(q), TypeView::Enum(_)))
}

/// Whether evaluating expression `root` can observe `RunState::const_context`
/// (a call, constructor, default argument/initializer, statement expression,
/// lambda, or dynamic-FP-environment operation). Plain initializers like
/// `const int n = x + 1;` return false and pay nothing.
fn may_observe_const_context(ast: &kiln_ast::Ast, root: ExprId) -> bool {
    let mut stack = vec![root];
    let mut budget = 256u32;
    while let Some(e) = stack.pop() {
        if budget == 0 {
            return true;
        }
        budget -= 1;
        if ast.exprs.fp_env(e) {
            return true;
        }
        match ast.exprs.get(e).kind() {
            ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::UserDefinedLiteral
            | ExprKind::CXXConstructExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXNewExpr
            | ExprKind::CXXDeleteExpr
            | ExprKind::CXXDefaultArgExpr
            | ExprKind::CXXDefaultInitExpr
            | ExprKind::StmtExpr
            | ExprKind::LambdaExpr => return true,
            ExprKind::UnaryExprOrTypeTraitExpr
            | ExprKind::CXXNoexceptExpr
            | ExprKind::RequiresExpr
            | ExprKind::TypeTraitExpr
            | ExprKind::ArrayTypeTraitExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::ConstantExpr => continue,
            _ => {}
        }
        stack.extend(ast.exprs.children(e, &ast.lists));
    }
    false
}

// ---- expressions ---------------------------------------------------------

/// `(width, signed)` of an integral or bool type.
fn int_of(k: TyKind) -> Option<(u32, bool)> {
    match k {
        TyKind::Bool => Some((1, false)),
        TyKind::Int { width, signed } => Some((u32::from(width), signed)),
        _ => None,
    }
}

/// The range of values ([dcl.enum]/8) of an enumeration type without a
/// fixed underlying type, as clang's `EnumDecl::getValueRange` computes it
/// from the enumerators' significant bits; `None` for other types (and
/// ranges beyond 64 bits).
pub(crate) fn enum_range(ast: &kiln_ast::Ast, q: QualType) -> Option<(i64, i64)> {
    let TypeView::Enum(d) = ast.types.canonical_view(q) else { return None };
    let d = ast.definition(d).unwrap_or(d);
    let data = ast.decls.enumeration(d)?;
    if data.flags & kiln_ast::decl::EnumData::FIXED != 0 {
        return None;
    }
    let (mut pos, mut neg) = (0u32, 0u32);
    for m in ast.members(d) {
        let Some(v) = ast.decls.enumerator(m).and_then(|x| x.value) else { continue };
        let Some(Scalar::Int { bits, signed, .. }) = ast.consts.scalar(v) else { continue };
        let w = bits.width();
        let v = crate::arith::canon(bits.to_u128()?, w, signed).cast_signed();
        if v >= 0 {
            pos = pos.max(128 - v.leading_zeros()).max(1);
        } else {
            neg = neg.max(129 - v.leading_ones());
        }
    }
    if neg == 0 {
        if pos >= 64 {
            return None;
        }
        Some((0, (1i64 << pos) - 1))
    } else {
        let n = (pos + 1).max(neg);
        if n > 64 {
            return None;
        }
        let m = 1i128 << (n - 1);
        Some((i64::try_from(-m).ok()?, i64::try_from(m - 1).ok()?))
    }
}

pub(crate) fn scalar_bits(s: &Scalar<'_>) -> Option<u128> {
    match s {
        Scalar::Int { bits, signed, .. } => {
            let w = bits.width();
            bits.to_u128().map(|v| crate::arith::canon(v, w, *signed))
        }
        Scalar::Bool { value, .. } => Some(u128::from(*value)),
        Scalar::Float { bits, .. } => Some(*bits),
        Scalar::Null { .. } => Some(0),
        Scalar::Reflection { id, alignment, .. } => {
            Some(u128::from(id.bits_with_alignment(*alignment)))
        }
        _ => None,
    }
}

fn int_op(op: BinaryOp) -> Option<Op> {
    Some(match op {
        BinaryOp::Mul | BinaryOp::MulAssign => Op::IMul,
        BinaryOp::Div | BinaryOp::DivAssign => Op::IDiv,
        BinaryOp::Rem | BinaryOp::RemAssign => Op::IRem,
        BinaryOp::Add | BinaryOp::AddAssign => Op::IAdd,
        BinaryOp::Sub | BinaryOp::SubAssign => Op::ISub,
        BinaryOp::Shl | BinaryOp::ShlAssign => Op::IShl,
        BinaryOp::Shr | BinaryOp::ShrAssign => Op::IShr,
        BinaryOp::And | BinaryOp::AndAssign => Op::IAnd,
        BinaryOp::Xor | BinaryOp::XorAssign => Op::IXor,
        BinaryOp::Or | BinaryOp::OrAssign => Op::IOr,
        _ => return None,
    })
}

fn float_op(op: Op) -> Option<Op> {
    Some(match op {
        Op::IAdd => Op::FAdd,
        Op::ISub => Op::FSub,
        Op::IMul => Op::FMul,
        Op::IDiv => Op::FDiv,
        _ => return None,
    })
}

fn cmp_of(op: BinaryOp) -> Option<u32> {
    Some(match op {
        BinaryOp::EQ => cmp::EQ,
        BinaryOp::NE => cmp::NE,
        BinaryOp::LT => cmp::LT,
        BinaryOp::LE => cmp::LE,
        BinaryOp::GT => cmp::GT,
        BinaryOp::GE => cmp::GE,
        _ => return None,
    })
}

impl Compiler<'_> {
    fn ast(&self) -> &kiln_ast::Ast {
        self.b.ast()
    }

    fn node(&self, e: ExprId) -> kiln_ast::expr::ExprNode {
        *self.b.ast().exprs.get(e)
    }

    fn kind(&self, t: OTy) -> TyKind {
        self.o.types.kind(t)
    }

    /// Evaluates scalar prvalue `e` into some register (possibly a local's
    /// own register: the caller must not write it).
    fn rv(&mut self, e: ExprId) -> u32 {
        if self.dependent_trap(e) {
            return self.reg();
        }
        let ast = self.ast();
        let e0 = skip_parens(ast, e);
        let n = *ast.exprs.get(e0);
        if n.kind() == ExprKind::ImplicitCastExpr
            && ast.exprs.cast_kind(e0) == CastKind::LValueToRValue
        {
            let op = skip_parens(ast, ast.exprs.operand(e0));
            if ast.exprs.get(op).kind() == ExprKind::DeclRefExpr
                && ast.exprs.get(op).ty().quals_bits() & 2 == 0
                && let Some(Local::Reg(r)) = self.locals.get(&ast.exprs.decl(op)).copied()
            {
                return r;
            }
        }
        if matches!(n.kind(), ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr)
            && !n.value_category().is_glvalue()
        {
            return self.call(e0, None);
        }
        if n.kind() == ExprKind::CXXMemberCallExpr && !n.value_category().is_glvalue() {
            return self.member_call(e0, None);
        }
        let r = self.reg();
        self.rv_into(e, r);
        r
    }

    /// Evaluates scalar prvalue `e` into a fresh register.
    fn rv_copy(&mut self, e: ExprId) -> u32 {
        let r = self.reg();
        self.rv_into(e, r);
        r
    }

    fn rv_into(&mut self, e: ExprId, dst: u32) {
        let m = self.next.max(dst + 1);
        self.next = m;
        self.rv_inner(e, dst);
        self.next = m;
    }

    fn rv_inner(&mut self, e: ExprId, dst: u32) {
        if self.variably_modified(e) || self.dependent_trap(e) {
            return;
        }
        if self.is_wide_expr(e) {
            // A wide `_BitInt` is memory-class: its register value is the
            // address of a temporary holding a copy (a lane of a vector of
            // wide lanes, a vector operand's splat).
            let ty = self.ety(e);
            let p = self.wide_place(e);
            let t = self.wide_lane_load(p, ty, e, self.begin(e));
            self.emit(Op::Mov, 0, &[dst, t]);
            return;
        }
        let n = self.node(e);
        let ty = self.ety(e);
        if self.o.types.has_opaque(ty) {
            return self.trap(e, "");
        }
        match n.kind() {
            ExprKind::IntegerLiteral => {
                let v = eval_int(self.ast(), e).unwrap_or(0);
                let (w, s) = int_of(self.kind(ty)).unwrap_or((64, true));
                self.konst(dst, crate::arith::canon(v, w, s));
            }
            ExprKind::CharacterLiteral => {
                let v = u128::from(self.ast().exprs.char_value(e));
                let (w, s) = int_of(self.kind(ty)).unwrap_or((32, false));
                self.konst(dst, crate::arith::canon(v, w, s));
            }
            ExprKind::CXXBoolLiteralExpr => {
                let v = self.ast().exprs.bool_value(e);
                self.konst(dst, u128::from(v));
            }
            ExprKind::CXXNoexceptExpr => {
                let v = self.ast().exprs.noexcept_value(e);
                self.konst(dst, u128::from(v));
            }
            // spec/sema-templates.md §8.3, §8.5: Sema checked satisfaction.
            ExprKind::ConceptSpecializationExpr | ExprKind::RequiresExpr => {
                let v = self.ast().exprs.satisfied(e).unwrap_or(false);
                self.konst(dst, u128::from(v));
            }
            // spec/sema-templates.md §9.1, §9.4: Sema evaluated the trait.
            ExprKind::TypeTraitExpr | ExprKind::ExpressionTraitExpr => {
                let v = self.ast().exprs.type_trait_int(e);
                self.konst(dst, u128::from(v));
            }
            // spec/reflection.md §2.1: the interned id's value.
            // A reflection of an automatic variable may escape the call
            // whose frame holds the variable, and `extract`/`constant_of`
            // of it then depend on whether that frame ran in this
            // evaluation (spec/oven.md "Reflected locals"): no call that
            // reaches it is memoized (`IsConstEval` aux 32). Only such a
            // reflect-expression pays; the memo of every other call is
            // unchanged (WP-1524 item 7).
            ExprKind::CXXReflectExpr => match self.ast().exprs.reflect_value(e) {
                Some(id) => {
                    let operand = self.ast().exprs.reflect_operand(e);
                    let alignment = match operand {
                        kiln_ast::reflect::Reflectee::Type(q) => self.reflection_type_alignment(q),
                        _ => 0,
                    };
                    self.konst(dst, u128::from(id.bits_with_alignment(alignment)));
                    let ast = self.ast();
                    if let kiln_ast::reflect::Reflectee::Decl(d) = operand
                        && (is_local_var(ast, d) || is_local_binding(ast, d))
                    {
                        self.emit(Op::IsConstEval, 32, &[dst]);
                    }
                }
                None => unreachable!(
                    "a reflect-expression holds its interned id: sema's `build_reflect_expr` replaces one whose interning failed by a recovery expression, and a value-dependent one is never compiled (`dependent_trap`)"
                ),
            },
            ExprKind::ArrayTypeTraitExpr => {
                let v = self.ast().exprs.array_trait(e).value;
                let (w, s) = int_of(self.kind(ty)).unwrap_or((64, false));
                self.konst(dst, crate::arith::canon(u128::from(v), w, s));
            }
            ExprKind::CXXNullPtrLiteralExpr
            | ExprKind::GNUNullExpr
            | ExprKind::ImplicitValueInitExpr => {
                self.konst(dst, 0);
            }
            ExprKind::AddrLabelExpr => {
                self.emit_at(Op::LabelAddr, 0, &[dst, e.index()], e);
            }
            ExprKind::FloatingLiteral => {
                let ast = self.ast();
                let v = ast
                    .exprs
                    .literal_const(e)
                    .and_then(|c| ast.consts.scalar(c))
                    .and_then(|s| scalar_bits(&s));
                self.konst(dst, v.unwrap_or(0));
            }
            ExprKind::ParenExpr => {
                let op = self.ast().exprs.operand(e);
                self.rv_inner(op, dst);
            }
            ExprKind::ExtVectorElementExpr => {
                // A prvalue (so prvalue-based) one-lane access.
                let r = self.ext_elt_regs(e).first().copied().unwrap_or(dst);
                self.emit(Op::Mov, 0, &[dst, r]);
            }
            ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr
                if self.ast().exprs.selected_operand(e).is_some() =>
            {
                let op = self.ast().exprs.selected_operand(e).expect("guarded");
                self.rv_inner(op, dst);
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let op = self.ast().exprs.rewritten_semantic(e);
                self.rv_inner(op, dst);
            }
            ExprKind::PseudoObjectExpr => {
                let r = self.bind_pseudo(e, Access::Read);
                self.rv_inner(r, dst);
                self.unbind_pseudo(e);
            }
            ExprKind::SubstNonTypeTemplateParmExpr => {
                let op = self.ast().exprs.subst_replacement(e);
                self.rv_inner(op, dst);
            }
            ExprKind::CompoundLiteralExpr => {
                let init = self.ast().exprs.compound_literal_init(e);
                self.rv_inner(init, dst);
            }
            ExprKind::StmtExpr => self.stmt_expr(e, Some(dst)),
            ExprKind::CXXDefaultArgExpr => match default_arg_of(self.ast(), e) {
                Some(d) => {
                    let saved = self.enter_default_arg(e);
                    self.rv_inner(d, dst);
                    self.srcloc = saved;
                }
                None => unreachable!(
                    "sema builds a CXXDefaultArgExpr only from its parameter's default argument (`AstBuilder::default_arg` callers read `ParamData::default_arg` first)"
                ),
            },
            ExprKind::SourceLocExpr => self.source_loc(e, dst),
            ExprKind::ConstantExpr => {
                let ast = self.ast();
                // A glvalue's value is the address it designates
                // (`Oven::evaluate`, WP-640), not a value of its type.
                let cv = self.stored_value(e).filter(|_| !n.value_category().is_glvalue());
                let scalar = cv.and_then(|c| ast.consts.scalar(c));
                let v = scalar.as_ref().and_then(scalar_bits);
                let ptr = matches!(scalar, Some(Scalar::Pointer { .. }));
                if let Some(v) = v {
                    self.konst(dst, v);
                    self.emit_note_rejected(self.ast().expr_eval_rejected(e));
                } else if let (true, Some(cv)) = (ptr, cv) {
                    // A pointer constant (a substituted template argument
                    // into a `define_static_array` object): thawed.
                    let ty = self.ety(e);
                    let raw = kiln_ast::RawId::raw(cv);
                    let loc = self.begin(e);
                    self.emit_site(
                        Op::Builtin,
                        crate::kbc::bi::THAW_PTR,
                        &[dst, dst, dst, dst, raw, ty.0],
                        e,
                        loc,
                    );
                    self.emit_note_rejected(self.ast().expr_eval_rejected(e));
                } else {
                    let op = ast.exprs.operand(e);
                    self.rv_inner(op, dst);
                }
            }
            ExprKind::DeclRefExpr => {
                let rej = self.o.eval_rejected_decl_ref(self.b.ast(), e);
                let ast = self.ast();
                let d = ast.exprs.decl(e);
                if let Some(v) = ast.decls.enumerator(d).and_then(|x| x.value) {
                    let bits = ast.consts.scalar(v).and_then(|s| scalar_bits(&s)).unwrap_or(0);
                    let (w, s) = int_of(self.kind(ty)).unwrap_or((64, true));
                    self.konst(dst, crate::arith::canon(bits, w, s));
                    self.emit_note_rejected(rej);
                } else if ast.decls.get(d).kind().is_function() {
                    let f = self.o.func_index(self.b.ast(), d);
                    self.konst(dst, u128::from(fn_ptr(f)));
                    self.emit_note_rejected(rej);
                } else {
                    unreachable!(
                        "a prvalue DeclRefExpr names an enumerator with its value or a function: a variable is an lvalue, a non-type template parameter is replaced by its argument, and a value-dependent enumerator is never compiled (`dependent_trap`)"
                    );
                }
            }
            // An enumerator named by a class member access (`r.E`,
            // `p->E`): the object expression is evaluated, as a glvalue
            // for `.` (nothing is read) and as a pointer for `->`, then
            // discarded ([expr.ref]/7.5; clang `VisitIgnoredBaseExpression`).
            ExprKind::MemberExpr
                if self.ast().decls.enumerator(self.ast().exprs.decl(e)).is_some() =>
            {
                let rej = self.o.eval_rejected_member(self.b.ast(), e);
                self.emit_note_rejected(rej);
                let ast = self.ast();
                let v = ast.decls.enumerator(ast.exprs.decl(e)).and_then(|x| x.value);
                let bits = v.and_then(|v| ast.consts.scalar(v)).and_then(|s| scalar_bits(&s));
                let base = ast.exprs.operand(e);
                let m = self.next;
                if self.node(e).has(kiln_ast::expr::ExprFlags::ARROW) {
                    self.rv(base);
                } else {
                    self.lv(base, Access::Addr);
                }
                self.next = m;
                let (w, s) = int_of(self.kind(ty)).unwrap_or((64, true));
                self.konst(dst, crate::arith::canon(bits.unwrap_or(0), w, s));
            }
            ExprKind::UnaryExprOrTypeTraitExpr => self.trait_expr(e, dst, ty),
            // An invalid class's layout is a placeholder: no note (clang).
            ExprKind::OffsetOfExpr if self.ast().exprs.offsetof_invalid_record(e) => {
                self.trap(e, "");
            }
            ExprKind::OffsetOfExpr if self.ast().exprs.offsetof_layout(e).is_some() => {
                self.offsetof_steps(e, dst, ty);
            }
            ExprKind::OffsetOfExpr => {
                let v = u128::from(self.ast().exprs.offsetof_value(e));
                let (w, s) = int_of(self.kind(ty)).unwrap_or((64, false));
                self.konst(dst, crate::arith::canon(v, w, s));
            }
            ExprKind::UnaryOperator => self.unary(e, dst, ty),
            ExprKind::BinaryOperator => self.binary(e, dst, ty),
            ExprKind::CompoundAssignOperator => {
                let place = self.compound_assign(e);
                self.load(place, ty, ak::READ, e, dst);
            }
            ExprKind::ConditionalOperator => {
                let fold = self.bcp_fold_enter(ExprId::new(n.a()));
                let c = self.rv(ExprId::new(n.a()));
                let [t, f] = self.ast().exprs.cond_arms(e);
                let j = self.jmp_if(c, false);
                let read = self.unsized_enter_arm(e, t);
                self.rv_into(t, dst);
                self.unsized_arm(read, t);
                let end = self.jmp();
                self.patch_here(j);
                let read = self.unsized_enter_arm(e, f);
                self.rv_into(f, dst);
                self.unsized_arm(read, f);
                self.patch_here(end);
                self.bcp_fold_exit(fold);
            }
            ExprKind::BinaryConditionalOperator => {
                let [common, cond, t, f] = self.bind_common(e, Access::Read);
                let c = self.rv(cond);
                let j = self.jmp_if(c, false);
                let read = self.unsized_enter_arm(e, t);
                self.rv_into(t, dst);
                self.unsized_arm(read, t);
                let end = self.jmp();
                self.patch_here(j);
                let read = self.unsized_enter_arm(e, f);
                self.rv_into(f, dst);
                self.unsized_arm(read, f);
                self.patch_here(end);
                self.opaque.remove(&common);
            }
            ExprKind::OpaqueValueExpr if !n.value_category().is_glvalue() => {
                match self.opaque_of(e) {
                    Some(Opaque::Rv(r)) => {
                        if r != dst {
                            self.emit(Op::Mov, 0, &[dst, r]);
                        }
                    }
                    Some(Opaque::Lv(p)) => self.load(p, ty, ak::READ, e, dst),
                    // An opaque value outside the expression that binds it
                    // (sema folds a subexpression of a `?:`): its source
                    // gives the value, and one without a source is not a
                    // constant expression (clang `VisitOpaqueValueExpr`).
                    None => match self.ast().exprs.opaque_source(e) {
                        Some(src) => self.rv_inner(src, dst),
                        None => self.throw_invalid(e),
                    },
                }
            }
            ExprKind::CXXScalarValueInitExpr => self.konst(dst, 0),
            ExprKind::CXXThrowExpr => self.throw_expr(e),
            ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr
                if !n.value_category().is_glvalue() =>
            {
                let r = self.call(e, None);
                if r != dst {
                    self.emit(Op::Mov, 0, &[dst, r]);
                }
            }
            ExprKind::InitListExpr => {
                let inits = self.ast().lists.get(self.ast().exprs.init_list_inits(e)).to_vec();
                match inits.first() {
                    Some(&x) => self.rv_inner(ExprId::new(x), dst),
                    None => self.konst(dst, 0),
                }
            }
            // Transient allocation (spec/oven.md "Transient allocation").
            ExprKind::CXXNewExpr => self.new_expr(e, dst),
            ExprKind::CXXDeleteExpr => self.delete_expr(e),
            ExprKind::CXXThisExpr => self.this_expr(e, dst),
            ExprKind::ExprWithCleanups => {
                let op = self.ast().exprs.operand(e);
                let open = self.open_ewc(e);
                self.rv_inner(op, dst);
                self.close_ewc(open);
            }
            ExprKind::CXXBindTemporaryExpr => {
                let op = self.ast().exprs.operand(e);
                self.rv_inner(op, dst);
            }
            ExprKind::CXXDefaultInitExpr => match self.default_init_of(e) {
                Some(x) => {
                    let saved = self.enter_default_arg(e);
                    self.rv_inner(x, dst);
                    self.srcloc = saved;
                }
                None => unreachable!(
                    "sema builds a CXXDefaultInitExpr only for a field with its default member initializer (`default_member_init` checks it first)"
                ),
            },
            ExprKind::ArrayInitIndexExpr => match self.array_index {
                Some(k) => {
                    self.emit(Op::Mov, 0, &[dst, k]);
                }
                // Outside its array initialization loop (sema folds a
                // subexpression): not a constant expression (clang
                // `VisitArrayInitIndexExpr`).
                None => self.throw_invalid(e),
            },
            ExprKind::CXXMemberCallExpr if !n.value_category().is_glvalue() => {
                let r = self.member_call(e, None);
                if r != dst {
                    self.emit(Op::Mov, 0, &[dst, r]);
                }
            }
            ExprKind::ImplicitCastExpr
            | ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::CXXDynamicCastExpr
            | ExprKind::BuiltinBitCastExpr => self.cast(e, dst, ty),
            _ if n.value_category().is_glvalue() => {
                // A glvalue used as a value (an lvalue-to-rvalue conversion
                // sema left implicit).
                let p = self.lv(e, Access::Read);
                self.load(p, ty, ak::READ, e, dst);
            }
            // A bound member function (`s.f`, `p->*pmf`, `p->~T`: a callee
            // only), an unresolved overload set, or a form clang's
            // evaluator has no visitor for (`VAArgExpr`, `AtomicExpr`, a
            // `ParenListExpr` kept for a dependent type's initializer, a
            // designated initializer update) has no value: clang's
            // `Evaluate` gives the generic note. So does a `co_await` or
            // `co_yield` ([expr.const]/5.23, WP-351).
            ExprKind::MemberExpr
            | ExprKind::CXXPseudoDestructorExpr
            | ExprKind::UnresolvedLookupExpr
            | ExprKind::UnresolvedMemberExpr
            | ExprKind::ParenListExpr
            | ExprKind::VAArgExpr
            | ExprKind::AtomicExpr
            | ExprKind::DesignatedInitUpdateExpr
            | ExprKind::NoInitExpr
            | ExprKind::CoawaitExpr
            | ExprKind::CoyieldExpr => self.throw_invalid(e),
            // An erroneous expression was diagnosed when it was built: the
            // evaluation fails without a note (clang fails silently on an
            // expression that `containsErrors()`).
            ExprKind::RecoveryExpr => self.trap(e, ""),
            ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr => {
                match self.ast().exprs.selected_operand(e) {
                    Some(x) => self.rv_inner(x, dst),
                    None => unreachable!(
                        "only a dependent `__builtin_choose_expr` or `_Generic` has no selected operand, and a value-dependent expression is never compiled (`dependent_trap`)"
                    ),
                }
            }
            k => unreachable!(
                "`rv_inner` evaluates a scalar prvalue, not a {k:?}: a glvalue takes the arm above, a call and an opaque value their own arms, a class, array or vector prvalue is initialized in memory (`init_inner`), no expression of kind UserDefinedLiteral or EmbedExpr is built (a call; the literals), and the pack, splice and other dependent forms are built value-dependent only (`AstBuilder::size_of_pack`, `fold_expr`, `splice_expr`, ...), never compiled (`dependent_trap`)"
            ),
        }
    }

    fn trait_expr(&mut self, e: ExprId, dst: u32, ty: OTy) {
        let ast = self.ast();
        let kind = ast.exprs.trait_kind(e);
        if let Some(v) = ast.exprs.fixed_alignof(e) {
            let (w, s) = int_of(self.kind(ty)).unwrap_or((64, false));
            self.konst(dst, crate::arith::canon(u128::from(v), w, s));
            return;
        }
        let q = if let Some(q) = ast.exprs.trait_type_arg(e) {
            q
        } else {
            let op = ExprId::new(ast.exprs.get(e).a());
            ast.exprs.get(op).ty()
        };
        // [expr.sizeof]/2, [expr.alignof]/3: of a reference type, the
        // referenced type's (keeping layout sugar on the referent).
        let q = ast.layout_ref_pointee(q).unwrap_or(q);
        // The size of a variable length array (GNU extension) is not a
        // constant: clang's generic note at the `sizeof`.
        if matches!(kind, TraitKind::SizeOf | TraitKind::DataSizeOf) && is_vla(ast, q) {
            return self.throw_invalid(e);
        }
        // `alignof e` naming a variable or data member is that
        // declaration's alignment (clang `GetAlignOfExpr`): an `alignas`
        // on it counts.
        if matches!(kind, TraitKind::AlignOf | TraitKind::PreferredAlignOf)
            && let Some(d) = alignof_operand_decl(self.ast(), e)
        {
            let v = self.b.alignof_decl(d);
            if v != 0 {
                let (w, s) = int_of(self.kind(ty)).unwrap_or((64, false));
                self.konst(dst, crate::arith::canon(u128::from(v), w, s));
                return;
            }
        }
        let t = self.ty(q);
        if self.o.types.has_missing_layout(self.b.ast(), t) {
            return self.trap(e, "");
        }
        let v = match kind {
            TraitKind::SizeOf => self.o.types.sizeof_value(t),
            // clang's `getTypeInfoDataSizeInChars`: a class's `dsize` (its
            // size without the tail padding a derived class may reuse),
            // any other type's size.
            TraitKind::DataSizeOf => {
                let ast = self.b.ast();
                match ast.types.as_record(q).and_then(|r| ast.definition(r)) {
                    Some(def) => match self.b.ensure_layout(def) {
                        Some(l) => l.data_size,
                        None => self.o.types.size(t),
                    },
                    None => self.o.types.size(t),
                }
            }
            TraitKind::AlignOf | TraitKind::PreferredAlignOf => {
                u64::from(self.typedef_align(q).unwrap_or_else(|| self.o.types.info(t).align))
            }
            TraitKind::VecStep => {
                unreachable!("`vec_step` is OpenCL's: the parser builds no VecStep trait")
            }
        };
        let (w, s) = int_of(self.kind(ty)).unwrap_or((64, false));
        self.konst(dst, crate::arith::canon(u128::from(v), w, s));
    }

    /// The alignment in bytes of `q` when a typedef in its sugar carries
    /// `__attribute__((aligned))` (clang `getTypeInfo` of a `TypedefType`
    /// honours the typedef's own alignment; the Oven's type model is
    /// canonical and drops it), via `kiln_abi`; `None` when no typedef in
    /// the sugar chain has attributes. libc++'s `atomic_ref` names its
    /// object through `typedef _Tp _Aligned_Tp
    /// __attribute__((aligned(required_alignment)))`.
    pub(super) fn typedef_align(&mut self, q: QualType) -> Option<u32> {
        if !crate::leaf::typedef_attributed(self.ast(), q) {
            return None;
        }
        let (size, align) = self.b.opaque_size_align(q);
        // An array of unknown or variable bound has an alignment and no
        // size.
        let unbounded = matches!(self.ast().types.canonical_view(q), TypeView::IncompleteArray(_))
            || is_vla(self.ast(), q);
        (size != 0 || unbounded).then_some(align)
    }

    /// Encodes any non-default typedef/`TypeAttrKind::Aligned` alignments
    /// carried by `q` and its pointees/referents (up to
    /// [`kiln_ast::reflect::ReflAlign::MAX_LEVELS`] indirections deep).
    fn reflection_type_alignment(&mut self, q: QualType) -> u32 {
        use kiln_ast::reflect::ReflAlign;
        use kiln_ast::types::TypeView;
        if !self.ast().layout_attributed_anywhere(q) {
            return 0;
        }
        let mut lanes = [0u32; ReflAlign::MAX_LEVELS];
        let mut cur = q;
        for slot in &mut lanes {
            if self.ast().layout_ref_pointee(cur).is_none()
                && self.ast().layout_attributed_typedef(cur)
            {
                let mut target = cur;
                if let TypeView::QualifiedArray { base, .. } = self.ast().types.view(target.ty()) {
                    target = QualType::unqual(base);
                }
                if let TypeView::IncompleteArray(elem) = self.ast().types.view(target.ty()) {
                    target = elem;
                }
                if let Some(a) = self.typedef_align(target) {
                    let canonical = self.ast().types.canonical(target);
                    if self.b.opaque_size_align(canonical).1 != a {
                        *slot = a;
                    }
                }
            }
            let Some(next) = self.ast().layout_pointee(cur) else {
                break;
            };
            cur = next;
        }
        ReflAlign::encode_levels(&lanes)
    }

    fn unary(&mut self, e: ExprId, dst: u32, ty: OTy) {
        let op = self.ast().exprs.unary_op(e);
        let x = self.ast().exprs.operand(e);
        match op {
            UnaryOp::Plus | UnaryOp::Extension => self.rv_inner(x, dst),
            UnaryOp::Minus => {
                let r = self.rv(x);
                match self.kind(ty) {
                    TyKind::Float(k) => {
                        self.emit(Op::FNeg, float_code(k), &[dst, r]);
                    }
                    k => {
                        let (w, s) = int_of(k).unwrap_or((32, true));
                        self.emit_at(Op::INeg, int_aux(w as u8, s), &[dst, r], e);
                    }
                }
            }
            UnaryOp::Not => {
                let r = self.rv(x);
                let (w, s) = int_of(self.kind(ty)).unwrap_or((32, true));
                self.emit(Op::INot, int_aux(w as u8, s), &[dst, r]);
            }
            UnaryOp::LNot => {
                let r = self.rv(x);
                self.emit(Op::LNot, 0, &[dst, r]);
            }
            UnaryOp::Real | UnaryOp::Imag => self.real_imag(e, dst),
            UnaryOp::AddrOf => {
                if matches!(self.kind(ty), TyKind::MemPtr { .. }) {
                    self.mp_const(e, x, dst);
                    return;
                }
                let x0 = skip_parens(self.ast(), x);
                let xn = self.node(x0);
                let xty = self.ety(x0);
                if self.kind(xty) == TyKind::Func {
                    let r = self.fn_lv(x0);
                    self.emit(Op::Mov, 0, &[dst, r]);
                    return;
                }
                let _ = xn;
                let p = self.lv_mem(x, Access::Addr);
                if p != dst {
                    self.emit(Op::Mov, 0, &[dst, p]);
                }
            }
            UnaryOp::Deref => {
                // The read itself reports a null pointer (as "dereferencing"
                // at clang 22: `notes.rs`), so no separate check.
                let p = Place::Mem(self.rv(x));
                self.load(p, ty, ak::READ, e, dst);
            }
            UnaryOp::PostInc | UnaryOp::PostDec | UnaryOp::PreInc | UnaryOp::PreDec => {
                let place = self.lv_rmw(x, e);
                let xty = self.ety(x);
                self.inc_dec(place, xty, op, Some(dst), e);
            }
            UnaryOp::Coawait => unreachable!(
                "sema builds a `co_await` as a CoawaitExpr, never a built-in unary operator (`Sema::build_unary`)"
            ),
        }
    }

    /// Increment/decrement of `place`; `out` receives the old value for a
    /// postfix operator, the new one for a prefix one.
    fn inc_dec(&mut self, place: Place, ty: OTy, op: UnaryOp, out: Option<u32>, e: ExprId) {
        // `++p` as a statement is not reached through `rv_inner`.
        if self.variably_modified(e) {
            return;
        }
        if self.o.types.wide(ty).is_some() {
            // A wide value is never read through `out` (the postfix form
            // is `wide_init`'s).
            return self.wide_inc_dec(place, ty, op, e);
        }
        if let Some(elem) = self.cx_elem(ty) {
            // clang `IncDecSubobjectHandler`: the real part only.
            // A complex value is never read through `out` (the postfix
            // form is a `cx_op`), so it is left unwritten.
            let _ = (self.cx_inc_dec(place, elem, op, e), out);
            return;
        }
        let inc = matches!(op, UnaryOp::PostInc | UnaryOp::PreInc);
        let akind = if inc { ak::INCREMENT } else { ak::DECREMENT };
        let x = self.ast().exprs.operand(e);
        self.volatile_glvalue(x, akind, e);
        let old = self.reg();
        self.load(place, ty, akind, e, old);
        let new = self.reg();
        match self.kind(ty) {
            TyKind::Float(k) => {
                let one = self.reg();
                let bits = crate::arith::int_to_float(k, 1, true);
                self.konst(one, bits);
                let rc = round_code(self.ast().exprs.fp_round(e));
                let env = u32::from(self.ast().exprs.fp_env(e));
                self.emit_at(
                    if inc { Op::FAdd } else { Op::FSub },
                    float_code(k) | rc << 4 | env << 7,
                    &[new, old, one],
                    e,
                );
            }
            TyKind::Ptr(pointee) => {
                let one = self.reg();
                self.konst(one, 1);
                let aux = int_aux(64, true) | u32::from(!inc) << 9;
                self.emit_ptr_add(aux, &[new, old, one, pointee.0], e);
            }
            k => {
                let (w, s) = int_of(k).unwrap_or((32, true));
                let one = self.reg();
                self.konst(one, 1);
                if k == TyKind::Bool {
                    // C++17 removed `++` on bool; `--` never existed. Sema
                    // rejects both; treat as `= true` for robustness.
                    self.konst(new, 1);
                } else if s && w < 32 {
                    // [expr.pre.incr]/1: `x += 1`, computed in the
                    // promoted `int` (which cannot overflow from a
                    // narrower type) and converted back modulo 2^w
                    // ([conv.integral]/3); clang's `canOverflow()` is
                    // false here. Unsigned narrow types wrap already.
                    let wide = self.reg();
                    self.emit_at(
                        if inc { Op::IAdd } else { Op::ISub },
                        int_aux(32, true),
                        &[wide, old, one],
                        e,
                    );
                    let aux = 32 | 1 << 8 | w << 9 | 1 << 17;
                    self.emit(Op::ICast, aux, &[new, wide]);
                } else {
                    self.emit_at(
                        if inc { Op::IAdd } else { Op::ISub },
                        int_aux(w as u8, s),
                        &[new, old, one],
                        e,
                    );
                }
            }
        }
        self.store(place, new, ty, akind, e);
        if let Some(out) = out {
            let postfix = matches!(op, UnaryOp::PostInc | UnaryOp::PostDec);
            let src = if postfix { old } else { new };
            if let Place::Bits { .. } | Place::Lane { .. } | Place::Cond { .. } = place
                && !postfix
            {
                // The value of the bit-field after the store.
                self.load(place, ty, ak::READ, e, out);
                return;
            }
            self.emit(Op::Mov, 0, &[out, src]);
        }
    }

    fn binary(&mut self, e: ExprId, dst: u32, ty: OTy) {
        if self.addr_int_ops.remove(&e) {
            return self.addr_int_op(e, dst, ty);
        }
        let op = self.ast().exprs.binary_op(e);
        let [a, b] = self.ast().exprs.operands(e);
        match op {
            BinaryOp::Comma => {
                // R-WALK (sema-templates.md Q16): a comma fold is a spine
                // of any depth; every operand but the last is a discarded
                // value, in order.
                let ast = self.ast();
                let mut rest = vec![a];
                let mut last = b;
                let mut c = skip_parens(ast, b);
                while is_binary(ast, c, BinaryOp::Comma) {
                    let [x, y] = ast.exprs.operands(c);
                    rest.push(x);
                    last = y;
                    c = skip_parens(ast, y);
                }
                self.effects(&rest);
                self.rv_inner(last, dst);
            }
            BinaryOp::LAnd | BinaryOp::LOr => self.logical(e, dst),
            BinaryOp::Assign => {
                let place = self.assign(e);
                self.load(place, ty, ak::READ, e, dst);
            }
            _ if op.is_compound_assignment() => {
                let place = self.compound_assign(e);
                self.load(place, ty, ak::READ, e, dst);
            }
            _ => self.arith_spine(e, dst, ty),
        }
    }

    /// `&&` / `||` chain `e` into `dst`, iterating along both spines
    /// (R-WALK): a left-deep chain `((a && b) || c)` evaluates its
    /// leftmost operand and then each right operand behind a
    /// short-circuit jump; a right-deep tail `a && (b && c)` jumps
    /// straight to the end.
    fn logical(&mut self, e: ExprId, dst: u32) {
        let ast = self.ast();
        let mut left = vec![e];
        let mut cur = skip_parens(ast, ast.exprs.operands(e)[0]);
        while is_logical(ast, cur) {
            left.push(cur);
            cur = skip_parens(ast, ast.exprs.operands(cur)[0]);
        }
        self.rv_into(cur, dst);
        // Bottom-up along the left spine; the top node's right operand
        // opens the right spine.
        for &n in left[1..].iter().rev() {
            let ast = self.ast();
            let lor = ast.exprs.binary_op(n) == BinaryOp::LOr;
            let rhs = ast.exprs.operands(n)[1];
            let j = self.jmp_if(dst, lor);
            self.rv_into(rhs, dst);
            self.patch_here(j);
        }
        let mut ends = Vec::new();
        let mut n = e;
        loop {
            let ast = self.ast();
            let lor = ast.exprs.binary_op(n) == BinaryOp::LOr;
            let rhs = skip_parens(ast, ast.exprs.operands(n)[1]);
            ends.push(self.jmp_if(dst, lor));
            let ast = self.ast();
            if !is_logical(ast, rhs) {
                self.rv_into(rhs, dst);
                break;
            }
            // `rhs` is itself a chain: its left spine, then its tail.
            let mut l = vec![rhs];
            let mut c = skip_parens(ast, ast.exprs.operands(rhs)[0]);
            while is_logical(ast, c) {
                l.push(c);
                c = skip_parens(ast, ast.exprs.operands(c)[0]);
            }
            self.rv_into(c, dst);
            for &m in l[1..].iter().rev() {
                let ast = self.ast();
                let lor = ast.exprs.binary_op(m) == BinaryOp::LOr;
                let r = ast.exprs.operands(m)[1];
                let j = self.jmp_if(dst, lor);
                self.rv_into(r, dst);
                self.patch_here(j);
            }
            n = rhs;
        }
        for j in ends {
            self.patch_here(j);
        }
    }

    /// The discarded-value expressions `xs`, in order.
    fn effects(&mut self, xs: &[ExprId]) {
        for &x in xs {
            self.effect(x);
        }
    }

    /// A non-logical, non-assigning builtin binary operator `e` into
    /// `dst`, iterating along a left-deep (`((a + b) + c) + d`) or a
    /// right-deep (`a + (b + (c + d))`) spine of such operators (R-WALK,
    /// sema-templates.md Q16: fold expressions over 65,536 elements).
    fn arith_spine(&mut self, e: ExprId, dst: u32, ty: OTy) {
        if self.cx_operands(e) {
            return self.cx_compare(e, dst);
        }
        if self.wide_operands(e) {
            return self.wide_binary(e, dst);
        }
        let ast = self.ast();
        let [a, b] = ast.exprs.operands(e);
        let (la, rb) = (skip_parens(ast, a), skip_parens(ast, b));
        if is_plain_binary(ast, la) {
            // Left spine, bottom-up, results ping-ponging between two
            // registers.
            let mut spine = vec![la];
            let mut c = skip_parens(ast, ast.exprs.operands(la)[0]);
            while is_plain_binary(ast, c) {
                spine.push(c);
                c = skip_parens(ast, ast.exprs.operands(c)[0]);
            }
            let m = self.next.max(dst + 1);
            self.next = m;
            let regs = [self.reg(), self.reg()];
            let base = self.next;
            let mut prev = None;
            for (i, &n) in spine.iter().rev().enumerate() {
                let r = regs[i & 1];
                let nty = self.ety(n);
                self.next = base;
                self.binary_node(n, r, nty, prev, None);
                prev = Some(r);
            }
            self.next = base;
            self.binary_node(e, dst, ty, prev, None);
            self.next = m;
            return;
        }
        if is_plain_binary(ast, rb) {
            // Right spine: every left operand first, in order, then the
            // innermost node and the rest bottom-up.
            let mut spine = vec![e];
            let mut c = rb;
            while is_plain_binary(self.ast(), c) {
                spine.push(c);
                c = skip_parens(self.ast(), self.ast().exprs.operands(c)[1]);
            }
            let m = self.next.max(dst + 1);
            self.next = m;
            let lefts: Vec<u32> = spine
                .iter()
                .map(|&n| {
                    let x = self.ast().exprs.operands(n)[0];
                    self.rv_copy(x)
                })
                .collect();
            let regs = [self.reg(), self.reg()];
            let base = self.next;
            let mut prev = None;
            for (i, (&n, &l)) in spine.iter().zip(&lefts).enumerate().rev() {
                let (r, nty) = if i == 0 { (dst, ty) } else { (regs[i & 1], self.ety(n)) };
                self.next = base;
                self.binary_node(n, r, nty, Some(l), prev);
                prev = Some(r);
            }
            self.next = m;
            return;
        }
        self.binary_node(e, dst, ty, None, None);
    }

    /// Operand `x`, or the register `given` already holding its value
    /// (`copy`: into a fresh register, not a local's own).
    fn opnd(&mut self, x: ExprId, given: Option<u32>, copy: bool) -> u32 {
        match given {
            Some(r) => r,
            None if copy => self.rv_copy(x),
            None => self.rv(x),
        }
    }

    /// The builtin comparison `c` of `ra` and `rb`, operands of kinds
    /// `kinds` (after the usual conversions), into `dst`.
    fn compare(&mut self, e: ExprId, kinds: (TyKind, TyKind), c: u32, dst: u32, ra: u32, rb: u32) {
        match kinds {
            (TyKind::Float(k), _) => {
                let exprs = &self.ast().exprs;
                let constrained = u32::from(exprs.fp_env(e) || exprs.fp_round(e).is_some());
                self.emit_at(
                    Op::FCmp,
                    float_code(k) | c << 4 | constrained << 8,
                    &[dst, ra, rb],
                    e,
                );
            }
            (TyKind::Ptr(p), _) | (_, TyKind::Ptr(p)) => {
                self.emit_at(Op::PtrCmp, c, &[dst, ra, rb, p.0], e);
            }
            (TyKind::NullPtr, _) => {
                self.konst(dst, u128::from(matches!(c, cmp::EQ | cmp::LE | cmp::GE)));
            }
            // Interned member pointers: equal values share an index.
            (TyKind::MemPtr { func, .. }, _) | (_, TyKind::MemPtr { func, .. }) => {
                if func {
                    self.emit_at(Op::MpCmp, 0, &[ra, rb], e);
                }
                self.emit(Op::ICmp, int_aux(64, false) | c << 9, &[dst, ra, rb]);
            }
            (TyKind::Reflection, _) | (_, TyKind::Reflection) => {
                // Only the lower word identifies the reflected entity ([expr.eq]/6).
                let a = self.reg();
                let b = self.reg();
                self.emit(Op::ICast, 32 << 9, &[a, ra]);
                self.emit(Op::ICast, 32 << 9, &[b, rb]);
                self.emit(Op::ICmp, int_aux(32, false) | c << 9, &[dst, a, b]);
            }
            (k, _) => {
                let (w, s) = int_of(k).unwrap_or((32, true));
                self.emit(Op::ICmp, int_aux(w as u8, s) | c << 9, &[dst, ra, rb]);
            }
        }
    }

    /// The builtin three-way comparison `e` ([expr.spaceship]/4-8) into
    /// the comparison-category object at `p`: its single member holds
    /// the integer of the selected value (clang's `VisitBinCmp`: for
    /// `partial_ordering`, `==` then `<` then `>` else unordered).
    fn three_way(&mut self, e: ExprId, p: u32, ty: OTy) {
        // Sema types a built-in `<=>` only with a category class it
        // validated and recorded (`cmp_category_type`: one integral data
        // member); an invalid category makes the comparison an error.
        const CATEGORY: &str = "a built-in three-way comparison has a validated comparison category type (`Sema::cmp_category_type`)";
        let TyKind::Record { decl, .. } = self.kind(ty) else {
            return self.trap(e, "");
        };
        let Some(info) = self.ast().cmp_categories.for_record(decl).copied() else {
            unreachable!("{CATEGORY}")
        };
        let Some(fi) = self.o.types.fields(ty).iter().copied().find(|f| f.decl == info.field)
        else {
            return self.trap(e, "");
        };
        let [a, b] = self.ast().exprs.operands(e);
        let (at, bt) = (self.ety(a), self.ety(b));
        let kinds = (self.kind(at), self.kind(bt));
        let wide = self.o.types.wide(at).is_some() && at == bt;
        let (ra, rb) = if wide {
            let ra = self.wide_place(a);
            (ra, self.wide_place(b))
        } else {
            let ra = self.rv(a);
            (ra, self.rv(b))
        };
        let r = self.reg();
        let c = self.reg();
        let partial = info.kind == kiln_ast::class::CmpCategory::Partial;
        let int = |x: i64| x as i128 as u128;
        // Tests in order; the first that holds selects its value.
        let mut tests = vec![
            (cmp::EQ, int(info.equal_or_equiv_int())),
            (cmp::LT, int(info.int(kiln_ast::class::CmpResult::Less))),
        ];
        let fallback = if partial {
            tests.push((cmp::GT, int(info.int(kiln_ast::class::CmpResult::Greater))));
            int(info.int(kiln_ast::class::CmpResult::Unordered))
        } else {
            int(info.int(kiln_ast::class::CmpResult::Greater))
        };
        let mut ends = Vec::new();
        for (k, v) in tests {
            if wide {
                self.wide_cmp_at(k, c, [ra, rb], at, e);
            } else {
                self.compare(e, kinds, k, c, ra, rb);
            }
            let j = self.jmp_if(c, false);
            self.konst(r, v);
            ends.push(self.jmp());
            self.patch_here(j);
        }
        self.konst(r, fallback);
        for j in ends {
            self.patch_here(j);
        }
        if self.o.types.size(ty) > self.o.types.size(fi.ty) {
            self.emit_at(Op::ZeroInit, 0, &[p, ty.0], e);
        }
        let q = self.elem_ptr(p, fi.offset, e);
        self.emit_at(Op::InitStore, 0, &[q, r, fi.ty.0], e);
    }

    /// One builtin binary operator `e` into `dst`; `ga` / `gb` hold its
    /// operands' values when a spine walk evaluated them already.
    fn binary_node(&mut self, e: ExprId, dst: u32, ty: OTy, ga: Option<u32>, gb: Option<u32>) {
        // A spine node is not reached through `rv_inner`.
        if self.variably_modified(e) {
            return;
        }
        let op = self.ast().exprs.binary_op(e);
        let [a, b] = self.ast().exprs.operands(e);
        let at = self.ety(a);
        let bt = self.ety(b);
        let (ak_, bk) = (self.kind(at), self.kind(bt));
        if let Some(c) = cmp_of(op) {
            let ra = self.opnd(a, ga, false);
            let rb = self.opnd(b, gb, false);
            self.compare(e, (ak_, bk), c, dst, ra, rb);
            return;
        }
        if matches!(op, BinaryOp::Add | BinaryOp::Sub) {
            if let (TyKind::Ptr(pa), TyKind::Ptr(_)) = (ak_, bk) {
                let ra = self.opnd(a, ga, false);
                let rb = self.opnd(b, gb, false);
                // [expr.add]/5: pointers to a zero-size element type
                // (`int[0]`) have no element count between them; aux 1
                // sends the VM to its zero-size check (clang
                // `note_constexpr_pointer_subtraction_zero_size`, WP-948).
                let zero = u32::from(
                    matches!(self.o.types.kind(pa), TyKind::Array { .. })
                        && self.o.types.size(pa) == 0,
                );
                self.emit_at(Op::PtrSub, zero, &[dst, ra, rb, pa.0], e);
                return;
            }
            let ptr_side = match (ak_, bk) {
                (TyKind::Ptr(p), k) => Some((a, b, p, k)),
                (k, TyKind::Ptr(p)) => Some((b, a, p, k)),
                _ => None,
            };
            if let Some((pe, _ie, pointee, ik)) = ptr_side {
                let (rp, ri) = if pe == a {
                    let rp = self.opnd(a, ga, false);
                    (rp, self.opnd(b, gb, false))
                } else {
                    let ri = self.opnd(a, ga, false);
                    (self.opnd(b, gb, false), ri)
                };
                let (w, s) = int_of(ik).unwrap_or((64, true));
                let aux = int_aux(w as u8, s) | u32::from(op == BinaryOp::Sub) << 9;
                self.emit_ptr_add(aux, &[dst, rp, ri, pointee.0], e);
                return;
            }
        }
        let Some(iop) = int_op(op) else {
            // `x.*pmf` / `p->*pmf`: a bound member function, only a callee;
            // evaluated alone (a fold of the callee) it has no value, and
            // clang's `Evaluate` gives the generic note.
            assert!(
                op.is_ptr_mem(),
                "a builtin binary operator other than `.*`/`->*` reaching `binary_node` is arithmetic, a comparison or a shift ({op:?}: `binary` takes the others)"
            );
            self.throw_invalid(e);
            return;
        };
        let shift = matches!(iop, Op::IShl | Op::IShr);
        // [expr.shift]/4: the left operand is sequenced first.
        let ra = self.opnd(a, ga, shift);
        let rb = self.opnd(b, gb, false);
        self.arith(iop, ty, bt, dst, ra, rb, e);
    }

    /// `dst` = an `OffsetOfExpr` with run-time steps in `size_t` type
    /// `ty`: the sum of its offsets and of each index times its element
    /// size, the index cast to `size_t` by its own signedness (its true
    /// value, as codegen's `CreateIntCast`), all wrapping.
    fn offsetof_steps(&mut self, e: ExprId, dst: u32, ty: OTy) {
        let steps: Vec<kiln_ast::expr::OffsetofStep> =
            self.ast().exprs.offsetof_layout(e).map(<[_]>::to_vec).unwrap_or_default();
        let (w, s) = int_of(self.kind(ty)).unwrap_or((64, false));
        let aux = int_aux(w as u8, s);
        let mut total = 0u128;
        let mut acc = None;
        for step in steps {
            let r = match step {
                kiln_ast::expr::OffsetofStep::Offset(b) => {
                    total = total.wrapping_add(u128::from(b));
                    continue;
                }
                kiln_ast::expr::OffsetofStep::Index { index, elem_size } => {
                    let it = self.ety(index);
                    let (iw, is) = int_of(self.kind(it)).unwrap_or((64, true));
                    let v = self.rv(index);
                    let r = self.reg();
                    let cast = iw | u32::from(is) << 8 | w << 9 | u32::from(s) << 17;
                    self.emit(Op::ICast, cast, &[r, v]);
                    let size = self.reg();
                    self.konst(size, crate::arith::canon(u128::from(elem_size), w, s));
                    self.emit_at(Op::IMul, aux, &[r, r, size], e);
                    r
                }
            };
            acc = Some(match acc {
                None => r,
                Some(a) => {
                    self.emit_at(Op::IAdd, aux, &[a, a, r], e);
                    a
                }
            });
        }
        let base = self.reg();
        self.konst(base, crate::arith::canon(total, w, s));
        match acc {
            Some(a) => self.emit_at(Op::IAdd, aux, &[dst, base, a], e),
            None => self.emit(Op::Mov, 0, &[dst, base]),
        };
    }

    /// `dst = a op b` in type `ty` (`bt`: the right operand's type, for
    /// shifts).
    fn arith(&mut self, iop: Op, ty: OTy, bt: OTy, dst: u32, ra: u32, rb: u32, e: ExprId) {
        if self.o.types.wide(ty).is_some() || self.o.types.wide(bt).is_some() {
            return self.wide_arith(iop, ty, bt, dst, ra, rb, e);
        }
        match self.kind(ty) {
            TyKind::Float(k) => match float_op(iop) {
                Some(fop) => {
                    let exprs = &self.ast().exprs;
                    let rc = round_code(exprs.fp_round(e));
                    let env = u32::from(exprs.fp_env(e));
                    self.emit_at(fop, float_code(k) | rc << 4 | env << 7, &[dst, ra, rb], e);
                }
                None => unreachable!(
                    "sema accepts only `+ - * /` on a floating operand ([expr.mul]/2, [expr.shift]/1, [expr.bit.and]/1): {iop:?}"
                ),
            },
            k => {
                let (w, s) = int_of(k).unwrap_or((32, true));
                let mut aux = int_aux(w as u8, s);
                if matches!(iop, Op::IShl | Op::IShr) {
                    let (cw, cs) = int_of(self.kind(bt)).unwrap_or((32, true));
                    aux |= cw << 9 | u32::from(cs) << 17;
                }
                self.emit_at(iop, aux, &[dst, ra, rb], e);
            }
        }
    }

    /// Converts `src` of type `from` to `to` into `dst`.
    fn convert(&mut self, src: u32, from: OTy, to: OTy, dst: u32, e: ExprId) {
        let (fk, tk) = (self.kind(from), self.kind(to));
        match (fk, tk) {
            _ if fk == tk => {
                if src != dst {
                    self.emit(Op::Mov, 0, &[dst, src]);
                }
            }
            (TyKind::WideInt { .. }, _) | (_, TyKind::WideInt { .. }) => {
                self.wide_convert(src, from, to, dst, e);
            }
            (TyKind::Int { .. } | TyKind::Bool, TyKind::Bool) => {
                let (w, _) = int_of(fk).unwrap_or((32, true));
                self.emit(Op::ToBool, w, &[dst, src]);
            }
            (TyKind::Int { .. } | TyKind::Bool, TyKind::Int { width, signed }) => {
                let (w, s) = int_of(fk).unwrap_or((32, true));
                let aux = w | u32::from(s) << 8 | u32::from(width) << 9 | u32::from(signed) << 17;
                self.emit(Op::ICast, aux, &[dst, src]);
            }
            (TyKind::Int { .. } | TyKind::Bool, TyKind::Float(k)) => {
                let (w, s) = int_of(fk).unwrap_or((32, true));
                let exprs = &self.ast().exprs;
                let rc = round_code(exprs.fp_round(e));
                let env = u32::from(exprs.fp_env(e));
                let aux = w | u32::from(s) << 8 | float_code(k) << 9 | rc << 13 | env << 16;
                self.emit_at(Op::IToF, aux, &[dst, src], e);
            }
            (TyKind::Float(k), TyKind::Bool) => {
                self.emit(Op::FToBool, float_code(k), &[dst, src]);
            }
            (TyKind::Float(k), TyKind::Int { width, signed }) => {
                let aux = float_code(k) | u32::from(width) << 4 | u32::from(signed) << 12;
                self.emit_at(Op::FToI, aux, &[dst, src], e);
            }
            (TyKind::Float(a), TyKind::Float(b)) => {
                let exprs = &self.ast().exprs;
                let rc = round_code(exprs.fp_round(e));
                let env = u32::from(exprs.fp_env(e));
                let aux = float_code(a) | float_code(b) << 4 | rc << 8 | env << 11;
                self.emit_at(Op::FCast, aux, &[dst, src], e);
            }
            (TyKind::Ptr(_), TyKind::Bool) => {
                self.emit(Op::PtrToBool, 0, &[dst, src]);
            }
            (TyKind::NullPtr, TyKind::Bool) => self.konst(dst, 0),
            (TyKind::Ptr(_) | TyKind::NullPtr, TyKind::Ptr(_) | TyKind::NullPtr) => {
                if src != dst {
                    self.emit(Op::Mov, 0, &[dst, src]);
                }
            }
            (TyKind::Opaque, _) | (_, TyKind::Opaque) => self.trap(e, ""),
            (fk, tk) => unreachable!(
                "`convert` converts between arithmetic types, or a pointer to `bool` or to a pointer (its callers: the scalar cast kinds, and the complex, vector element and compound assignment conversions), not {fk:?} to {tk:?}"
            ),
        }
    }

    fn cast(&mut self, e: ExprId, dst: u32, ty: OTy) {
        if self.addr_int_ops.remove(&e) {
            return self.addr_int_op(e, dst, ty);
        }
        let op = self.ast().exprs.operand(e);
        let ck = self.ast().exprs.cast_kind(e);
        if self.is_wide_expr(op)
            && self.o.types.wide(ty).is_none()
            && ck != CastKind::IntegralToPointer
        {
            return self.wide_to_scalar(e, dst, ty);
        }
        let ast = self.ast();
        let ek = ast.exprs.get(e).kind();
        let reinterpret = ek == ExprKind::CXXReinterpretCastExpr;
        if reinterpret {
            // [expr.const]/5.15, whatever conversion it performs. A fold
            // continues past the conversions clang's does (`Op::Cce`).
            let msg = "reinterpret_cast is not allowed in a constant expression";
            if !matches!(
                ck,
                CastKind::NoOp
                    | CastKind::BitCast
                    | CastKind::IntegralToPointer
                    | CastKind::PointerToIntegral
            ) {
                self.trap(e, msg);
                return;
            }
            self.cce_check(e, msg);
        }
        match ck {
            CastKind::LValueToRValue => {
                let q = self.node(op).ty();
                if q.quals_bits() & 2 != 0 {
                    let msg = format!(
                        "read of volatile-qualified type '{}' is not allowed in a constant expression",
                        Oven::type_name(self.ast(), q)
                    );
                    let loc = self.begin(op);
                    self.trap_loc(loc, msg);
                    return;
                }
                // `std::min`/`max` of two scalars read for its value
                // (spec/oven.md "Library fast paths").
                let fast = fast::minmax_args(self.ast(), op).and_then(|a| self.minmax_value(op, a));
                let read = self.unsized_enter(op);
                let p = match fast {
                    Some((p, ..)) => p,
                    None => {
                        let saved = self.light_lv.replace(skip_parens(self.ast(), op));
                        let p = self.lv(op, Access::Read);
                        self.light_lv = saved;
                        p
                    }
                };
                self.unsized_read(read, op);
                let at = self.sites_len();
                self.load(p, ty, ak::READ, op, dst);
                let begin = self.begin(op);
                self.o.sites[at..].iter_mut().for_each(|s| s.loc = begin);
                if let Some((_, done, v)) = fast {
                    let end = self.jmp();
                    self.patch_here(done);
                    self.emit(Op::Mov, 0, &[dst, v]);
                    self.patch_here(end);
                }
            }
            // An address space is not modelled by the evaluator: a pointer
            // converted to another space designates the same object (clang
            // evaluates `CK_AddressSpaceConversion` as a no-op).
            CastKind::NoOp
            | CastKind::UserDefinedConversion
            | CastKind::ConstructorConversion
            | CastKind::NonAtomicToAtomic
            | CastKind::AtomicToNonAtomic
            | CastKind::AddressSpaceConversion => {
                self.rv_inner(op, dst);
            }
            CastKind::DerivedToBase
            | CastKind::UncheckedDerivedToBase
            | CastKind::BaseToDerived => {
                let p = self.rv(op);
                self.class_cast(e, p, dst, true, ck == CastKind::BaseToDerived);
            }
            CastKind::Dynamic => self.dynamic_cast(e, dst, false),
            CastKind::IntegralComplexToReal
            | CastKind::FloatingComplexToReal
            | CastKind::IntegralComplexToBoolean
            | CastKind::FloatingComplexToBoolean => self.cx_to_scalar(e, dst),
            CastKind::ToVoid => self.effect(op),
            CastKind::NullToPointer | CastKind::NullToMemberPointer => {
                self.effect(op);
                self.konst(dst, 0);
            }
            CastKind::BaseToDerivedMemberPointer | CastKind::DerivedToBaseMemberPointer => {
                self.mp_conv(e, dst, ck);
            }
            CastKind::MemberPointerToBoolean => {
                let r = self.rv(op);
                let z = self.reg();
                self.konst(z, 0);
                self.emit_at(Op::MpCmp, 1, &[r, z], e);
                self.emit(Op::ICmp, int_aux(64, false) | cmp::NE << 9, &[dst, r, z]);
                self.next = z;
            }
            CastKind::ArrayToPointerDecay => {
                if self.unsized_member_decay(op) {
                    self.konst(dst, 0);
                } else {
                    let p = self.lv_mem(op, Access::Addr);
                    if p != dst {
                        self.emit(Op::Mov, 0, &[dst, p]);
                    }
                }
            }
            CastKind::FunctionToPointerDecay => {
                let r = self.fn_lv(op);
                if r != dst {
                    self.emit(Op::Mov, 0, &[dst, r]);
                }
            }
            CastKind::IntegralCast => {
                let from = self.ety(op);
                let r = self.rv(op);
                self.convert(r, from, ty, dst, e);
                if let Some((min, max)) = enum_range(self.b.ast(), self.b.ast().exprs.get(e).ty()) {
                    let lo = |v: i64| v.cast_unsigned() as u32;
                    let hi = |v: i64| (v.cast_unsigned() >> 32) as u32;
                    // clang checks (and prints) the operand's value.
                    let (w, sg) = int_of(self.kind(from)).unwrap_or((64, true));
                    let aux = int_aux(w as u8, sg);
                    self.emit_at(Op::EnumCheck, aux, &[r, lo(min), hi(min), lo(max), hi(max)], e);
                }
            }
            CastKind::FloatingToIntegral => {
                // clang reports an out-of-range value at the operand.
                let from = self.ety(op);
                let r = self.rv(op);
                let at = self.sites_len();
                self.convert(r, from, ty, dst, e);
                let begin = self.begin(op);
                self.o.sites[at..].iter_mut().for_each(|s| s.loc = begin);
            }
            CastKind::IntegralToBoolean
            | CastKind::IntegralToFloating
            | CastKind::FloatingToBoolean
            | CastKind::FloatingCast
            | CastKind::PointerToBoolean => {
                let from = self.ety(op);
                let r = self.rv(op);
                self.convert(r, from, ty, dst, e);
            }
            CastKind::BitCast if self.lanes(ty).is_some() || self.is_vector_expr(op) => {
                if self.lanes(ty).is_some() {
                    self.vec_bitcast(e, dst, None);
                } else {
                    // clang 19 folds no bit cast of a vector to a scalar
                    // (spec/oven.md "Vectors").
                    let loc = self.begin(e);
                    self.trap_loc(loc, "subexpression not valid in a constant expression".into());
                }
            }
            CastKind::BitCast => {
                let from = self.ety(op);
                let (fk, tk) = (self.kind(from), self.kind(ty));
                let r = self.rv(op);
                match (fk, tk) {
                    (TyKind::Ptr(fp), TyKind::Ptr(tp))
                        if reinterpret
                            && !matches!(self.kind(fp), TyKind::Func)
                            && !matches!(self.kind(tp), TyKind::Func) =>
                    {
                        // clang: a cast to the same type (`CK_NoOp`) keeps
                        // the designator valid.
                        if fp == tp {
                            self.emit(Op::Mov, 0, &[dst, r]);
                        } else {
                            self.cce(e, cce::PTR, dst, r, REINTERPRET_CONV);
                        }
                    }
                    (TyKind::Ptr(fp), TyKind::Ptr(tp)) if !reinterpret => {
                        let fvoid = self.kind(fp) == TyKind::Void;
                        let tvoid = self.kind(tp) == TyKind::Void;
                        // clang permits any cast from `void *` within
                        // `std::allocator<T>::allocate` (an empty
                        // allocation's `T[0]` included).
                        // So does `std::source_location::current` (clang's
                        // `IsDeclSourceLocationCurrent`).
                        let in_allocate = fvoid
                            && self.cur_fn.is_some_and(|f| {
                                new_delete::std_allocator_elem(self.ast(), f, "allocate").is_some()
                                    || new_delete::is_source_location_current(self.ast(), f)
                            });
                        let func = matches!(self.kind(fp), TyKind::Func)
                            || matches!(self.kind(tp), TyKind::Func);
                        if func && fp != tp && self.o.clang_compat >= 22 {
                            // A C-style cast between a function pointer and
                            // `void *` performs a reinterpret_cast
                            // ([expr.cast]/4, [expr.const]/10.15): clang 22
                            // and GCC 16.1 reject it; clang 19 folds it
                            // (WP-830).
                            self.cce(e, cce::PTR, dst, r, REINTERPRET_CONV);
                        } else {
                            if func && fp != tp {
                                // Compat 19 accepts `(void*)&fn`, but checked
                                // silent folds report against the strictest
                                // level (compat 22; WP-3772).
                                self.emit_note_rejected(crate::FoldFlags::NON_CONSTANT_OP.bits());
                            }
                            if tvoid && !fvoid {
                                // `T *` to `void *` keeps the designated
                                // subobject's type for a later placement new
                                // (spec/oven.md "Construction").
                                self.emit(Op::VoidCast, crate::kbc::VOID_TAG, &[dst, r, fp.0]);
                            } else if tvoid || fp == tp || in_allocate {
                                self.emit(Op::Mov, 0, &[dst, r]);
                            } else if fvoid && !self.b.cxx26() {
                                self.void_cast_pre26(e, op, dst, r);
                            } else if fvoid {
                                self.emit_at(Op::VoidCast, 0, &[dst, r, tp.0], e);
                            } else {
                                // A function pointer included: a fold keeps
                                // the function it designates (clang's invalid
                                // designator; a call through it fails).
                                self.cce(e, cce::PTR, dst, r, REINTERPRET_CONV);
                            }
                        }
                    }
                    // A `reinterpret_cast` to or from a function pointer
                    // (`cce_check` above failed it outside a fold).
                    (TyKind::Ptr(_), TyKind::Ptr(_)) => {
                        self.cce(e, cce::PTR, dst, r, REINTERPRET_CONV);
                    }
                    _ => self.trap(e, REINTERPRET_CONV),
                }
            }
            // [expr.const]/10.15: the conversions of a reinterpret_cast; clang
            // fails a C-style one between member pointers as an invalid
            // subexpression (its member pointer evaluator has no case for
            // the kind), so the error moves to the cast without a note.
            CastKind::ReinterpretMemberPointer => {
                self.trap(e, "subexpression not valid in a constant expression");
            }
            CastKind::LValueToRValueBitCast => self.bit_cast(e, dst, None),
            CastKind::IntegralToPointer | CastKind::PointerToIntegral => {
                // clang notes the cast before evaluating its operand.
                if !reinterpret {
                    self.cce_check(e, REINTERPRET_CONV);
                }
                let r = self.low64_rv(op);
                let aux = if ck == CastKind::IntegralToPointer {
                    cce::INT_TO_PTR
                } else if self.addr_int_at.take() == Some(e) {
                    cce::ADDR_INT
                } else {
                    cce::PTR_TO_INT
                };
                self.cce(e, aux, dst, r, REINTERPRET_CONV);
            }
            // `(T&)x`: the read through the glvalue (`lv` notes the
            // conversion).
            CastKind::LValueBitCast => {
                let p = self.lv(e, Access::Read);
                self.load(p, ty, ak::READ, e, dst);
            }
            // A builtin's callee evaluated apart from its call (a call
            // strips the cast to reach the builtin, `call_inner`): clang's
            // `PointerExprEvaluator` has no case for the cast, so the
            // generic note at the callee (WP-996).
            CastKind::BuiltinFnToFnPtr => self.throw_invalid(e),
            // A scalar's splat to a sizeless (SVE) vector: an expression of
            // a sizeless type has no constant value (clang's `Evaluate`
            // gives the generic note); a fixed-length vector's splat is a
            // vector operation (`vec_op`), not a scalar's.
            CastKind::VectorSplat => self.throw_invalid(e),
            // A `bool` splatted into an `ext_vector_type` integer lane (or
            // `int` on the way to a floating lane, `vector_ops.rs`
            // `prepare_vector_splat`): `true` -> -1 (all ones in the target
            // width), `false` -> 0.
            CastKind::BooleanToSignedIntegral => {
                let r = self.rv(op);
                let (w, s) = int_of(self.kind(ty)).unwrap_or((32, true));
                if s {
                    let neg = self.reg();
                    self.emit_at(Op::INeg, int_aux(w as u8, false), &[neg, r], e);
                    self.emit(Op::ICast, w | w << 9 | 1 << 17, &[dst, neg]);
                } else {
                    self.emit_at(Op::INeg, int_aux(w as u8, false), &[dst, r], e);
                }
            }
            // A complex conversion's result is a complex value, initialized in
            // memory (`init_inner`, `cx_op`) and never asked for as a scalar;
            // a context that did would have no constant value.
            CastKind::IntegralRealToComplex
            | CastKind::FloatingRealToComplex
            | CastKind::IntegralComplexCast
            | CastKind::FloatingComplexCast
            | CastKind::IntegralComplexToFloatingComplex
            | CastKind::FloatingComplexToIntegralComplex => self.throw_invalid(e),
            CastKind::Dependent | CastKind::ToUnion => unreachable!(
                "`cast` evaluates a scalar result: a dependent cast is value-dependent, never compiled (`dependent_trap`), and a union cast is never built (and would have class type): {ck:?}"
            ),
        }
    }

    /// [expr.const]/5.15 before C++26 (P2738): a conversion from `void *`
    /// to a pointer to object type is never a core constant expression.
    /// As clang, at the cast: a null operand names only the source type, a
    /// non-null one adds "in C++ standards before C++2c" (spec/oven.md
    /// "Casts from void *").
    /// A fold continues with the result pointing at nothing (`Op::Cce`).
    fn void_cast_pre26(&mut self, e: ExprId, op: ExprId, dst: u32, r: u32) {
        let ast = self.ast();
        let src = Oven::quoted_aka(ast, ast.exprs.get(op).ty());
        let msg = format!("cast from {src} is not allowed in a constant expression");
        let loc = self.begin(e);
        let nz = self.reg();
        self.emit(Op::PtrToBool, 0, &[nz, r]);
        let j = self.jmp_if(nz, true);
        let t = self.trap_index(loc, msg.clone());
        self.emit_loc(Op::Cce, cce::PTR, &[dst, r, t], loc);
        let end = self.jmp();
        self.patch_here(j);
        let t = self.trap_index(loc, format!("{msg} in C++ standards before C++2c"));
        self.emit_loc(Op::Cce, cce::PTR, &[dst, r, t], loc);
        self.patch_here(end);
    }

    /// `Op::Cce` `CHECK` with note `msg` at `e`: fails outside a fold.
    /// Notes in [`Compiler::addr_int_at`] the pointer-to-integer cast `e`
    /// is, under parentheses, when the integer is as wide as the pointer
    /// (C23 6.6p9 and clang: an address constant cast to an integer is
    /// an initializer's constant only so, spec/oven.md "Pointers that
    /// point at nothing"). Whether it did.
    ///
    /// In C the cast may also sit under integer additions and
    /// subtractions of it (the left operand of a subtraction) and
    /// conversions, all as wide as the pointer, as clang folds
    /// `(unsigned long)&x - 0x10 - 1` to `ptrtoint (gep i8 @x, -17)`
    /// ([`Compiler::addr_int_ops`]).
    fn addr_int_target(&mut self, e: ExprId) -> bool {
        let e = skip_parens(self.ast(), e);
        let ast = self.ast();
        if !ast.exprs.get(e).kind().is_cast()
            || ast.exprs.cast_kind(e) != CastKind::PointerToIntegral
        {
            return self.ast().lang_c && self.addr_int_inner(e, None);
        }
        let op = ast.exprs.operand(e);
        let (to, from) = (self.ety(e), self.ety(op));
        if self.o.types.size(to) != self.o.types.size(from) {
            return false;
        }
        self.addr_int_at = Some(e);
        true
    }

    /// [`Self::addr_int_target`] under an integer operation `e` (parens
    /// skipped) of size `size` (that of its parent, if any): records the
    /// operations on the way to the cast.
    #[cold]
    fn addr_int_inner(&mut self, e: ExprId, size: Option<u64>) -> bool {
        let ty = self.ety(e);
        let sz = self.o.types.size(ty);
        // A label address difference `&&a - &&b` may also be narrowed
        // (clang: an `AddrLabelDiff` converts to an integer no wider;
        // clang 22 to one of 32 bits or more).
        if self.label_diff(e).is_some() {
            let min = if self.o.clang_compat >= 22 { 4 } else { 1 };
            if size.is_some_and(|s| s > sz || s < min) {
                return false;
            }
            self.addr_int_ops.insert(e);
            return true;
        }
        if size.is_some_and(|s| s != sz) || !matches!(self.kind(ty), TyKind::Int { .. }) {
            return false;
        }
        let ast = self.ast();
        let k = ast.exprs.get(e).kind();
        let found = if k.is_cast() {
            match ast.exprs.cast_kind(e) {
                CastKind::PointerToIntegral => {
                    let op = ast.exprs.operand(e);
                    let from = self.ety(op);
                    let hit = self.o.types.size(from) == sz;
                    if hit {
                        self.addr_int_at = Some(e);
                    }
                    return hit;
                }
                CastKind::IntegralCast | CastKind::NoOp => {
                    let op = skip_parens(ast, ast.exprs.operand(e));
                    self.addr_int_inner(op, Some(sz))
                }
                _ => false,
            }
        } else if k == ExprKind::BinaryOperator
            && matches!(ast.exprs.binary_op(e), BinaryOp::Add | BinaryOp::Sub)
        {
            let add = ast.exprs.binary_op(e) == BinaryOp::Add;
            let [a, b] = ast.exprs.operands(e);
            let (a, b) = (skip_parens(ast, a), skip_parens(ast, b));
            self.addr_int_inner(a, Some(sz)) || (add && self.addr_int_inner(b, Some(sz)))
        } else {
            false
        };
        if found {
            self.addr_int_ops.insert(e);
        }
        found
    }

    /// The operands of `e` if it is a GNU label address difference
    /// `&&a - &&b` (parens skipped).
    fn label_diff(&self, e: ExprId) -> Option<[ExprId; 2]> {
        let ast = self.ast();
        if ast.exprs.get(e).kind() != ExprKind::BinaryOperator
            || ast.exprs.binary_op(e) != BinaryOp::Sub
        {
            return None;
        }
        let [a, b] = ast.exprs.operands(e).map(|x| skip_parens(ast, x));
        let label = |x: ExprId| ast.exprs.get(x).kind() == ExprKind::AddrLabelExpr;
        (label(a) && label(b)).then_some([a, b])
    }

    /// `Op::AddrInt` for [`Self::addr_int_inner`]'s operation `e`.
    #[cold]
    fn addr_int_op(&mut self, e: ExprId, dst: u32, ty: OTy) {
        let (w, s) = int_of(self.kind(ty)).unwrap_or((64, false));
        let aux = int_aux(w as u8, s);
        if let Some([a, b]) = self.label_diff(e) {
            let (ra, rb) = (self.rv(a), self.rv(b));
            self.emit_at(Op::AddrInt, aux, &[dst, ra, rb, addr_int::LABEL_DIFF], e);
            return;
        }
        let ast = self.ast();
        if ast.exprs.get(e).kind().is_cast() {
            let op = ast.exprs.operand(e);
            let x = self.rv(op);
            self.emit_at(Op::AddrInt, aux, &[dst, x, x, addr_int::CAST], e);
            return;
        }
        let sub = ast.exprs.binary_op(e) == BinaryOp::Sub;
        let [a, b] = ast.exprs.operands(e);
        // The address is the left operand unless only the right one is.
        let pa = skip_parens(ast, a);
        let swap = !self.addr_int_ops.contains(&pa) && self.addr_int_at != Some(pa);
        let (ra, rb) = (self.rv(a), self.rv(b));
        let (x, k) = if swap { (rb, ra) } else { (ra, rb) };
        let kind = if sub { addr_int::SUB } else { addr_int::ADD };
        self.emit_at(Op::AddrInt, aux, &[dst, x, k, kind], e);
    }

    fn cce_check(&mut self, e: ExprId, msg: &str) {
        let loc = self.b.ast().exprs.get(e).loc();
        let t = self.trap_index(loc, msg.to_owned());
        self.emit_loc(Op::Cce, cce::CHECK, &[0, 0, t], loc);
    }

    /// `Op::Cce` conversion `aux` of register `r` into `dst`, failing
    /// with note `msg` at `e` outside a fold.
    fn cce(&mut self, e: ExprId, aux: u32, dst: u32, r: u32, msg: &str) {
        let loc = self.b.ast().exprs.get(e).loc();
        let t = self.trap_index(loc, msg.to_owned());
        self.emit_loc(Op::Cce, aux, &[dst, r, t], loc);
    }

    /// The function an lvalue of function type designates, as a function
    /// pointer.
    fn fn_lv(&mut self, e: ExprId) -> u32 {
        let e = skip_parens(self.ast(), e);
        let n = self.node(e);
        match n.kind() {
            // A reference to a function (`_Pred& __pred`): its referent.
            ExprKind::DeclRefExpr
                if !self.ast().decls.get(self.ast().exprs.decl(e)).kind().is_function() =>
            {
                self.lv_mem(e, Access::Read)
            }
            ExprKind::DeclRefExpr => {
                let rej = self.o.eval_rejected_decl_ref(self.b.ast(), e);
                self.emit_note_rejected(rej);
                let d = self.ast().exprs.decl(e);
                let f = self.o.func_index(self.b.ast(), d);
                let r = self.reg();
                self.konst(r, u128::from(fn_ptr(f)));
                r
            }
            // A static member function named by a member access (`t.f`):
            // the object expression is evaluated, then discarded
            // ([expr.ref]/7.3.1).
            ExprKind::MemberExpr
                if self.ast().decls.get(self.ast().exprs.decl(e)).kind().is_function() =>
            {
                let rej = self.o.eval_rejected_member(self.b.ast(), e);
                self.emit_note_rejected(rej);
                let d = self.ast().exprs.decl(e);
                let base = self.ast().exprs.operand(e);
                if self.node(e).has(kiln_ast::expr::ExprFlags::ARROW) {
                    self.rv(base);
                } else {
                    self.lv(base, Access::Addr);
                }
                let f = self.o.func_index(self.b.ast(), d);
                let r = self.reg();
                self.konst(r, u128::from(fn_ptr(f)));
                r
            }
            ExprKind::UnaryOperator if self.ast().exprs.unary_op(e) == UnaryOp::Deref => {
                let x = self.ast().exprs.operand(e);
                self.rv(x)
            }
            // `static_cast<F&&>(f)` and other no-op casts of a function
            // lvalue ([expr.static.cast]/4) designate the same function.
            k if k == ExprKind::ConstantExpr
                || (k.is_cast() && self.ast().exprs.cast_kind(e) == CastKind::NoOp) =>
            {
                let x = self.ast().exprs.operand(e);
                self.fn_lv(x)
            }
            // A reference to a function reached otherwise (a member
            // `P&& p` bound to `f`, then `s.p(…)`): the reference holds the
            // function's address, which is the place [`Self::lv`] yields.
            _ => self.lv_mem(e, Access::Addr),
        }
    }

    // ---- places -----------------------------------------------------------

    fn load(&mut self, place: Place, ty: OTy, akind: u32, e: ExprId, dst: u32) {
        match place {
            Place::Reg(r) => {
                if r != dst {
                    self.emit(Op::Mov, 0, &[dst, r]);
                }
            }
            Place::Mem(p) => {
                self.emit_at(Op::Load, akind, &[dst, p, ty.0], e);
            }
            Place::Bits { p, bit, width } => {
                self.emit_at(Op::LoadBits, akind, &[dst, p, ty.0, bit | width << 8], e);
            }
            Place::Lane { p, idx, vty } => {
                self.emit_at(Op::LoadLane, akind, &[dst, p, idx, vty.0], e);
            }
            Place::Cond { c, i } => {
                let [pt, pf] = self.cond_places[i as usize];
                let j = self.jmp_if(c, false);
                self.load(pt, ty, akind, e, dst);
                let end = self.jmp();
                self.patch_here(j);
                self.load(pf, ty, akind, e, dst);
                self.patch_here(end);
            }
        }
    }

    fn store(&mut self, place: Place, src: u32, ty: OTy, akind: u32, e: ExprId) {
        match place {
            Place::Reg(r) => {
                if r != src {
                    self.emit(Op::Mov, 0, &[r, src]);
                }
            }
            Place::Mem(p) => {
                self.emit_at(Op::Store, akind, &[p, src, ty.0], e);
            }
            Place::Bits { p, bit, width } => {
                self.emit_at(Op::StoreBits, 0, &[p, src, ty.0, bit | width << 8], e);
            }
            Place::Lane { p, idx, vty } => {
                self.emit_at(Op::StoreLane, 0, &[p, src, idx, vty.0], e);
            }
            Place::Cond { c, i } => {
                let [pt, pf] = self.cond_places[i as usize];
                let j = self.jmp_if(c, false);
                self.store(pt, src, ty, akind, e);
                let end = self.jmp();
                self.patch_here(j);
                self.store(pf, src, ty, akind, e);
                self.patch_here(end);
            }
        }
    }

    /// The place of the glvalue conditional `e` (condition `c`, operands
    /// `t` and `f`) that is a bit-field ([expr.cond]/5): a
    /// [`Place::Cond`] on a copy of the condition, so that each access
    /// reaches the operand the evaluation selected.
    fn cond_bits_place(&mut self, c: u32, t: ExprId, f: ExprId, acc: Access) -> Place {
        let k = self.reg();
        self.emit(Op::Mov, 0, &[k, c]);
        let j = self.jmp_if(k, false);
        let pt = self.lv(t, acc);
        let end = self.jmp();
        self.patch_here(j);
        let pf = self.lv(f, acc);
        self.patch_here(end);
        self.cond_places.push([pt, pf]);
        let i = u32::try_from(self.cond_places.len() - 1).expect("conditional places");
        Place::Cond { c: k, i }
    }

    /// A glvalue that must have an address.
    /// Evaluates the common expression of a GNU binary conditional once
    /// and binds it for the `OpaqueValueExpr`s naming it; returns the
    /// operands.
    fn bind_common(&mut self, e: ExprId, acc: Access) -> [ExprId; 4] {
        let ast = self.ast();
        let ops = ast.exprs.binary_conditional_operands(e, &ast.lists);
        let common = ops[0];
        let v = self.bind_source(common, acc);
        self.opaque.insert(common, v);
        ops
    }

    /// The value of `src`, evaluated once for the `OpaqueValueExpr`s naming
    /// it: a glvalue's place, a scalar prvalue's register, a complex prvalue
    /// (which has two parts) in a temporary.
    fn bind_source(&mut self, src: ExprId, acc: Access) -> Opaque {
        if self.node(src).value_category().is_glvalue() {
            return Opaque::Lv(self.lv(src, acc));
        }
        let ty = self.ety(src);
        if self.cx_elem(ty).is_some() {
            return Opaque::Lv(Place::Mem(self.materialize(src, ty)));
        }
        Opaque::Rv(self.rv(src))
    }

    /// Evaluates the semantic expressions of a `PseudoObjectExpr` before
    /// its result, in order, binding each `OpaqueValueExpr`'s source
    /// once for its uses (spec/oven.md "Pseudo-object expressions"); returns the result. The
    /// bindings live until [`Self::unbind_pseudo`].
    fn bind_pseudo(&mut self, e: ExprId, acc: Access) -> ExprId {
        let ast = self.ast();
        let result = ast.exprs.pseudo_result(e, &ast.lists);
        for s in ast.exprs.pseudo_semantics(e, &ast.lists) {
            if s == result {
                break;
            }
            match self.ast().exprs.opaque_source(s) {
                Some(src) if self.node(s).kind() == ExprKind::OpaqueValueExpr => {
                    let v = self.bind_source(src, acc);
                    self.opaque.insert(src, v);
                }
                _ => self.effect(s),
            }
        }
        result
    }

    /// Drops the bindings [`Self::bind_pseudo`] made for `e`.
    fn unbind_pseudo(&mut self, e: ExprId) {
        let ast = self.ast();
        let sources: Vec<ExprId> = ast
            .exprs
            .pseudo_semantics(e, &ast.lists)
            .into_iter()
            .filter(|&s| ast.exprs.get(s).kind() == ExprKind::OpaqueValueExpr)
            .filter_map(|s| ast.exprs.opaque_source(s))
            .collect();
        for src in sources {
            self.opaque.remove(&src);
        }
    }

    fn opaque_of(&self, e: ExprId) -> Option<Opaque> {
        match self.ast().exprs.opaque_source(e) {
            Some(src) => self.opaque.get(&src).copied(),
            None => self.catch_object().map(Opaque::Lv),
        }
    }

    /// Whether glvalue `e` designates a register local: through every
    /// form the pre-scan passes its context to (`Scan::expr`'s `ok`):
    /// parentheses, a selected `__builtin_choose_expr` / `_Generic`
    /// operand, no-op glvalue casts, `std::move`-like calls
    /// ([`regs::std_cast_arg`]), prefix `++`/`--` and `__extension__`,
    /// the left operand of an assignment or compound assignment and the
    /// right operand of a comma (WP-3845: `std::move(++p)`). Each of
    /// those is a place `lv` computes for a register local too.
    fn reg_through(&self, e: ExprId) -> bool {
        let ast = self.b.ast();
        let mut e = e;
        loop {
            let n = ast.exprs.get(e);
            match n.kind() {
                ExprKind::ParenExpr => e = ast.exprs.operand(e),
                ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr => {
                    match ast.exprs.selected_operand(e) {
                        Some(x) => e = x,
                        None => return false,
                    }
                }
                k if k.is_cast()
                    && n.value_category().is_glvalue()
                    && ast.exprs.cast_kind(e) == CastKind::NoOp =>
                {
                    e = ast.exprs.operand(e);
                }
                ExprKind::CallExpr => match regs::std_cast_arg(ast, e) {
                    Some(x) => e = x,
                    None => return false,
                },
                ExprKind::UnaryOperator
                    if matches!(
                        ast.exprs.unary_op(e),
                        UnaryOp::PreInc | UnaryOp::PreDec | UnaryOp::Extension
                    ) =>
                {
                    e = ast.exprs.operand(e);
                }
                ExprKind::BinaryOperator if ast.exprs.binary_op(e) == BinaryOp::Assign => {
                    e = ast.exprs.operands(e)[0];
                }
                ExprKind::BinaryOperator if ast.exprs.binary_op(e) == BinaryOp::Comma => {
                    e = ast.exprs.operands(e)[1];
                }
                ExprKind::CompoundAssignOperator => e = ExprId::new(n.a()),
                ExprKind::DeclRefExpr => {
                    return matches!(self.locals.get(&ast.exprs.decl(e)), Some(Local::Reg(_)));
                }
                _ => return false,
            }
        }
    }

    fn lv_mem(&mut self, e: ExprId, acc: Access) -> u32 {
        match self.lv(e, acc) {
            Place::Mem(p) => p,
            Place::Reg(_) | Place::Bits { .. } | Place::Lane { .. } | Place::Cond { .. } => {
                self.trap(e, "kiln: internal: the address of a register value was taken");
                self.reg()
            }
        }
    }

    /// Like [`Compiler::lv_mem`], keeping deferred union ops in the enclosing
    /// lvalue chain so they run after all sibling subexpressions (such as
    /// subscript indices) have been evaluated (WP-3947).
    fn lv_mem_sub(&mut self, e: ExprId, acc: Access) -> u32 {
        match self.lv_sub(e, acc) {
            Place::Mem(p) => p,
            Place::Reg(_) | Place::Bits { .. } | Place::Lane { .. } | Place::Cond { .. } => {
                self.trap(e, "kiln: internal: the address of a register value was taken");
                self.reg()
            }
        }
    }

    fn lv(&mut self, e: ExprId, acc: Access) -> Place {
        let (place, ops) = self.lv_defer(e, acc);
        self.flush_union_ops(ops);
        place
    }

    /// Evaluates glvalue `e` with access `acc` and returns its place together
    /// with any deferred union activations/checks (WP-3947). Callers that
    /// diagnose volatile glvalues before union access (e.g. [`Compiler::assign`])
    /// flush the returned list after checking volatility.
    fn lv_defer(&mut self, e: ExprId, acc: Access) -> (Place, Vec<PendingUnion>) {
        let saved = std::mem::take(&mut self.pending_unions);
        let place = self.lv_sub(e, acc);
        let ops = std::mem::replace(&mut self.pending_unions, saved);
        (place, ops)
    }

    fn lv_sub(&mut self, e: ExprId, acc: Access) -> Place {
        if self.variably_modified(e) || self.dependent_trap(e) {
            return Place::Mem(self.reg());
        }
        let n = self.node(e);
        match n.kind() {
            ExprKind::ParenExpr => {
                let op = self.ast().exprs.operand(e);
                // [class.union.general]/6: parentheses are not in S(E), so
                // `(u.m) = x` and `(u.m)[i] = x` do not activate `m`.
                let sub = if acc == Access::Write { Access::Rmw } else { acc };
                self.lv_sub(op, sub)
            }
            ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr
                if self.ast().exprs.selected_operand(e).is_some() =>
            {
                let op = self.ast().exprs.selected_operand(e).expect("guarded");
                self.lv_sub(op, acc)
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let op = self.ast().exprs.rewritten_semantic(e);
                self.lv_sub(op, acc)
            }
            ExprKind::PseudoObjectExpr => {
                let r = self.bind_pseudo(e, acc);
                let p = self.lv_sub(r, acc);
                self.unbind_pseudo(e);
                p
            }
            ExprKind::SubstNonTypeTemplateParmExpr => {
                let op = self.ast().exprs.subst_replacement(e);
                self.lv_sub(op, acc)
            }
            ExprKind::CXXDefaultArgExpr if default_arg_of(self.ast(), e).is_some() => {
                let d = default_arg_of(self.ast(), e).unwrap_or(e);
                let saved = self.enter_default_arg(e);
                let r = self.lv_sub(d, acc);
                self.srcloc = saved;
                r
            }
            ExprKind::DeclRefExpr => {
                let rej = self.o.eval_rejected_decl_ref(self.b.ast(), e);
                self.emit_note_rejected(rej);
                let d = self.ast().exprs.decl(e);
                // A function lvalue ([expr.prim.id.unqual]/3) bound to a
                // reference (`P&& p = f`): its place is its address.
                if self.ast().decls.get(d).kind().is_function() {
                    return Place::Mem(self.fn_lv(e));
                }
                if let Some(p) = self.captured_var_place(e, d) {
                    return p;
                }
                let ast = self.ast();
                if ast.decls.get(d).kind().is_function() {
                    // A function lvalue (bound to a reference to function):
                    // its address is the function pointer value.
                    return Place::Mem(self.fn_lv(e));
                }
                if ast.decls.get(d).kind() == DeclKind::Binding {
                    // A binding names its expression ([dcl.struct.bind]).
                    let Some(b) = ast.decls.binding_expr(d) else {
                        // Sema leaves a binding without its expression only
                        // when the decomposition failed, with its error.
                        self.trap(e, "");
                        return Place::Mem(self.reg());
                    };
                    let unrep = self.unrepresentable_here(e, d).map(|v| (v, e));
                    let saved = self.unrep_var;
                    self.unrep_var = unrep.or(saved);
                    let p = self.lv_sub(b, acc);
                    self.unrep_var = saved;
                    return p;
                }
                if let Some(l) = self.locals.get(&d).copied() {
                    return match l {
                        Local::Reg(r) => Place::Reg(r),
                        Local::Mem(p) => Place::Mem(p),
                    };
                }
                // A function parameter outside its call (an expression
                // evaluated in the body: a `static_assert`, a template
                // argument) has no frame for it. Like an automatic variable
                // outside its frame, it takes the globals path as an
                // external object (`value::var_info`): naming it succeeds
                // (clang `VisitVarDecl` `Success(VD)`), so `X<&q>` fails in
                // the result check ("pointer to 'q' is not a constant
                // expression"), and only a read faults ("function parameter
                // 'q' with unknown value ...", `notes.rs`).
                match ast.decls.get(d).kind() {
                    DeclKind::Var | DeclKind::ParmVar | DeclKind::TemplateParamObject => {}
                    // A non-static data member named without an object (an
                    // invalid use, diagnosed by sema's `flush_member_refs`),
                    // or a postcondition's result name outside the check
                    // that binds it (`check_posts`; sema's speculative
                    // overflow fold of the condition): the evaluation fails
                    // without a note of its own.
                    DeclKind::Field | DeclKind::IndirectField | DeclKind::ContractResultName => {
                        self.trap(e, "");
                        return Place::Mem(self.reg());
                    }
                    k => unreachable!(
                        "a glvalue DeclRefExpr names a variable, a parameter, a template parameter object, a binding, a function, a member or a result name, not a {k:?}: a non-type template parameter is replaced by its argument, and a value-dependent expression is never compiled (`dependent_trap`)"
                    ),
                }
                // The access through a binding's variable is the binding's.
                let (unrep, e) = match self.unrep_var {
                    Some((v, at)) if v == self.ast().first(d) => (true, at),
                    _ => (self.unrepresentable_here(e, d).is_some(), e),
                };
                let g = if unrep {
                    let d = self.ast().first(d);
                    self.o.unrepresentable_global(d)
                } else {
                    self.o.global_index(self.b.ast(), d)
                };
                let r = self.reg();
                self.emit_at(Op::GlobalAddr, 0, &[r, g], e);
                if is_reference_var(self.b.ast(), d) {
                    // The variable holds its referent's address.
                    let q = self.ast().decls.get(d).ty().unwrap_or(QualType::INT);
                    let rt = self.ty(q);
                    let a = self.reg();
                    self.emit_at(Op::Load, ak::READ, &[a, r, rt.0], e);
                    return Place::Mem(a);
                }
                Place::Mem(r)
            }
            // `__func__` and friends designate their `StringLiteral`
            // ([dcl.fct.def.general]/8; clang `getFunctionName`).
            ExprKind::PredefinedExpr if self.ast().exprs.predefined_name(e).is_some() => {
                let sl = self.ast().exprs.predefined_name(e).unwrap_or(e);
                self.lv(sl, acc)
            }
            // A namespace-scope array literal names its static object, an
            // implicit internal variable (WP-466).
            ExprKind::CompoundLiteralExpr
                if let Some(d) = self.ast().exprs.compound_literal_var(e) =>
            {
                let g = self.o.global_index(self.b.ast(), d);
                let r = self.reg();
                self.emit_at(Op::GlobalAddr, 0, &[r, g], e);
                Place::Mem(r)
            }
            // A C literal in a function is an lvalue naming an unnamed
            // automatic object (C17 6.5.2.5p4, WP-1287), held until the
            // evaluation ends.
            ExprKind::CompoundLiteralExpr
                if self.ast().exprs.get(e).value_category()
                    == kiln_ast::expr::ValueCategory::LValue =>
            {
                let ty = self.ety(e);
                let init = self.ast().exprs.compound_literal_init(e);
                let r = self.reg();
                self.alloc(r, ty, Origin::Temp(e), false, e);
                self.init(init, r, ty);
                Place::Mem(r)
            }
            ExprKind::StringLiteral => {
                let s = self.ast().exprs.string_lit(e);
                let ty = self.ety(e);
                let g = self.o.string_expr_index(e, s, ty);
                let r = self.reg();
                self.emit_at(Op::GlobalAddr, 0, &[r, g], e);
                Place::Mem(r)
            }
            ExprKind::MemberExpr
                if self.ast().decls.get(self.ast().exprs.decl(e)).kind().is_function() =>
            {
                let rej = self.o.eval_rejected_member(self.b.ast(), e);
                self.emit_note_rejected(rej);
                Place::Mem(self.fn_lv(e))
            }
            ExprKind::MemberExpr => {
                let rej = self.o.eval_rejected_member(self.b.ast(), e);
                self.emit_note_rejected(rej);
                self.member(e, acc)
            }
            ExprKind::ArraySubscriptExpr
                if self.o.clang_compat >= 22 && {
                    let [a, _] = self.ast().exprs.operands(e);
                    self.is_vector_expr(a)
                } =>
            {
                // clang 22 evaluates a lane access as an element of the
                // lane array (spec/oven.md "Vectors").
                let [a, i] = self.ast().exprs.operands(e);
                let p = self.vec_object(a, lane_base_access(acc));
                let ri = self.low64_rv(i);
                let ru = self.reg();
                self.emit(Op::ICast, 64 << 9, &[ru, ri]);
                self.lane_place(p, ru, a, e)
            }
            ExprKind::ExtVectorElementExpr
                if self.o.clang_compat >= 22 && self.ext_elt_lane(e).is_some() =>
            {
                // clang 22: a one-lane access of a vector object is that
                // lane (spec/oven.md "Vectors").
                let lane = self.ext_elt_lane(e).expect("guarded");
                let ast = self.ast();
                let base = ast.exprs.operand(e);
                let p = if ast.exprs.get(e).has(kiln_ast::expr::ExprFlags::ARROW) {
                    self.rv(base)
                } else {
                    self.vec_object(base, lane_base_access(acc))
                };
                let ri = self.reg();
                self.konst(ri, u128::from(lane));
                self.lane_place(p, ri, base, e)
            }
            ExprKind::ArraySubscriptExpr
                if {
                    let [a, b] = self.ast().exprs.operands(e);
                    self.is_vector_expr(a) || self.is_vector_expr(b)
                } =>
            {
                // clang 19 does not evaluate a vector lane access: the
                // generic note at the base (spec/oven.md "Vectors").
                let loc = self.begin(e);
                self.trap_loc(loc, "subexpression not valid in a constant expression".into());
                Place::Mem(self.reg())
            }
            ExprKind::ArraySubscriptExpr
                if {
                    let ast = self.ast();
                    let [a, b] = ast.exprs.operands(e);
                    [a, b].iter().any(|&x| ast.types.is_sizeless(ast.exprs.get(x).ty()))
                } =>
            {
                // clang `VisitArraySubscriptExpr` does not evaluate a lane
                // of a sizeless (SVE, RVV) vector: the generic note at the
                // subscript.
                let loc = self.begin(e);
                self.trap_loc(loc, "subexpression not valid in a constant expression".into());
                Place::Mem(self.reg())
            }
            ExprKind::ExtVectorElementExpr => {
                // Nor an ext vector element access of a glvalue vector,
                // silently (a prvalue one is `ext_elt_regs`).
                self.trap(e, "");
                Place::Mem(self.reg())
            }
            ExprKind::ArraySubscriptExpr => {
                let ast = self.ast();
                let [a, b] = ast.exprs.operands(e);
                let a_is_ptr =
                    matches!(ast.types.canonical_view(ast.exprs.get(a).ty()), TypeView::Pointer(_));
                let (pe, ie) = if a_is_ptr { (a, b) } else { (b, a) };
                let ety = self.ety(e);
                let pe0 = skip_parens(self.ast(), pe);
                let pn = self.node(pe0);
                let decay = pn.kind() == ExprKind::ImplicitCastExpr
                    && self.ast().exprs.cast_kind(pe0) == CastKind::ArrayToPointerDecay;
                if decay && self.unsized_member_decay(self.ast().exprs.operand(pe0)) {
                    return Place::Mem(self.reg());
                }
                // A wide `_BitInt` index is clamped to 128 bits.
                let (p, (i, (w, s))) = if decay {
                    let inner = self.ast().exprs.operand(pe0);
                    let sub = if acc == Access::Addr { Access::Addr } else { acc };
                    // The row `u.b[i]` of `u.b[i][j]` only feeds the
                    // element step, so it is light when `e` is.
                    if pe == a {
                        let saved = self.pass_light(e, inner);
                        let p = self.lv_mem_sub(inner, sub);
                        self.light_lv = saved;
                        let p = self.tag_array_base(e, inner, p, acc);
                        (p, self.index_rv(ie, false))
                    } else {
                        let i = self.index_rv(ie, false);
                        let saved = self.pass_light(e, inner);
                        let p = self.lv_mem_sub(inner, sub);
                        self.light_lv = saved;
                        (self.tag_array_base(e, inner, p, acc), i)
                    }
                } else if pe == a {
                    let p = self.rv(pe);
                    (p, self.index_rv(ie, false))
                } else {
                    let i = self.index_rv(ie, false);
                    (self.rv(pe), i)
                };
                let r = self.reg();
                // clang diagnoses the element step at the base's begin
                // (`this->b[n]` at `this`, `(*this).b[n]` at the paren).
                let pc = self.emit_ptr_add(int_aux(w as u8, s), &[r, p, i, ety.0], e);
                let loc = self.begin(pe);
                if let Some(site) = self.o.sites.last_mut().filter(|x| x.pc == pc as u32) {
                    site.loc = loc;
                }
                if decay && acc == Access::Addr {
                    return Place::Mem(self.tag_union_chain(e, r));
                }
                Place::Mem(r)
            }
            ExprKind::UnaryOperator => {
                let op = self.ast().exprs.unary_op(e);
                let x = self.ast().exprs.operand(e);
                match op {
                    UnaryOp::Deref => {
                        let p = self.rv(x);
                        // clang 22 diagnoses `*null` at the `*`, even when
                        // the lvalue is not accessed (`&*p`); at compat 19
                        // aux 3 accepts `*null` without failing while still
                        // recording `NON_CONSTANT_OP` for checked silent folds
                        // (WP-3772).
                        let r = self.reg();
                        let aux = if self.o.clang_compat >= 22 { 2 } else { 3 };
                        self.emit_at(Op::Field, aux, &[r, p, 0], e);
                        Place::Mem(r)
                    }
                    UnaryOp::Real | UnaryOp::Imag => self.real_imag_lv(e, acc),
                    UnaryOp::Extension => self.lv_sub(x, acc),
                    UnaryOp::PreInc | UnaryOp::PreDec => {
                        let place = self.lv_rmw(x, e);
                        let xty = self.ety(x);
                        self.inc_dec(place, xty, op, None, e);
                        place
                    }
                    _ => self.lv_other(e),
                }
            }
            ExprKind::BinaryOperator => {
                let op = self.ast().exprs.binary_op(e);
                match op {
                    BinaryOp::Assign => self.assign(e),
                    BinaryOp::Comma => {
                        let [a, b] = self.ast().exprs.operands(e);
                        self.effect(a);
                        // [class.union.general]/6: comma is not in S(E).
                        let sub = if acc == Access::Write { Access::Rmw } else { acc };
                        self.lv_sub(b, sub)
                    }
                    _ if op.is_compound_assignment() => self.compound_assign(e),
                    _ if op.is_ptr_mem() => self.mp_access(e, acc),
                    _ => self.lv_other(e),
                }
            }
            ExprKind::CompoundAssignOperator => self.compound_assign(e),
            ExprKind::OpaqueValueExpr => match self.opaque_of(e) {
                Some(Opaque::Lv(p)) => p,
                Some(Opaque::Rv(_)) => unreachable!(
                    "an opaque value has its source's value category, and `bind_common`/`bind_pseudo` bind a glvalue source as a place"
                ),
                // Unbound (sema folds a subexpression of a `?:`): the source
                // designates the object, and one without a source is not a
                // constant expression (clang `VisitOpaqueValueExpr`).
                None => match self.ast().exprs.opaque_source(e) {
                    Some(src) => self.lv_sub(src, acc),
                    None => {
                        self.throw_invalid(e);
                        Place::Mem(self.reg())
                    }
                },
            },
            ExprKind::BinaryConditionalOperator => {
                // [class.union.general]/6: conditional is not in S(E); each
                // branch flushes its own checks inside its taken path.
                let sub = if acc == Access::Write { Access::Rmw } else { acc };
                let [common, cond, t, f] = self.bind_common(e, sub);
                let c = self.rv(cond);
                if n.object_kind() == ObjectKind::BitField && acc != Access::Addr {
                    let place = self.cond_bits_place(c, t, f, sub);
                    self.opaque.remove(&common);
                    return place;
                }
                let r = self.reg();
                let j = self.jmp_if(c, false);
                let read = self.unsized_enter_arm(e, t);
                let pt = self.lv_mem(t, sub);
                self.unsized_arm(read, t);
                self.emit(Op::Mov, 0, &[r, pt]);
                let end = self.jmp();
                self.patch_here(j);
                let read = self.unsized_enter_arm(e, f);
                let pf = self.lv_mem(f, sub);
                self.unsized_arm(read, f);
                self.emit(Op::Mov, 0, &[r, pf]);
                self.patch_here(end);
                self.opaque.remove(&common);
                Place::Mem(r)
            }
            ExprKind::ConditionalOperator => {
                // [class.union.general]/6: conditional is not in S(E); each
                // branch flushes its own checks inside its taken path.
                let sub = if acc == Access::Write { Access::Rmw } else { acc };
                let fold = self.bcp_fold_enter(ExprId::new(n.a()));
                let c = self.rv(ExprId::new(n.a()));
                let [t, f] = self.ast().exprs.cond_arms(e);
                if n.object_kind() == ObjectKind::BitField && acc != Access::Addr {
                    let place = self.cond_bits_place(c, t, f, sub);
                    self.bcp_fold_exit(fold);
                    return place;
                }
                let r = self.reg();
                let j = self.jmp_if(c, false);
                let read = self.unsized_enter_arm(e, t);
                let pt = self.lv_mem(t, sub);
                self.unsized_arm(read, t);
                self.emit(Op::Mov, 0, &[r, pt]);
                let end = self.jmp();
                self.patch_here(j);
                let read = self.unsized_enter_arm(e, f);
                let pf = self.lv_mem(f, sub);
                self.unsized_arm(read, f);
                self.emit(Op::Mov, 0, &[r, pf]);
                self.patch_here(end);
                self.bcp_fold_exit(fold);
                Place::Mem(r)
            }
            ExprKind::ConstantExpr => {
                let op = self.ast().exprs.operand(e);
                self.lv_sub(op, acc)
            }
            k if k.is_cast()
                && matches!(
                    self.ast().exprs.cast_kind(e),
                    CastKind::NoOp
                        | CastKind::UserDefinedConversion
                        | CastKind::ConstructorConversion
                        | CastKind::AddressSpaceConversion
                ) =>
            {
                let op = self.ast().exprs.operand(e);
                self.lv_sub(op, acc)
            }
            // [expr.reinterpret.cast]/11: the glvalue `reinterpret_cast`
            // designates the operand's object; not a constant expression
            // ([expr.const]/5.15) outside a fold (`Op::Cce`).
            // A C-style or functional `(T&)x` performs the same conversion
            // (clang's `note_constexpr_invalid_cast`, worded for the cast).
            k if k.is_cast()
                && n.value_category().is_glvalue()
                && self.ast().exprs.cast_kind(e) == CastKind::LValueBitCast =>
            {
                let msg = if k == ExprKind::CXXReinterpretCastExpr {
                    "reinterpret_cast is not allowed in a constant expression"
                } else {
                    REINTERPRET_CONV
                };
                self.cce_check(e, msg);
                let op = self.ast().exprs.operand(e);
                let sub = match acc {
                    Access::Write => Access::Write,
                    Access::Addr => Access::Addr,
                    Access::Read | Access::Rmw => Access::Addr,
                };
                Place::Mem(self.lv_mem_sub(op, sub))
            }
            k if k.is_cast()
                && n.value_category().is_glvalue()
                && matches!(
                    self.ast().exprs.cast_kind(e),
                    CastKind::DerivedToBase
                        | CastKind::UncheckedDerivedToBase
                        | CastKind::BaseToDerived
                ) =>
            {
                let down = self.ast().exprs.cast_kind(e) == CastKind::BaseToDerived;
                let op = self.ast().exprs.operand(e);
                let sub = match acc {
                    Access::Write => Access::Write,
                    Access::Addr => Access::Addr,
                    Access::Read | Access::Rmw => Access::Read,
                };
                let saved = self.pass_light(e, op);
                let p = self.lv_mem_sub(op, sub);
                self.light_lv = saved;
                let r = self.reg();
                self.class_cast(e, p, r, false, down);
                if acc == Access::Addr && !down {
                    return Place::Mem(self.tag_union_chain(e, r));
                }
                Place::Mem(r)
            }
            // `std::move(t)` of a register local: the local itself (the
            // pre-scan saw no address of it, `regs::std_cast_arg`), also
            // through `++t`, `t = x`, `(u, t)` and the other forms the scan
            // looks through (`reg_through`).
            ExprKind::CallExpr
                if regs::std_cast_arg(self.ast(), e).is_some_and(|x| self.reg_through(x)) =>
            {
                let x = regs::std_cast_arg(self.ast(), e).expect("guarded");
                self.lv(x, acc)
            }
            // A call returning a reference: the referent's address.
            ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr
                if n.value_category().is_glvalue() =>
            {
                Place::Mem(self.call(e, None))
            }
            ExprKind::CXXMemberCallExpr if n.value_category().is_glvalue() => {
                Place::Mem(self.member_call(e, None))
            }
            ExprKind::MaterializeTemporaryExpr => self.mte(e),
            ExprKind::CXXTypeidExpr => Place::Mem(self.typeid(e)),
            ExprKind::CXXDynamicCastExpr
                if n.value_category().is_glvalue()
                    && self.ast().exprs.cast_kind(e) == CastKind::Dynamic =>
            {
                let r = self.reg();
                self.dynamic_cast(e, r, true);
                Place::Mem(r)
            }
            ExprKind::ExprWithCleanups => {
                let op = self.ast().exprs.operand(e);
                let open = self.open_ewc(e);
                let p = self.lv(op, acc);
                self.close_ewc(open);
                p
            }
            ExprKind::CXXDefaultInitExpr if self.default_init_of(e).is_some() => {
                let x = self.default_init_of(e).unwrap_or(e);
                let saved = self.enter_default_arg(e);
                let r = self.lv(x, acc);
                self.srcloc = saved;
                r
            }
            ExprKind::CXXThrowExpr => {
                self.throw_expr(e);
                Place::Mem(self.reg())
            }
            _ => self.lv_other(e),
        }
    }

    /// Whether an assignment through a union member of type `ty` begins
    /// its lifetime ([class.union.general]/6, the set S(E)): a non-class
    /// type, or a class type (or array of one) whose default constructor
    /// is trivial and not deleted. Compile time only. An anonymous struct
    /// or union member follows the same rule: a nested anonymous union
    /// whose member has a default member initializer has a non-trivial
    /// default constructor, which the enclosing union's default
    /// constructor runs (WP-1593).
    fn implicit_union_member(&self, ty: OTy) -> bool {
        let mut t = ty;
        while let TyKind::Array { elem, .. } = self.kind(t) {
            t = elem;
        }
        let TyKind::Record { decl, .. } = self.kind(t) else { return true };
        let ast = self.ast();
        use kiln_ast::decl::DefinitionBits as B;
        let bits = new_delete::record_bits(ast, decl);
        if !bits.contains(B::TRIVIAL_DEFAULT_CTOR)
            || bits.contains(B::NONTRIVIAL_DEFAULT_CTOR)
            || bits.contains(B::DEFAULTED_DEFAULT_CTOR_DELETED)
        {
            return false;
        }
        // `X() = delete;` is trivial (not user-provided) but deleted.
        let def = ast.definition(decl).unwrap_or(decl);
        !ast.constructors(def).iter().any(|c| {
            ast.decls
                .function(c)
                .is_some_and(|f| f.spec.is_deleted() && ast.lists.len(f.params) == 0)
        })
    }

    /// The place of `e`, a form `lv` has no arm of its own for.
    fn lv_other(&mut self, e: ExprId) -> Place {
        let n = self.node(e);
        let ty = self.ety(e);
        match n.kind() {
            // A class, array or vector prvalue whose layout is unavailable.
            _ if self.o.types.has_opaque(ty) => {
                self.trap(e, "");
                Place::Mem(self.reg())
            }
            // A class prvalue used as a glvalue: materialize it, destroyed
            // at the end of the full-expression.
            _ if !n.value_category().is_glvalue() && self.o.types.is_aggregate(ty) => {
                Place::Mem(self.materialize(e, ty))
            }
            // A `co_await` / `co_yield` ([expr.const]/5.23) or an
            // unresolved overload set (no value): the generic note.
            ExprKind::CoawaitExpr
            | ExprKind::CoyieldExpr
            | ExprKind::UnresolvedLookupExpr
            | ExprKind::UnresolvedMemberExpr => {
                self.throw_invalid(e);
                Place::Mem(self.reg())
            }
            // An erroneous expression was diagnosed when it was built: the
            // evaluation fails without a note.
            ExprKind::RecoveryExpr => {
                self.trap(e, "");
                Place::Mem(self.reg())
            }
            k => unreachable!(
                "`lv` takes a glvalue or a class prvalue, not a {k:?} ({:?}): the glvalue forms have their arms, no built-in unary or binary operator but those `lv` handles yields a glvalue or a class, and the dependent forms are never compiled (`dependent_trap`)",
                n.value_category()
            ),
        }
    }

    fn member(&mut self, e: ExprId, acc: Access) -> Place {
        let ast = self.ast();
        let n = *ast.exprs.get(e);
        let base = ExprId::new(n.a());
        let fd = ast.exprs.decl(e);
        let arrow = n.has(kiln_ast::expr::ExprFlags::ARROW);
        if ast.decls.get(fd).kind() == DeclKind::Var {
            // A static data member named by a class member access: the
            // object expression is evaluated, then discarded
            // ([expr.ref]/2; clang `VisitIgnoredBaseExpression`).
            self.effect(base);
            let g = self.o.global_index(self.b.ast(), fd);
            let r = self.reg();
            self.emit_at(Op::GlobalAddr, 0, &[r, g], e);
            if is_reference_var(self.b.ast(), fd) {
                let q = self.ast().decls.get(fd).ty().unwrap_or(QualType::INT);
                let rt = self.ty(q);
                let a = self.reg();
                self.emit_at(Op::Load, ak::READ, &[a, r, rt.0], e);
                return Place::Mem(a);
            }
            return Place::Mem(r);
        }
        let bq = ast.exprs.get(base).ty();
        let bt = self.ty(bq);
        let rt = if arrow {
            match self.kind(bt) {
                TyKind::Ptr(p) => p,
                _ => bt,
            }
        } else {
            bt
        };
        let (union, idx) = match self.kind(rt) {
            TyKind::Record { union, .. } => (union, self.o.types.field_index(rt, fd)),
            TyKind::Opaque => {
                self.trap(e, "");
                return Place::Mem(self.reg());
            }
            _ => (false, None),
        };
        let Some(idx) = idx else {
            self.trap(e, "");
            return Place::Mem(self.reg());
        };
        let fi = self.o.types.fields(rt)[idx];
        let p = if arrow {
            self.member_object(base, |c| c.rv(base))
        } else {
            let sub = match acc {
                Access::Write => Access::Write,
                Access::Addr => Access::Addr,
                Access::Read | Access::Rmw => Access::Read,
            };
            let saved = self.pass_light(e, base);
            let p = self.lv_mem_sub(base, sub);
            self.light_lv = saved;
            p
        };
        // `p->m` checks its operand for null even at offset 0 (clang:
        // "cannot access field of null pointer"); `.` on an lvalue cannot
        // see a null base (a later read says "dereferenced null pointer").
        let mut q = if fi.offset == 0 && !arrow {
            p
        } else {
            let r = self.reg();
            // At clang 22 `*null` already failed at the `*`, so a null
            // lvalue here (`p[0].m`) fails as `->` does. At compat < 22,
            // aux 4 stays null like aux 1 (used by valid pointer
            // derived-to-base `class_cast` and `closure_member`), while
            // recording `NON_CONSTANT_OP` on null (WP-3772).
            let aux = if !arrow && self.o.clang_compat < 22 { 4 } else { 0 };
            self.emit_at(Op::Field, aux, &[r, p, fi.offset as u32], e);
            r
        };
        if union {
            match acc {
                // [class.union.general]/6 (C++20+, P1330R0): an assignment
                // begins the lifetime of member `m` named on its left side
                // (S(E)) only in C++20+ and only if `m` is of non-class type
                // or of a class type with a non-deleted trivial default
                // constructor (or an array of such); before C++20 or otherwise
                // `m` must already be active (WP-1575, WP-3976; checked as a
                // write to it). Deferred until the full lvalue (including
                // subscript indices) is evaluated (WP-3947).
                Access::Write if self.b.cxx_year() < 2020 || !self.implicit_union_member(fi.ty) => {
                    let loc = self.rmw_loc.unwrap_or_else(|| self.node(e).loc());
                    self.pending_unions.push(PendingUnion {
                        p,
                        idx: idx as u32,
                        rt,
                        e,
                        loc,
                        activate: false,
                        akind: ak::ASSIGN,
                    });
                }
                Access::Write => {
                    self.pending_unions.push(PendingUnion {
                        p,
                        idx: idx as u32,
                        rt,
                        e,
                        loc: self.node(e).loc(),
                        activate: true,
                        akind: ak::ASSIGN,
                    });
                }
                Access::Read | Access::Rmw => {
                    let (akind, loc) = match (acc, self.rmw_loc) {
                        (Access::Rmw, Some(l)) => (self.rmw_ak, l),
                        (Access::Rmw, None) => (self.rmw_ak, self.node(e).loc()),
                        _ => (ak::READ, self.begin(e)),
                    };
                    self.pending_unions.push(PendingUnion {
                        p,
                        idx: idx as u32,
                        rt,
                        e,
                        loc,
                        activate: false,
                        akind,
                    });
                }
                Access::Addr => {}
            }
        }
        // The address of a subobject that another member of a union on
        // its access chain could hold at its offset is tagged with the
        // members the chain designates (`compile/udesig.rs`, WP-1508).
        if acc == Access::Addr && fi.width.is_none() && !is_reference_decl(self.ast(), fd) {
            q = self.tag_union_chain(e, q);
        }
        if is_reference_decl(self.ast(), fd) {
            // A reference member holds its referent's address: flush any
            // deferred union checks on its enclosing object before loading it.
            let ops = std::mem::take(&mut self.pending_unions);
            self.flush_union_ops(ops);
            let a = self.reg();
            self.emit_at(Op::Load, ak::READ, &[a, q, fi.ty.0], e);
            return Place::Mem(a);
        }
        match fi.width {
            Some(w) => Place::Bits { p: q, bit: fi.bit, width: w },
            None => Place::Mem(q),
        }
    }

    /// The decayed array member `inner` (at `p`) a subscript of access
    /// `acc` steps within: tagged with the union members its chain
    /// designates (`compile/udesig.rs`), so the step stays in that member
    /// and not a sibling array over the same bytes (`u.b[0][1] = 7` of
    /// `union { int a[1]; int b[1][2]; }`, WP-3869). An `Addr` access
    /// tagged it already, as its member access did. When subscript `e` is
    /// the root, or on the object chain, of a glvalue that is only loaded
    /// or written by a discarded-value assignment or increment
    /// ([`Compiler::light_lv`]) its element lvalue never escapes and the
    /// tag only serves the element step, so only union levels where a
    /// sibling array's extent may differ are tagged (`tag_array_chain`,
    /// WP-3904). Any other subscript, whatever its access, keeps every
    /// level's tag, as its address would: the element lvalue of
    /// `int &r = ++u.b[1]` or `int &r = ++v.b[1].e` outlives the access.
    fn tag_array_base(&mut self, e: ExprId, inner: ExprId, p: u32, acc: Access) -> u32 {
        let m = skip_parens(self.ast(), inner);
        if acc == Access::Addr || self.node(m).kind() != ExprKind::MemberExpr {
            return p;
        }
        if self.light_lv == Some(e) {
            self.tag_array_chain(m, p)
        } else {
            self.tag_union_chain(m, p)
        }
    }

    /// `a = b` (scalar or trivially copyable aggregate); returns the place.
    fn assign(&mut self, e: ExprId) -> Place {
        let [a, b] = self.ast().exprs.operands(e);
        let ty = self.ety(a);
        if self.lanes(ty).is_some() {
            return self.vec_assign(e, ty);
        }
        if let Some(elem) = self.cx_elem(ty) {
            return self.cx_assign(e, elem);
        }
        if self.o.types.wide(ty).is_some() {
            return self.wide_assign(e, ty);
        }
        if self.o.types.is_aggregate(ty) {
            let src = self.lv_mem(b, Access::Read);
            let dstp = self.lv_mem(a, Access::Write);
            self.emit_at(Op::Copy, 0, &[dstp, src, ty.0], e);
            return Place::Mem(dstp);
        }
        // [expr.assign]/1: the right operand is sequenced first.
        let r = self.rv_copy(b);
        let saved = self.rmw_loc.replace(self.node(e).loc());
        let saved_ak = std::mem::replace(&mut self.rmw_ak, ak::ASSIGN);
        let (place, ops) = self.lv_defer(a, Access::Write);
        self.rmw_ak = saved_ak;
        self.rmw_loc = saved;
        self.volatile_glvalue(a, ak::ASSIGN, e);
        self.flush_union_ops(ops);
        self.store(place, r, ty, ak::ASSIGN, e);
        place
    }

    /// A modification `k` (at `e`) through glvalue `x` of volatile-qualified
    /// type traps, as a read does (`LValueToRValue`; clang
    /// `note_constexpr_access_volatile_type`, [expr.const]/10.8).
    /// An assignment whose left operand names a union member (clang
    /// `HandleUnionActiveMemberChange`) is checked there first, at the left
    /// operand's location.
    fn volatile_glvalue(&mut self, x: ExprId, k: u32, e: ExprId) {
        let q = self.node(x).ty();
        if q.quals_bits() & 2 != 0 {
            let msg = format!(
                "{} volatile-qualified type '{}' is not allowed in a constant expression",
                ak::verb(k),
                Oven::type_name(self.ast(), q)
            );
            let at = if k == ak::ASSIGN && self.names_union_member(x) { x } else { e };
            self.trap(at, &msg);
        }
    }

    /// Whether the member-access path of glvalue `x` (through `.`/`->`,
    /// array subscripts and derived-to-base conversions, but not
    /// parentheses, as clang walks it) names a union member.
    fn names_union_member(&mut self, x: ExprId) -> bool {
        let mut e = x;
        loop {
            let ast = self.ast();
            let n = *ast.exprs.get(e);
            match n.kind() {
                ExprKind::MemberExpr => {
                    let fd = ast.decls.get(ast.exprs.decl(e));
                    if fd.kind() != DeclKind::Field || is_reference_decl(ast, ast.exprs.decl(e)) {
                        return false;
                    }
                    let base = ExprId::new(n.a());
                    let bt = self.ty(ast.exprs.get(base).ty());
                    let rt = match self.kind(bt) {
                        TyKind::Ptr(p) if n.has(kiln_ast::expr::ExprFlags::ARROW) => p,
                        _ => bt,
                    };
                    if matches!(self.kind(rt), TyKind::Record { union: true, .. }) {
                        return true;
                    }
                    e = base;
                }
                ExprKind::ArraySubscriptExpr => e = ast.exprs.operands(e)[0],
                ExprKind::ImplicitCastExpr
                    if matches!(
                        ast.exprs.cast_kind(e),
                        CastKind::NoOp
                            | CastKind::DerivedToBase
                            | CastKind::UncheckedDerivedToBase
                            | CastKind::ArrayToPointerDecay
                    ) =>
                {
                    e = ast.exprs.operand(e);
                }
                _ => return false,
            }
        }
    }

    fn compound_assign(&mut self, e: ExprId) -> Place {
        if self.variably_modified(e) {
            return Place::Mem(self.reg());
        }
        let ast = self.ast();
        let n = *ast.exprs.get(e);
        let x = *ast.exprs.compound_assign(e);
        let op = ast.exprs.binary_op(e);
        let lhs = ExprId::new(n.a());
        let lty = self.ety(lhs);
        if self.lanes(lty).is_some() {
            return self.vec_compound_assign(e, lty);
        }
        if self.cx_elem(lty).is_some() || self.is_complex_expr(x.rhs) {
            return self.cx_compound_assign(e);
        }
        let ct = self.ty(x.result_ty);
        // `b += p` for a `bool b` (a pointer computation stored into a
        // non-pointer): clang's `ExprConstant` has no rule for it.
        if matches!(self.kind(ct), TyKind::Ptr(_)) && !matches!(self.kind(lty), TyKind::Ptr(_)) {
            self.trap(e, "subexpression not valid in a constant expression");
            return self.lv_rmw(lhs, e);
        }
        if self.o.types.wide(lty).is_some()
            || self.o.types.wide(ct).is_some()
            || self.is_wide_expr(x.rhs)
        {
            return self.wide_compound_assign(e);
        }
        let r = self.rv_copy(x.rhs);
        let place = self.lv_rmw(lhs, e);
        let ty = self.ety(lhs);
        let rty = self.ety(x.rhs);
        self.volatile_glvalue(lhs, ak::COMPOUND, e);
        let old = self.reg();
        self.load(place, ty, ak::COMPOUND, e, old);
        let new = self.reg();
        if let TyKind::Ptr(pointee) = self.kind(ty) {
            let (w, s) = int_of(self.kind(rty)).unwrap_or((64, true));
            let aux = int_aux(w as u8, s) | u32::from(op == BinaryOp::SubAssign) << 9;
            self.emit_ptr_add(aux, &[new, old, r, pointee.0], e);
        } else {
            let lt = self.ty(x.lhs_ty);
            let ct = self.ty(x.result_ty);
            let Some(iop) = int_op(op) else {
                unreachable!("every compound assignment operator has its opcode (`int_op`): {op:?}")
            };
            let shift = matches!(iop, Op::IShl | Op::IShr);
            let a = self.reg();
            self.convert(old, ty, lt, a, e);
            let b = if shift {
                r
            } else {
                let b = self.reg();
                self.convert(r, rty, ct, b, e);
                b
            };
            let a2 = if shift || lt == ct {
                a
            } else {
                let a2 = self.reg();
                self.convert(a, lt, ct, a2, e);
                a2
            };
            let res = self.reg();
            self.arith(iop, ct, rty, res, a2, b, e);
            self.convert(res, ct, ty, new, e);
        }
        self.store(place, new, ty, ak::COMPOUND, e);
        place
    }

    // ---- initialization ---------------------------------------------------

    /// Initializes the object of type `ty` at `p` from `e`.
    fn init(&mut self, e: ExprId, p: u32, ty: OTy) {
        let m = self.next.max(p + 1);
        self.next = m;
        self.init_inner(e, p, ty);
        self.next = m;
    }

    pub(super) fn init_inner(&mut self, e: ExprId, p: u32, ty: OTy) {
        if self.dependent_trap(e) {
            return;
        }
        if self.o.types.has_opaque(ty)
            && !matches!(
                self.ast().types.canonical_view(self.o.types.info(ty).q),
                TypeView::IncompleteArray(_)
            )
        {
            return self.trap(e, "");
        }
        let n = self.node(e);
        // An object of an invalid class (diagnosed, [class.mem]; its
        // layout is a placeholder) is never constructed: the evaluation
        // fails without a note (clang `HandleConstructorCall` and
        // `RecordExprEvaluator` on an invalid decl).
        if matches!(
            n.kind(),
            ExprKind::CXXConstructExpr
                | ExprKind::CXXTemporaryObjectExpr
                | ExprKind::InitListExpr
                | ExprKind::ImplicitValueInitExpr
        ) && is_invalid_record(self.ast(), n.ty())
        {
            return self.trap(e, "");
        }
        match n.kind() {
            // A valued immediate invocation is a leaf (WP-1140): a scalar
            // goes through `rv_inner`'s value below, an aggregate is
            // copied from its thawed value.
            ExprKind::ConstantExpr if let Some((cv, aggr)) = self.valued_leaf(e, ty) => {
                if aggr {
                    self.emit_note_rejected(self.ast().expr_eval_rejected(e));
                    return self.thaw_obj_init(e, cv, p, ty);
                }
            }
            ExprKind::ParenExpr | ExprKind::ConstantExpr => {
                let op = self.ast().exprs.operand(e);
                return self.init_inner(op, p, ty);
            }
            ExprKind::UnaryOperator if self.ast().exprs.unary_op(e) == UnaryOp::Extension => {
                let op = self.ast().exprs.operand(e);
                return self.init_inner(op, p, ty);
            }
            ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr
                if self.ast().exprs.selected_operand(e).is_some() =>
            {
                let op = self.ast().exprs.selected_operand(e).expect("guarded");
                return self.init_inner(op, p, ty);
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let op = self.ast().exprs.rewritten_semantic(e);
                return self.init_inner(op, p, ty);
            }
            ExprKind::PseudoObjectExpr => {
                let r = self.bind_pseudo(e, Access::Read);
                self.init_inner(r, p, ty);
                self.unbind_pseudo(e);
                return;
            }
            ExprKind::CXXDefaultArgExpr if default_arg_of(self.ast(), e).is_some() => {
                let d = default_arg_of(self.ast(), e).unwrap_or(e);
                let saved = self.enter_default_arg(e);
                self.init_inner(d, p, ty);
                self.srcloc = saved;
                return;
            }
            ExprKind::ImplicitValueInitExpr => {
                self.emit_at(Op::ZeroInit, 0, &[p, ty.0], e);
                return;
            }
            // A `throw` arm of a conditional whose other arm initializes
            // the object ([expr.cond]/2): the throw, nothing initialized
            // (WP-3845).
            ExprKind::CXXThrowExpr => return self.throw_expr(e),
            // `V()` of a vector type: zero lanes ([dcl.init.general]/9;
            // WP-1468).
            ExprKind::CXXScalarValueInitExpr if self.o.types.is_aggregate(ty) => {
                self.emit_at(Op::ZeroInit, 0, &[p, ty.0], e);
                return;
            }
            ExprKind::CompoundLiteralExpr if self.o.types.is_aggregate(ty) => {
                let init = self.ast().exprs.compound_literal_init(e);
                return self.init_inner(init, p, ty);
            }
            // A class-type or vector-type constant template argument named in a
            // substituted declaration (`A<T, []{}>` through an alias
            // template's deduction guide, WP-1519; vector NTTPs, WP-3896): its
            // replacement. A scalar one (a `_Complex` value) is evaluated as an
            // rvalue.
            ExprKind::SubstNonTypeTemplateParmExpr
                if self.ast().types.as_record(n.ty()).is_some() || self.lanes(ty).is_some() =>
            {
                let op = self.ast().exprs.subst_replacement(e);
                return self.init_inner(op, p, ty);
            }
            // Default-initialization by a trivial constructor performs no
            // initialization ([dcl.init.general]/7.1): the object stays
            // indeterminate.
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                self.construct(e, p, ty);
                return;
            }
            ExprKind::CXXInheritedCtorInitExpr => {
                self.inherited_ctor(e, p);
                return;
            }
            ExprKind::ExprWithCleanups => {
                let op = self.ast().exprs.operand(e);
                let open = self.open_ewc(e);
                self.init_inner(op, p, ty);
                self.close_ewc(open);
                return;
            }
            ExprKind::CXXBindTemporaryExpr => {
                let op = self.ast().exprs.operand(e);
                return self.init_inner(op, p, ty);
            }
            ExprKind::CXXDefaultInitExpr if self.default_init_of(e).is_some() => {
                let x = self.default_init_of(e).unwrap_or(e);
                let saved = self.enter_default_arg(e);
                self.init_inner(x, p, ty);
                self.srcloc = saved;
                return;
            }
            ExprKind::ArrayInitLoopExpr => {
                self.array_init_loop(e, p, ty);
                return;
            }
            ExprKind::BinaryOperator if self.ast().exprs.binary_op(e) == BinaryOp::Cmp => {
                self.three_way(e, p, ty);
                return;
            }
            ExprKind::CXXStdInitializerListExpr => {
                self.std_initializer_list(e, p, ty);
                return;
            }
            ExprKind::CXXParenListInitExpr => {
                let ast = self.ast();
                let inits: Vec<ExprId> =
                    ast.lists.iter::<ExprId>(ast.exprs.paren_list_inits(e)).collect();
                let filler = ast.exprs.paren_list_filler(e);
                let union_field = ast.exprs.paren_list_union_field(e);
                self.init_aggr(e, &inits, filler, union_field, p, ty);
                return;
            }
            _ => {}
        }
        if n.kind().is_cast() && self.ast().exprs.cast_kind(e) == CastKind::LValueToRValueBitCast {
            // The result may hold indeterminate bytes ([bit.cast]/2).
            let r = self.reg();
            self.bit_cast(e, r, Some(p));
            return;
        }
        if self.vec_op(e) && self.lanes(ty).is_some() {
            return self.vec_init(e, p, ty);
        }
        if self.cx_op(e) && self.cx_elem(ty).is_some() {
            return self.cx_init(e, p, ty);
        }
        if self.o.types.wide(ty).is_some() && self.wide_init(e, p, ty) {
            return;
        }
        if !self.o.types.is_aggregate(ty) {
            let addr = self.addr_int_target(e);
            let r = self.rv(e);
            self.addr_int_at = None;
            self.addr_int_ops.clear();
            let aux = u32::from(addr);
            self.emit_at(Op::InitStore, aux, &[p, r, ty.0], e);
            return;
        }
        match n.kind() {
            ExprKind::InitListExpr => self.init_list(e, p, ty),
            // [expr.prim.lambda.capture]/15: the closure's members are
            // direct-initialized from the captures, in order.
            ExprKind::LambdaExpr => {
                // C++14 [expr.const]/2.6 (C++11 /2): before C++17 evaluating a
                // lambda-expression is never constant, even discarded
                // (`([]{}, 0)`: GCC 16.1 rejects, clang 22 accepts it;
                // deviations.md); the note is clang `CheckLiteralType`'s,
                // the closure type being non-literal then (P0170R1). Sema
                // reports one written in a constant-evaluated context.
                // From C++14 clang lets the variable being initialized be
                // one (its `EvaluatingDecl` exception): a static
                // initialization ([basic.start.static]/3), as clang's.
                // WP-1666.
                // At C++11 clang's evaluation fails there too, but its code
                // generation still emits a closure without captures as a
                // constant (`ConstExprEmitter`): exempt that one as well.
                let year = self.b.cxx_year();
                let root = self.cur_fn.is_none()
                    && self.decl_lambda == Some(e)
                    && (year >= 2014 || self.ast().exprs.lambda(e).captures.is_empty());
                if year < 2017 && !root {
                    let ast = self.b.ast();
                    let q = ast.exprs.get(e).ty().without_quals();
                    // `(lambda at F:L:C)`, as clang prints it.
                    let t = match self.b.sources() {
                        Some(sm) => kiln_ast::types::print_type(
                            &ast.types,
                            &kiln_ast::dump::AstNames::with_sources(ast, sm),
                            q,
                            kiln_ast::types::PrintOptions::SUGARED,
                        ),
                        None => Oven::type_name(ast, q),
                    };
                    self.trap(
                        e,
                        &format!("non-literal type '{t}' cannot be used in a constant expression"),
                    );
                    return;
                }
                let ast = self.ast();
                // A captured variable length array bound (GNU extension)
                // is not a constant: clang's generic note at the lambda.
                let data = ast.exprs.lambda(e);
                if data.captures.iter().any(|c| c.kind == kiln_ast::lambda::CaptureKind::VlaBound) {
                    return self.throw_invalid(e);
                }
                let inits: Vec<ExprId> = ast
                    .exprs
                    .lambda(e)
                    .inits
                    .map(|l| ast.lists.iter::<ExprId>(l).collect())
                    .unwrap_or_default();
                self.init_aggr(e, &inits, None, None, p, ty);
            }
            ExprKind::StringLiteral => {
                let sty = self.ety(e);
                let s = self.ast().exprs.string_lit(e);
                let g = self.o.string_expr_index(e, s, sty);
                let r = self.reg();
                self.emit_at(Op::GlobalAddr, 0, &[r, g], e);
                if self.o.types.size(sty) < self.o.types.size(ty) {
                    self.emit_at(Op::ZeroInit, 0, &[p, ty.0], e);
                }
                let cty = if self.o.types.size(sty) <= self.o.types.size(ty) { sty } else { ty };
                self.emit_at(Op::Copy, 1, &[p, r, cty.0], e);
            }
            ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr
                if !n.value_category().is_glvalue() =>
            {
                self.call(e, Some(p));
            }
            ExprKind::CXXMemberCallExpr if !n.value_category().is_glvalue() => {
                self.member_call(e, Some(p));
            }
            ExprKind::ConditionalOperator => {
                let fold = self.bcp_fold_enter(ExprId::new(n.a()));
                let c = self.rv(ExprId::new(n.a()));
                let [t, f] = self.ast().exprs.cond_arms(e);
                let j = self.jmp_if(c, false);
                self.init(t, p, ty);
                let end = self.jmp();
                self.patch_here(j);
                self.init(f, p, ty);
                self.patch_here(end);
                self.bcp_fold_exit(fold);
            }
            // GNU `x ?: y` of class type: `x` is evaluated (a class
            // prvalue materialized) once, then converted to `bool`; the
            // chosen arm initializes the object ([expr.cond]).
            ExprKind::BinaryConditionalOperator => {
                let [common, cond, t, f] = self.bind_common(e, Access::Read);
                let c = self.rv(cond);
                let j = self.jmp_if(c, false);
                self.init(t, p, ty);
                let end = self.jmp();
                self.patch_here(j);
                self.init(f, p, ty);
                self.patch_here(end);
                self.opaque.remove(&common);
            }
            ExprKind::BinaryOperator if self.ast().exprs.binary_op(e) == BinaryOp::Comma => {
                let [a, b] = self.ast().exprs.operands(e);
                self.effect(a);
                self.init_inner(b, p, ty);
            }
            k if k.is_cast()
                && matches!(
                    self.ast().exprs.cast_kind(e),
                    CastKind::NoOp
                        | CastKind::LValueToRValue
                        | CastKind::UserDefinedConversion
                        | CastKind::ConstructorConversion
                        | CastKind::NonAtomicToAtomic
                        | CastKind::AtomicToNonAtomic
                ) =>
            {
                let op = self.ast().exprs.operand(e);
                // `_Atomic(T)` holds its `T` at the same address (layout in
                // "Types"): a class `T` converts to or from it by
                // initializing the `T` (clang's `_Atomic` extension;
                // libc++'s `__cxx_atomic_base_impl(T)`, WP-334). The
                // object initialized or copied is the operand's `T`; the
                // promoted tail of a wider `_Atomic(T)` stays padding.
                let kind = self.ast().exprs.cast_kind(e);
                let ty = if kind == CastKind::NonAtomicToAtomic { self.ety(op) } else { ty };
                if self.node(op).value_category().is_glvalue() {
                    // A vector or a complex value that initializes an object
                    // is read here.
                    let read = self.unsized_enter(op);
                    let src = self.lv_mem(op, Access::Read);
                    self.unsized_read(read, op);
                    self.emit_at(Op::Copy, 1, &[p, src, ty.0], e);
                } else {
                    self.init_inner(op, p, ty);
                }
            }
            ExprKind::StmtExpr => self.stmt_expr_to(e, None, Some((p, ty))),
            _ if n.value_category().is_glvalue() => {
                let src = self.lv_mem(e, Access::Read);
                self.emit_at(Op::Copy, 1, &[p, src, ty.0], e);
            }
            // A complex operand of GNU `x ?: y`, in the temporary that
            // `bind_source` made; unbound (sema folds a subexpression of the
            // `?:`), its source gives the value.
            ExprKind::OpaqueValueExpr if self.cx_elem(ty).is_some() => {
                match (self.opaque_of(e), self.ast().exprs.opaque_source(e)) {
                    (Some(Opaque::Lv(Place::Mem(src))), _) => {
                        self.emit_at(Op::Copy, 1, &[p, src, ty.0], e);
                    }
                    (None, Some(src)) => self.init_inner(src, p, ty),
                    _ => self.throw_invalid(e),
                }
            }
            // clang 22's `VectorExprEvaluator` has no case for an integer
            // vector's conversion to a `bool` vector (sema's clang 20+
            // `ICK_Boolean_Conversion` between vectors): the generic note.
            k if k.is_cast() && matches!(self.kind(ty), TyKind::BoolVec { .. }) => {
                self.throw_invalid(e);
            }
            // Forms clang's evaluator has no visitor for (`VAArgExpr`,
            // `AtomicExpr`, a designated initializer update, a
            // `ParenListExpr` kept for a dependent type's initializer), and
            // `co_await` / `co_yield` ([expr.const]/5.23): the generic note.
            ExprKind::VAArgExpr
            | ExprKind::AtomicExpr
            | ExprKind::DesignatedInitUpdateExpr
            | ExprKind::NoInitExpr
            | ExprKind::ParenListExpr
            | ExprKind::CoawaitExpr
            | ExprKind::CoyieldExpr => self.throw_invalid(e),
            // An erroneous expression was diagnosed when it was built: the
            // evaluation fails without a note (clang fails silently on an
            // expression that `containsErrors()`).
            ExprKind::RecoveryExpr => self.trap(e, ""),
            // C: an assignment's result is the left operand's new value, not
            // an lvalue (C23 6.5.17.1p3): the assignment, then a copy.
            ExprKind::BinaryOperator | ExprKind::CompoundAssignOperator
                if self.ast().exprs.binary_op(e).is_assignment() =>
            {
                let src = self.lv_mem(e, Access::Read);
                self.emit_at(Op::Copy, 1, &[p, src, ty.0], e);
            }
            ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr => {
                match self.ast().exprs.selected_operand(e) {
                    Some(x) => self.init_inner(x, p, ty),
                    None => unreachable!(
                        "only a dependent `__builtin_choose_expr` or `_Generic` has no selected operand, and a value-dependent expression is never compiled (`dependent_trap`)"
                    ),
                }
            }
            k => unreachable!(
                "`init_inner` reaches its kind match with a class, array, bool vector or wide `_BitInt` prvalue, not a {k:?}: a glvalue is copied (the arm above), a scalar or a vector or complex operation is evaluated before the match, a literal, a reference to a declaration or an arithmetic operator has no aggregate type, and the pack, splice and other dependent forms are built value-dependent only, never compiled (`dependent_trap`)"
            ),
        }
    }

    /// Records the step of the element of type `ty` (`len` bytes, `local`
    /// bytes into the list `tr` tracks) about to be initialized from `x`,
    /// and tracks `x` itself when it is a list initializing an aggregate
    /// element ([`Oven::ctor_steps`]).
    fn elem_step(
        &mut self,
        tr: Option<ElemTrack>,
        local: u64,
        ty: OTy,
        len: u64,
        x: Option<ExprId>,
    ) {
        let Some(t) = tr else { return };
        let off = t.off + local;
        let (Ok(o), Ok(n)) = (u32::try_from(off), u32::try_from(len)) else { return };
        let kind = self.kind(ty);
        let record = matches!(kind, TyKind::Record { .. });
        let mut cur = crate::CTOR_STEP_ELEM | t.field;
        if record {
            cur |= crate::CTOR_STEP_RECORD;
        }
        let pc = self.o.code.len() as u32;
        self.ctor_steps.push(crate::CtorStep { pc, cur, off: o, len: n });
        self.elem_track = x.and_then(|x| self.tracked_list(x, ty)).map(|list| ElemTrack {
            list,
            field: t.field,
            off,
        });
    }

    /// `x` when it is a list (or parenthesized list) aggregate-initializing
    /// a non-union class or an array of type `ty`.
    pub(crate) fn tracked_list(&self, x: ExprId, ty: OTy) -> Option<ExprId> {
        let ast = self.ast();
        let mut x = x;
        while matches!(
            ast.exprs.get(x).kind(),
            ExprKind::ParenExpr | ExprKind::ConstantExpr | ExprKind::ExprWithCleanups
        ) {
            x = ast.exprs.operand(x);
        }
        let list = matches!(
            ast.exprs.get(x).kind(),
            ExprKind::InitListExpr | ExprKind::CXXParenListInitExpr
        );
        let aggr =
            matches!(self.kind(ty), TyKind::Array { .. } | TyKind::Record { union: false, .. });
        (list && aggr).then_some(x)
    }

    fn init_list(&mut self, e: ExprId, p: u32, ty: OTy) {
        let ast = self.ast();
        let inits: Vec<ExprId> =
            ast.lists.get(ast.exprs.init_list_inits(e)).iter().map(|&x| ExprId::new(x)).collect();
        let extra = *ast.exprs.init_list(e);
        // A `_Complex` object's list of one element holds the whole value
        // (sema converts the element to the complex type), not the real
        // part; a list of two holds the parts.
        if let [x] = inits[..]
            && self.cx_elem(ty).is_some()
            && self.is_complex_expr(x)
        {
            return self.init_inner(x, p, ty);
        }
        self.init_aggr(e, &inits, extra.array_filler, extra.union_field, p, ty);
    }

    /// Aggregate initialization ([dcl.init.aggr]) of the object of type
    /// `ty` at `p` from the elements `inits` of list (or parenthesized
    /// list) `e`; `filler` initializes the remaining array elements,
    /// `union_field` names the union member initialized.
    fn init_aggr(
        &mut self,
        e: ExprId,
        inits: &[ExprId],
        filler: Option<ExprId>,
        union_field: Option<DeclId>,
        p: u32,
        ty: OTy,
    ) {
        let tr = self.elem_track.take_if(|t| t.list == e);
        // A complex value's list of one clause holds the whole value, converted
        // to the complex type; two clauses are its parts (clang
        // `ComplexExprEvaluator::VisitInitListExpr`).
        if let [x] = *inits
            && self.cx_elem(ty).is_some()
            && self.is_complex_expr(x)
        {
            return self.init_inner(x, p, ty);
        }
        match self.kind(ty) {
            TyKind::Array { elem, n } => {
                // An excess clause is left out of the initialization in C
                // (`Sema::excess_c`) and fails it in C++ (a `RecoveryExpr`
                // replaces the initializer, [dcl.init.aggr]/12); a GNU
                // flexible array member's elements are skipped by the
                // caller (`is_flexible_elements_init`).
                assert!(
                    inits.len() as u64 <= n,
                    "sema leaves no excess clause in an array's initializer list"
                );
                // A list of one string literal initializing a char array.
                if inits.len() == 1
                    && self.node(skip_parens(self.ast(), inits[0])).kind()
                        == ExprKind::StringLiteral
                {
                    let s = skip_parens(self.ast(), inits[0]);
                    self.init_inner(s, p, ty);
                    return;
                }
                let rest = n - inits.len() as u64;
                let zero_fill = rest > 0
                    && filler
                        .is_none_or(|f| self.node(f).kind() == ExprKind::ImplicitValueInitExpr);
                let es = self.o.types.size(elem);
                for (i, &x) in inits.iter().enumerate() {
                    let q = self.elem_ptr(p, i as u64 * es, e);
                    self.elem_step(tr, i as u64 * es, elem, es, Some(x));
                    self.init(x, q, elem);
                    self.elem_track = None;
                }
                // The remaining elements are value-initialized after the
                // listed ones ([dcl.init.aggr]/5, /7): an initializer
                // reading one of them reads an object outside its
                // lifetime (WP-1468).
                if zero_fill {
                    let q = self.elem_ptr(p, inits.len() as u64 * es, e);
                    let tail =
                        if inits.is_empty() { ty } else { self.o.types.array_of(elem, rest) };
                    self.emit_at(Op::ZeroInit, 0, &[q, tail.0], e);
                }
                if rest > 0
                    && !zero_fill
                    && let Some(f) = filler
                {
                    // A loop over the remaining elements.
                    self.elem_step(tr, inits.len() as u64 * es, elem, rest * es, None);
                    let k = self.reg();
                    let one = self.reg();
                    let lim = self.reg();
                    let c = self.reg();
                    self.konst(k, inits.len() as u128);
                    self.konst(one, 1);
                    self.konst(lim, u128::from(n));
                    let top = self.here();
                    self.emit(Op::ICmp, int_aux(64, false) | cmp::LT << 9, &[c, k, lim]);
                    let exit = self.jmp_if(c, false);
                    let q = self.reg();
                    self.emit_ptr_add(int_aux(64, false), &[q, p, k, elem.0], e);
                    self.init(f, q, elem);
                    self.emit(Op::IAdd, int_aux(64, false), &[k, k, one]);
                    let j = self.jmp();
                    self.patch(j, top);
                    self.patch_here(exit);
                }
            }
            TyKind::BoolVec { elem, n } => {
                // One bit per lane (`ty.rs`); the lanes not listed are
                // false.
                // Excess clauses are left out (C) or fail the
                // initialization (C++), as for an array; a vector clause
                // would concatenate its lanes, which only OpenCL allows
                // (sema rejects one: "cannot initialize ... with an lvalue
                // of type" a vector).
                assert!(
                    inits.len() as u64 <= n
                        && inits.iter().all(|&x| {
                            !self.is_vector_expr(x)
                                || self.node(x).deps().contains(kiln_ast::expr::ExprDeps::ERROR)
                        }),
                    "sema leaves no excess or vector clause in a vector's initializer list"
                );
                if (inits.len() as u64) < n {
                    self.emit_at(Op::ZeroInit, 0, &[p, ty.0], e);
                }
                for (i, &x) in inits.iter().enumerate() {
                    let r = self.rv(x);
                    let q = self.elem_ptr(p, i as u64 / 8, e);
                    let bw = (i % 8) as u32 | 1 << 8;
                    self.emit_at(Op::StoreBits, 1, &[q, r, elem.0, bw], x);
                }
            }
            TyKind::Record { union: true, .. } => {
                let fields = self.o.types.fields(ty).to_vec();
                let target = union_field.or_else(|| fields.first().map(|f| f.decl));
                let Some(idx) = target.and_then(|d| fields.iter().position(|f| f.decl == d)) else {
                    return;
                };
                self.emit_at(Op::SetActive, 1, &[p, idx as u32, ty.0], e);
                let fi = fields[idx];
                // GNU: the elements of an initialized flexible array
                // member lie past the union, as past a structure (below):
                // the code generator folds and emits them on their own
                // (WP-1547); the member is active and holds no byte of
                // the union (WP-1569).
                if let Some(&x) = inits.first()
                    && !self.is_default_init(x)
                    && self.is_flexible_elements_init(fi.decl, x)
                {
                    return;
                }
                if let Some(&x) = inits.first() {
                    // A default member initializer's `this` is the union
                    // being initialized ([class.mem.general]/11; WP-1468).
                    let saved = self.this_override;
                    if self.is_default_init(x) {
                        self.this_override = Some(p);
                    }
                    self.init_field(x, p, fi, e);
                    self.this_override = saved;
                } else {
                    let q = self.elem_ptr(p, fi.offset, e);
                    self.emit_at(Op::ZeroInit, 0, &[q, fi.ty.0], e);
                }
            }
            TyKind::Record { decl, .. } => {
                // The bases first, in declaration order ([dcl.init.aggr]/2).
                let ast = self.ast();
                let bases: Vec<QualType> =
                    ast.decls.bases(decl, &ast.lists).map(|b| b.ty).collect();
                let mut it = inits.iter();
                for bq in bases {
                    let bty = self.ty(bq);
                    let off = self.base_offset(ty, bty);
                    let m = self.next;
                    let q = self.elem_ptr(p, off, e);
                    let x = it.next().copied();
                    self.elem_step(tr, off, bty, self.o.types.size(bty), x);
                    match x {
                        Some(x) => self.init(x, q, bty),
                        None => {
                            self.emit_at(Op::ZeroInit, 0, &[q, bty.0], e);
                        }
                    }
                    self.elem_track = None;
                    self.next = m;
                }
                let fields = self.o.types.fields(ty).to_vec();
                for fi in fields {
                    let unnamed_bf = fi.width.is_some() && !self.has_name(fi.decl);
                    if unnamed_bf || fi.base {
                        continue;
                    }
                    // A default member initializer's `this` is the object
                    // being initialized ([class.mem.general]/11).
                    let x = match it.next() {
                        Some(&x) => Some((x, self.is_default_init(x))),
                        None => {
                            self.ast().decls.field(fi.decl).and_then(|f| f.init).map(|d| (d, true))
                        }
                    };
                    // GNU: the elements of an initialized flexible array
                    // member lie past the object; the code generator
                    // folds and emits them on their own (WP-1286).
                    if let Some((x, false)) = x
                        && self.is_flexible_elements_init(fi.decl, x)
                    {
                        continue;
                    }
                    self.elem_step(tr, fi.offset, fi.ty, self.o.types.size(fi.ty), x.map(|x| x.0));
                    if let Some((x, dflt)) = x {
                        let saved = self.this_override;
                        if dflt {
                            self.this_override = Some(p);
                        }
                        self.init_field(x, p, fi, e);
                        self.elem_track = None;
                        self.this_override = saved;
                    } else {
                        // [dcl.init.aggr]/5.3: copy-initialized from `{}`.
                        let q = self.elem_ptr(p, fi.offset, e);
                        match fi.width {
                            Some(w) if self.o.types.wide(fi.ty).is_some() => {
                                self.wide_field_init(None, q, fi.ty, (fi.bit, w), e);
                            }
                            Some(w) => {
                                let z = self.reg();
                                self.konst(z, 0);
                                self.emit_at(
                                    Op::StoreBits,
                                    1,
                                    &[q, z, fi.ty.0, fi.bit | w << 8],
                                    e,
                                );
                            }
                            None => {
                                self.emit_at(Op::ZeroInit, 0, &[q, fi.ty.0], e);
                            }
                        }
                    }
                }
            }
            TyKind::Opaque => self.trap(e, ""),
            TyKind::Void
            | TyKind::Bool
            | TyKind::Int { .. }
            | TyKind::Float(_)
            | TyKind::Ptr(_)
            | TyKind::NullPtr
            | TyKind::Func
            | TyKind::MemPtr { .. }
            | TyKind::Reflection
            | TyKind::WideInt { .. } => unreachable!(
                "aggregate initialization reaches only an array, a class or a bool vector: \
                 `init_inner` takes a list of another type through `rv` (scalars) or \
                 `wide_init` (wide `_BitInt`), sema builds a parenthesized list only for an \
                 aggregate ([dcl.init.general]/16.6.2.2), and a closure is a class"
            ),
        }
    }

    /// Whether `x` initializes the flexible array member `f` (of type
    /// `T[]`) with elements (an array of known bound; a GNU static
    /// initialization, Sema's `check_flexible_array_init`).
    fn is_flexible_elements_init(&self, f: DeclId, x: ExprId) -> bool {
        let ast = self.ast();
        ast.decls
            .get(f)
            .ty()
            .is_some_and(|q| matches!(ast.types.canonical_view(q), TypeView::IncompleteArray(_)))
            && matches!(
                ast.types.canonical_view(ast.exprs.get(x).ty()),
                TypeView::ConstantArray(c) if c.size > 0
            )
    }

    fn has_name(&self, d: DeclId) -> bool {
        let mut s = String::new();
        kiln_ast::dump::AstNames::new(self.ast()).write_name(d, &mut s);
        !s.is_empty()
    }

    /// A `std::initializer_list<E>` over its backing array
    /// ([dcl.init.list]/5): the first field points at the array, the
    /// second holds its length (libstdc++, libc++) or points past its end.
    /// Sema builds the expression only for a class of that layout
    /// (`Sema::std_initializer_list_layout_ok`, clang's
    /// `err_std_initializer_list_malformed` otherwise) over a `const E[N]`
    /// temporary.
    fn std_initializer_list(&mut self, e: ExprId, p: u32, ty: OTy) {
        const LAYOUT: &str = "sema builds a `CXXStdInitializerListExpr` only over a `const E[N]` \
                              temporary, for a class whose two fields are a `const E *` and a \
                              `const E *` or non-bit-field `std::size_t` \
                              (`Sema::std_initializer_list_layout_ok`)";
        let arr = self.ast().exprs.operand(e);
        let aty = self.ety(arr);
        if self.o.types.has_opaque(aty) || self.o.types.has_opaque(ty) {
            return self.trap(e, "");
        }
        let TyKind::Array { elem, n } = self.kind(aty) else { unreachable!("{LAYOUT}") };
        let &[f0, f1] = self.o.types.fields(ty) else { return self.trap(e, "") };
        let a = self.lv_mem(arr, Access::Addr);
        let q0 = self.elem_ptr(p, f0.offset, e);
        self.emit_at(Op::InitStore, 0, &[q0, a, f0.ty.0], e);
        let r = self.reg();
        match self.kind(f1.ty) {
            TyKind::Int { .. } => self.konst(r, u128::from(n)),
            TyKind::Ptr(_) => {
                let k = self.reg();
                self.konst(k, u128::from(n));
                self.emit_ptr_add(int_aux(64, false), &[r, a, k, elem.0], e);
            }
            TyKind::Void
            | TyKind::Bool
            | TyKind::Float(_)
            | TyKind::NullPtr
            | TyKind::Array { .. }
            | TyKind::BoolVec { .. }
            | TyKind::Record { .. }
            | TyKind::Func
            | TyKind::MemPtr { .. }
            | TyKind::Reflection
            | TyKind::WideInt { .. }
            | TyKind::Opaque => unreachable!("{LAYOUT}"),
        }
        let q1 = self.elem_ptr(p, f1.offset, e);
        self.emit_at(Op::InitStore, 0, &[q1, r, f1.ty.0], e);
    }

    /// `p + off` (bytes).
    fn elem_ptr(&mut self, p: u32, off: u64, e: ExprId) -> u32 {
        if off == 0 {
            return p;
        }
        let r = self.reg();
        self.emit_at(Op::Field, 0, &[r, p, off as u32], e);
        r
    }

    /// [expr.add]/4: clang 22 rejects binding a reference of type `rq`
    /// (in register `r`) to the object past the end (WP-948), for a
    /// variable or a data member (WP-1021); clang 19 and a parameter do
    /// not fail, though compat 19 still emits `Op::RefChk` with `aux = 1`
    /// so checked silent folds report `NON_CONSTANT_OP` against compat 22
    /// (WP-3772). clang notes the initializer's start (`arr[3]`).
    fn ref_chk(&mut self, r: u32, rq: QualType, init: ExprId) {
        let pq = self.b.ast().types.pointee(rq).unwrap_or(rq);
        let ty = self.ty(pq);
        let aux = u32::from(self.o.clang_compat < 22);
        let pc = self.emit(Op::RefChk, aux, &[r, ty.0]);
        let loc = self.begin(init);
        self.o.sites.push(Site { pc: pc as u32, loc, e: Some(init) });
    }

    fn init_field(&mut self, x: ExprId, p: u32, fi: crate::ty::FieldInfo, e: ExprId) {
        let q = self.elem_ptr(p, fi.offset, e);
        if is_reference_decl(self.ast(), fi.decl) {
            let r = self.reg();
            self.bind_ref(x, r);
            // A lambda's init-capture is not checked (clang 22).
            if self.ast().exprs.get(e).kind() != ExprKind::LambdaExpr {
                let rq = self.ast().decls.get(fi.decl).ty().unwrap_or(QualType::INT);
                self.ref_chk(r, rq, x);
            }
            self.emit_at(Op::InitStore, 0, &[q, r, fi.ty.0], x);
            return;
        }
        match fi.width {
            Some(w) if self.o.types.wide(fi.ty).is_some() => {
                self.wide_field_init(Some(x), q, fi.ty, (fi.bit, w), e);
            }
            Some(w) => {
                let r = self.rv(x);
                self.emit_at(Op::StoreBits, 1, &[q, r, fi.ty.0, fi.bit | w << 8], x);
            }
            None => self.init(x, q, fi.ty),
        }
    }

    // ---- effects and calls ------------------------------------------------

    /// Marks the left operand of discarded-value assignment `e` as
    /// [`Compiler::light_lv`]; returns the previous mark.
    fn discard_lhs(&mut self, e: ExprId) -> Option<ExprId> {
        let ast = self.ast();
        let a = skip_parens(ast, ExprId::new(ast.exprs.get(e).a()));
        self.light_lv.replace(a)
    }

    /// Passes [`Compiler::light_lv`] from `e` to its object `obj` (a `.`
    /// member access, base class cast, `.*` or the array a subscript
    /// steps within): `obj` is marked when `e` is, and unmarked
    /// otherwise. Returns the previous mark to restore.
    pub(super) fn pass_light(&mut self, e: ExprId, obj: ExprId) -> Option<ExprId> {
        let saved = self.light_lv;
        self.light_lv = if saved == Some(e) { Some(skip_parens(self.ast(), obj)) } else { None };
        saved
    }

    /// Evaluates `e` for its side effects.
    fn effect(&mut self, e: ExprId) {
        if self.skip_effects.contains(&e) || self.dependent_trap(e) {
            return;
        }
        let m = self.next;
        let n = self.node(e);
        let ty = self.ety(e);
        if self.vec_op(e) && self.lanes(ty).is_some() {
            self.vec_effect(e);
            self.next = m;
            return;
        }
        match n.kind() {
            ExprKind::CXXThrowExpr => self.throw_expr(e),
            ExprKind::StmtExpr => self.stmt_expr(e, None),
            ExprKind::ParenExpr => {
                let op = self.ast().exprs.operand(e);
                self.effect(op);
            }
            ExprKind::UnaryOperator if self.ast().exprs.unary_op(e) == UnaryOp::Extension => {
                let op = self.ast().exprs.operand(e);
                self.effect(op);
            }
            // An immediate invocation sema left unvalued: one nested in an
            // immediate-escalating function or lambda (P2564; the call is
            // part of the enclosing evaluation, [expr.const]/16), or one
            // evaluated with the enclosing initializer. Evaluated in place,
            // as `rv_inner` does for a value (spec/oven.md "Nested
            // immediate invocations").
            ExprKind::ConstantExpr if self.stored_value(e).is_none() => {
                let op = self.ast().exprs.operand(e);
                self.effect(op);
            }
            // A `void` immediate invocation sema evaluated on its own: its
            // side effects ended with that evaluation (it is a full
            // constant expression, [expr.const]/16).
            ExprKind::ConstantExpr if self.kind(ty) == TyKind::Void => {
                self.emit_note_rejected(self.ast().expr_eval_rejected(e));
            }
            // The empty list of `void{}` ([expr.type.conv]/2, CWG2351)
            // performs no initialization.
            ExprKind::InitListExpr if self.kind(ty) == TyKind::Void => {}
            ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr
                if self.ast().exprs.selected_operand(e).is_some() =>
            {
                let op = self.ast().exprs.selected_operand(e).expect("guarded");
                self.effect(op);
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let op = self.ast().exprs.rewritten_semantic(e);
                self.effect(op);
            }
            ExprKind::PseudoObjectExpr => {
                let r = self.bind_pseudo(e, Access::Read);
                self.effect(r);
                self.unbind_pseudo(e);
            }
            ExprKind::SubstNonTypeTemplateParmExpr => {
                let op = self.ast().exprs.subst_replacement(e);
                self.effect(op);
            }
            ExprKind::CompoundLiteralExpr => {
                let init = self.ast().exprs.compound_literal_init(e);
                self.effect(init);
            }
            ExprKind::CXXDefaultArgExpr if default_arg_of(self.ast(), e).is_some() => {
                let d = default_arg_of(self.ast(), e).unwrap_or(e);
                let saved = self.enter_default_arg(e);
                self.effect(d);
                self.srcloc = saved;
            }
            ExprKind::BinaryOperator => {
                let op = self.ast().exprs.binary_op(e);
                match op {
                    BinaryOp::Comma => {
                        // R-WALK: a comma fold of any shape, in order.
                        let mut work = vec![e];
                        while let Some(x) = work.pop() {
                            let ast = self.ast();
                            let x = skip_parens(ast, x);
                            if is_binary(ast, x, BinaryOp::Comma) {
                                let [a, b] = ast.exprs.operands(x);
                                work.push(b);
                                work.push(a);
                            } else {
                                self.effect(x);
                            }
                        }
                    }
                    BinaryOp::Assign => {
                        let saved = self.discard_lhs(e);
                        self.assign(e);
                        self.light_lv = saved;
                    }
                    _ if op.is_compound_assignment() => {
                        let saved = self.discard_lhs(e);
                        self.compound_assign(e);
                        self.light_lv = saved;
                    }
                    // A wide integer, or the comparison-category object
                    // of a discarded builtin `<=>` ([expr.spaceship]/4,
                    // [expr.context]/2): a temporary.
                    _ if self.o.types.wide(ty).is_some() || self.o.types.is_aggregate(ty) => {
                        let _ = self.materialize(e, ty);
                    }
                    _ => {
                        let r = self.reg();
                        self.rv_into(e, r);
                    }
                }
            }
            ExprKind::CompoundAssignOperator => {
                let saved = self.discard_lhs(e);
                self.compound_assign(e);
                self.light_lv = saved;
            }
            ExprKind::UnaryOperator if self.ast().exprs.unary_op(e).is_inc_dec() => {
                let op = self.ast().exprs.unary_op(e);
                let x = self.ast().exprs.operand(e);
                let saved = self.light_lv.replace(skip_parens(self.ast(), x));
                let place = self.lv_rmw(x, e);
                self.light_lv = saved;
                let xty = self.ety(x);
                self.inc_dec(place, xty, op, None, e);
            }
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr
                if !n.value_category().is_glvalue() =>
            {
                if self.o.types.is_aggregate(ty) {
                    // A discarded class prvalue: a temporary
                    // ([expr.context]/2), destroyed at the end of the
                    // full-expression.
                    let _ = self.materialize(e, ty);
                } else if n.kind() != ExprKind::CXXMemberCallExpr {
                    self.call(e, None);
                } else {
                    self.member_call(e, None);
                }
            }
            ExprKind::ExprWithCleanups => {
                let op = self.ast().exprs.operand(e);
                let open = self.open_ewc(e);
                self.effect(op);
                self.close_ewc(open);
            }
            ExprKind::ConditionalOperator => {
                let c = self.rv(ExprId::new(n.a()));
                let [t, f] = self.ast().exprs.cond_arms(e);
                let j = self.jmp_if(c, false);
                self.effect(t);
                let end = self.jmp();
                self.patch_here(j);
                self.effect(f);
                self.patch_here(end);
            }
            k if k.is_cast() && self.ast().exprs.cast_kind(e) == CastKind::ToVoid => {
                let op = self.ast().exprs.operand(e);
                self.effect(op);
            }
            _ if n.value_category().is_glvalue() => {
                // A discarded glvalue is evaluated, not read.
                let _ = self.lv(e, Access::Addr);
            }
            ExprKind::CXXDeleteExpr => self.delete_expr(e),
            // `void()` (an empty comma fold, [temp.variadic]/10) or a
            // discarded `T()`: no effect.
            ExprKind::CXXScalarValueInitExpr => {}
            _ if self.kind(ty) == TyKind::Void => match self.node(e).kind() {
                // A `co_await` / `co_yield` ([expr.const]/5.23), or an
                // atomic builtin clang's evaluator has no visitor for: the
                // generic note.
                ExprKind::CoawaitExpr
                | ExprKind::CoyieldExpr
                | ExprKind::AtomicExpr
                | ExprKind::VAArgExpr => self.throw_invalid(e),
                ExprKind::RecoveryExpr => self.trap(e, ""),
                k => unreachable!(
                    "a discarded void expression is a call, a cast to void, a conditional, comma, throw, delete or statement expression (their arms above), a coroutine or atomic operation, or erroneous, not a {k:?}"
                ),
            },
            _ if self.o.types.has_opaque(ty) => self.trap(e, ""),
            _ if self.o.types.is_aggregate(ty) => {
                let _ = self.materialize(e, ty);
            }
            _ => {
                let r = self.reg();
                self.rv_into(e, r);
            }
        }
        self.next = m;
    }

    /// Compiles call `e`; the scalar result is in the returned register.
    /// `sret`: the result object's address (aggregate results).
    /// Binds a reference to glvalue `init`: its address into `dst`.
    fn bind_ref(&mut self, init: ExprId, dst: u32) {
        let m = self.next.max(dst + 1);
        self.next = m;
        if let Some(&(_, p)) = self.bound_args.iter().find(|&&(a, _)| a == init) {
            self.emit(Op::Mov, 0, &[dst, p]);
        } else if self.node(init).value_category().is_glvalue() {
            let p = match self.lv(init, Access::Addr) {
                Place::Mem(p) => p,
                // A register local an argument of `std::min`/`max` names
                // under an lvalue-to-rvalue conversion (the scan's
                // `fast::minmax_args`): the call only reads it, so its
                // parameter binds to a copy (named by the variable).
                Place::Reg(r)
                    if self.node(fast::bare_lvalue(self.ast(), init)).kind()
                        == ExprKind::DeclRefExpr =>
                {
                    let x = fast::bare_lvalue(self.ast(), init);
                    let ty = self.ety(init);
                    let t = self.reg();
                    self.alloc(t, ty, Origin::Var(self.ast().exprs.decl(x)), false, init);
                    self.emit(Op::InitStore, 0, &[t, r, ty.0]);
                    t
                }
                _ => {
                    self.trap(init, "kiln: internal: the address of a register value was taken");
                    self.reg()
                }
            };
            if p != dst {
                self.emit(Op::Mov, 0, &[dst, p]);
            }
        } else {
            // A prvalue sema did not wrap in a `MaterializeTemporaryExpr`:
            // a temporary of the full-expression.
            let ty = self.ety(init);
            let p = if self.o.types.is_aggregate(ty) {
                self.materialize(init, ty)
            } else {
                let r = self.reg();
                self.alloc(r, ty, Origin::Temp(init), false, init);
                self.init(init, r, ty);
                r
            };
            self.emit(Op::Mov, 0, &[dst, p]);
        }
        self.next = m;
    }

    /// Which parameters of the function `callee` designates are references.
    fn ref_params(&self, callee: ExprId) -> Vec<bool> {
        let ast = self.ast();
        let mut q = ast.exprs.get(callee).ty();
        if let Some(p) = ast.types.pointee(q) {
            q = p;
        }
        ast.types
            .proto(q)
            .map(|p| ast.types.params(p).iter().map(|&t| ast.types.is_reference(t)).collect())
            .unwrap_or_default()
    }

    fn call(&mut self, e: ExprId, sret: Option<u32>) -> u32 {
        let ast = self.ast();
        let mut c0 = skip_parens(ast, ast.exprs.callee(e));
        while ast.exprs.get(c0).kind().is_cast()
            && matches!(
                ast.exprs.cast_kind(c0),
                CastKind::FunctionToPointerDecay | CastKind::BuiltinFnToFnPtr | CastKind::NoOp
            )
        {
            c0 = skip_parens(ast, ast.exprs.operand(c0));
        }
        let callee_rej = {
            let ast = self.b.ast();
            let k = ast.exprs.get(c0).kind();
            let mut rej = match k {
                ExprKind::DeclRefExpr => self.o.eval_rejected_decl_ref(ast, c0),
                ExprKind::MemberExpr => self.o.eval_rejected_member(ast, c0),
                _ => 0,
            };
            // Walk argument written types on every call when the AST carries
            // pre-evaluated compat-19 reliance flags (`h_int(z)`, `g(z)` where
            // `z` has written type `Z<via(5)>` canonicalized with `Z<5>`),
            // using `Oven::type_rej_cache` so each `TypeId` is walked at most
            // once (WP-3772).
            if ast.has_eval_rejected() {
                for &arg in ast.lists.get(ast.exprs.call_args(e)) {
                    rej |= self.o.eval_rejected_expr_arg(ast, ExprId::new(arg));
                }
            }
            rej
        };
        self.emit_note_rejected(callee_rej);
        let r = self.call_inner(e, sret);
        // `std::is_within_lifetime(&u.m)` (WP-418): the call's verdict and
        // its argument's union designators, which the parameter loses
        // (spec/oven.md "Builtins").
        let ast = self.ast();
        let callee = skip_parens(ast, ast.exprs.callee(e));
        let callee = if ast.exprs.get(callee).kind().is_cast() {
            skip_parens(ast, ast.exprs.operand(callee))
        } else {
            callee
        };
        if ast.exprs.get(callee).kind() == ExprKind::DeclRefExpr
            && let [x] = ast.lists.get(ast.exprs.call_args(e))[..]
            && is_std_function(ast, ast.exprs.decl(callee), "is_within_lifetime")
            && let Some(ok) = self.union_designators(ExprId::new(x), Some(r))
        {
            return ok;
        }
        r
    }

    fn call_inner(&mut self, e: ExprId, sret: Option<u32>) -> u32 {
        let ty = self.ety(e);
        let ast = self.ast();
        let callee = ast.exprs.callee(e);
        let args: Vec<ExprId> =
            ast.lists.get(ast.exprs.call_args(e)).iter().map(|&x| ExprId::new(x)).collect();
        // The direct callee, if any.
        let mut c = skip_parens(ast, callee);
        while ast.exprs.get(c).kind().is_cast()
            && matches!(
                ast.exprs.cast_kind(c),
                CastKind::FunctionToPointerDecay | CastKind::BuiltinFnToFnPtr | CastKind::NoOp
            )
        {
            c = skip_parens(ast, ast.exprs.operand(c));
        }
        // `p->~T()` on a scalar ([expr.prim.id.dtor]/2, [expr.call]/5):
        // the object expression is evaluated and the object's lifetime
        // ends ([basic.life]/1.4; tracked for `std::allocator` storage,
        // spec/oven.md "Transient allocation").
        if ast.exprs.get(c).kind() == ExprKind::CXXPseudoDestructorExpr {
            let (base, arrow, destroyed) = ast.exprs.pseudo_destructor(c);
            let p = if arrow { self.rv(base) } else { self.lv_mem(base, Access::Addr) };
            let t = self.ty(destroyed);
            let loc = self.begin(base);
            self.emit_site(Op::EndLife, 3, &[p, t.0], c, loc);
            return self.reg();
        }
        let direct = (ast.exprs.get(c).kind() == ExprKind::DeclRefExpr
            && ast.decls.get(ast.exprs.decl(c)).kind().is_function())
        .then(|| ast.exprs.decl(c));
        if let Some(d) = direct
            && let Some(
                b @ (kiln_ast::decl::builtin::IS_CONSTANT_EVALUATED
                | kiln_ast::decl::builtin::KILN_PLAINLY_CONSTANT_EVALUATED),
            ) = ast.decls.builtin_id(d)
        {
            let r = self.reg();
            // aux bit 1: `__kiln_plainly_constant_evaluated` (WP-473).
            let aux = if b == kiln_ast::decl::builtin::IS_CONSTANT_EVALUATED {
                u32::from(self.std_ice)
            } else {
                2
            };
            let pc = self.emit_at(Op::IsConstEval, aux, &[r], e);
            let loc = self.begin(e);
            if let Some(site) = self.o.sites.last_mut().filter(|x| x.pc == pc as u32) {
                site.loc = loc;
            }
            self.uses_cc = true;
            return r;
        }
        // A library wrapper of the evaluation context is the context, as
        // `if consteval` reads it: no call (spec/oven.md "Library fast
        // paths", WP-1864).
        if let Some(d) = direct
            && args.is_empty()
            && let Some(neg) = self.ice_wrapper(d)
        {
            let r = self.reg();
            self.emit(Op::IsConstEval, 16, &[r]);
            if neg {
                self.emit(Op::LNot, 0, &[r, r]);
            }
            return r;
        }
        // `std::uncaught_exceptions()` declared `constexpr` (P3068R6, a
        // library predating its rollback by P3842R2): the count of this
        // evaluation's uncaught exceptions ([except.uncaught]/1). C++26
        // as published has it non-`constexpr` (libc++ 19 and 22,
        // libstdc++ 14), so such a call is not constant (spec/oven.md
        // "Exceptions").
        if let Some(d) = direct
            && args.is_empty()
            && is_std_function(ast, d, "uncaught_exceptions")
            && ast
                .decls
                .function(ast.latest(d))
                .is_some_and(|f| f.spec.constexpr_kind() != ConstexprKind::None)
        {
            let r = self.reg();
            let loc = self.begin(e);
            self.emit_site(Op::Builtin, crate::kbc::bi::UNCAUGHT, &[r, r, r, r, 0, 0], e, loc);
            return r;
        }
        // `__builtin_addressof(x)`: the address of the lvalue `x`, as
        // `&x` without a user `operator&` ([specialized.addressof]).
        if let Some(d) = direct
            && ast.decls.builtin_id(d) == Some(kiln_ast::decl::builtin::ADDRESSOF)
            && let [x] = args[..]
        {
            let x0 = skip_parens(ast, x);
            let xty = self.ety(x0);
            if self.kind(xty) == TyKind::Func {
                return self.fn_lv(x0);
            }
            return self.lv_mem(x, Access::Addr);
        }
        // clang's standard-library builtins (`isStdBuiltin`; spec/oven.md
        // "Calls"): a `constexpr` `std::move`, `forward`, `forward_like`,
        // `move_if_noexcept`, `as_const`, `addressof` or `__addressof` is
        // its argument's lvalue (or address), evaluated without a call:
        // no frame, no step, no depth, as clang's `VisitCallExpr` does.
        // WP-1611: GCC's `__builtin_assoc_barrier` on a class operand is
        // a glvalue naming the operand's object, as `std::move` is.
        if let Some(d) = direct
            && let [x] = args[..]
            && (is_std_builtin(ast, d)
                || (ast.decls.builtin_id(d) == Some(kiln_ast::decl::builtin::ASSOC_BARRIER)
                    && ast.exprs.get(e).value_category().is_glvalue()))
        {
            let x0 = skip_parens(ast, x);
            let xty = self.ety(x0);
            if self.kind(xty) == TyKind::Func {
                return self.fn_lv(x0);
            }
            return self.lv_mem(x, Access::Addr);
        }
        // Library builtins (spec/oven.md "Builtins").
        if let Some(d) = direct
            && let Some(bid) = ast.decls.builtin_id(d).or_else(|| ast.decls.gnu_lib_twin(d))
            && let Some(r) = self.builtin_call(e, bid, &args)
        {
            return r;
        }
        // WP-940: a C library function clang's evaluator knows (clang
        // `VisitBuiltinCallExpr`'s `BIstrlen`, `BImemcmp`, `BIstrchr`,
        // `BImemcpy` cases) evaluates as its `__builtin_` twin after a
        // note that makes it no constant expression: a fold continues
        // past the note (`Op::Cce`), so codegen and `__builtin_constant_p`
        // fold `strlen("abc")` as clang does.
        if let Some(d) = direct
            && let Some(bid) = self
                .ast()
                .decls
                .lib_builtin(d)
                .filter(|&b| kiln_ast::decl::builtin::lib_evaluated(b))
        {
            let loc = self.begin(e);
            // clang `getQuotedName` of the library builtin.
            let name = kiln_ast::decl::builtin::info(bid)
                .and_then(|i| i.name.strip_prefix("__builtin_"))
                .unwrap_or_default();
            let msg =
                format!("non-constexpr function '{name}' cannot be used in a constant expression");
            if !self.b.is_c() {
                let t = self.trap_index(loc, msg);
                self.emit_loc(Op::Cce, cce::CHECK, &[0, 0, t], loc);
            }
            if let Some(r) = self.builtin_call(e, bid, &args) {
                return r;
            }
        }
        // Reflection intrinsics (WP-267 spike; spec/oven.md "Reflection
        // runtime"): recognized by the bridge, run natively.
        // A range argument read by iterating it (`Shape::Iter`, §3.5):
        // an ordinary call, of the body `ensure_body` gives the intrinsic.
        if let Some(d) = direct
            && let Some(op) = self.b.meta_intrinsic(d)
            && !self.meta_iterates(op, &args)
        {
            return self.meta_call(e, (op, d), &args, sret);
        }
        // `::operator new`/`::operator delete` (spec/oven.md "Transient
        // allocation": constant only in `std::allocator<T>::allocate` /
        // `deallocate`).
        if let Some(d) = direct
            && let Some(alloc) = new_delete::global_alloc_form(self.ast(), d)
        {
            return self.global_alloc_call(e, alloc, &args);
        }
        // An operator call whose callee is a member function: the first
        // argument is the object ([over.match.oper]/2, clang's
        // `EmitCXXOperatorMemberCallExpr`); for an explicit object member
        // function it is the (converted) first argument, as in a plain
        // call ([over.call.func]/3).
        let ast = self.ast();
        if let Some(md) = direct
            && ast.exprs.get(e).kind() == ExprKind::CXXOperatorCallExpr
            && ast.decls.get(md).kind() == DeclKind::CXXMethod
            && !ast.decls.function(md).is_some_and(|f| f.spec.has_explicit_object())
            && let Some((&obj, rest)) = args.split_first()
        {
            return self.method_call(e, c, md, obj, false, false, rest, sret);
        }
        // `obj.f()` naming a static member function: `obj` is evaluated,
        // then `f` called directly ([expr.ref]/7.1).
        let ast = self.ast();
        let direct = match direct {
            None if ast.exprs.get(c).kind() == ExprKind::MemberExpr
                && ast.decls.get(ast.exprs.decl(c)).kind().is_function() =>
            {
                let d = ast.exprs.decl(c);
                let obj = ast.exprs.operand(c);
                self.effect(obj);
                Some(d)
            }
            d => d,
        };
        let target = match direct {
            Some(d) => class::Callee::Direct(d),
            None => class::Callee::Ind(self.rv_copy(callee)),
        };
        let refs = self.ref_params(callee);
        // clang's `CallExpr::getExprLoc`: the begin of the callee (kiln's
        // `loc` of a call is its `(`).
        let loc = matches!(
            self.ast().exprs.get(e).kind(),
            ExprKind::CallExpr | ExprKind::CXXOperatorCallExpr
        )
        .then(|| self.begin(e));
        self.call_frame(e, target, ty, sret, None, &args, &refs, loc)
    }
}

/// Whether function `d` is `std::is_constant_evaluated` (clang's
/// `isInStdNamespace`: a function of that name in namespace `std` at
/// translation-unit scope, possibly through inline namespaces).
fn is_std_is_constant_evaluated(ast: &kiln_ast::Ast, d: DeclId) -> bool {
    is_std_function(ast, d, "is_constant_evaluated")
}

/// Whether function `d` is one of the standard functions clang evaluates
/// as a builtin (`isStdBuiltin`, `Builtins.td` `CxxLibBuiltin`; the shape
/// test of codegen's `is_std_builtin`): `std::move`, `move_if_noexcept`,
/// `forward`, `forward_like`, `as_const`, `addressof` or `__addressof`,
/// declared `constexpr`, with one non-variadic reference parameter and a
/// reference or pointer return to the same type up to qualifiers.
fn is_std_builtin(ast: &kiln_ast::Ast, d: DeclId) -> bool {
    const NAMES: [&str; 7] = [
        "move",
        "move_if_noexcept",
        "forward",
        "forward_like",
        "as_const",
        "addressof",
        "__addressof",
    ];
    if ast.decls.get(d).kind() != DeclKind::Function
        || !NAMES.iter().any(|n| is_std_function(ast, d, n))
        || !ast
            .decls
            .function(ast.latest(d))
            .is_some_and(|f| f.spec.constexpr_kind() != ConstexprKind::None)
    {
        return false;
    }
    let Some(fty) = ast.decls.get(d).ty() else { return false };
    let Some(p) = ast.types.proto(fty) else { return false };
    let [param] = ast.types.params(p) else { return false };
    if p.variadic() || !ast.types.is_reference(*param) {
        return false;
    }
    let ret = p.ret();
    (ast.types.is_reference(ret) || ast.types.is_pointer(ret))
        && match (ast.types.pointee(*param), ast.types.pointee(ret)) {
            (Some(a), Some(b)) => ast.types.same_unqualified(a, b),
            _ => false,
        }
}

/// Whether function `d` is named `name` in namespace `std` at
/// translation-unit scope, possibly through inline namespaces (clang's
/// `isInStdNamespace`).
pub(crate) fn is_std_function(ast: &kiln_ast::Ast, d: DeclId, name: &str) -> bool {
    let decls = &ast.decls;
    let named = |d: DeclId, n: &str| {
        decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == n)
    };
    if !named(d, name) {
        return false;
    }
    let mut ns = decls.get(d).ctx();
    while let Some(n) = ns
        && decls.namespace(n).is_some_and(kiln_ast::decl::NamespaceData::is_inline)
    {
        ns = decls.get(n).ctx();
    }
    ns.is_some_and(|n| {
        decls.get(n).kind() == DeclKind::Namespace
            && named(n, "std")
            && decls
                .get(n)
                .ctx()
                .is_some_and(|tu| decls.get(tu).kind() == DeclKind::TranslationUnit)
    })
}

/// Whether `d` is a variable of reference type.
/// Whether the initializer of non-reference variable `d` extends a
/// temporary to `d`'s lifetime ([class.temporary]/8, CWG3043: only an
/// enumerating expansion statement's element does). Its temporaries
/// sit under an `ExprWithCleanups`; any other initializer is not walked.
fn extends_temporaries(ast: &kiln_ast::Ast, d: DeclId) -> bool {
    let Some(init) = ast.decls.var(d).and_then(|v| v.init) else { return false };
    if ast.exprs.get(init).kind() != ExprKind::ExprWithCleanups {
        return false;
    }
    let mut work = vec![ast.exprs.operand(init)];
    while let Some(e) = work.pop() {
        match ast.exprs.get(e).kind() {
            ExprKind::MaterializeTemporaryExpr
                if ast.exprs.temporary_storage(e) == StorageDuration::Automatic =>
            {
                return true;
            }
            ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr => {
                work.extend(ast.exprs.default_arg_rewritten(e));
            }
            ExprKind::LambdaExpr | ExprKind::StmtExpr | ExprKind::ExprWithCleanups => {}
            _ => ast.exprs.children_into(e, &ast.lists, &mut work),
        }
    }
    false
}

fn is_reference_var(ast: &kiln_ast::Ast, d: DeclId) -> bool {
    is_reference_decl(ast, d)
}

/// Whether declaration `d` (a variable, parameter or field) has reference
/// type.
fn is_reference_decl(ast: &kiln_ast::Ast, d: DeclId) -> bool {
    ast.decls.get(d).ty().is_some_and(|t| ast.types.is_reference(t))
}

/// The `std::source_location::__impl` object of source-location values
/// `v` (`__builtin_source_location()`).
fn srcloc_object(v: &kiln_ast::expr::SourceLocValues) -> kiln_ast::ConstValueId {
    match v.location {
        Some(c) => c,
        None => unreachable!(
            "sema builds `__builtin_source_location()` only once it found a valid `std::source_location::__impl` (`std_source_location_impl`), and records its object with the values (`record_source_loc`)"
        ),
    }
}

/// The use whose source-location values the builtins being compiled
/// take ([`Compiler::srcloc`]; spec/oven.md, Builtins).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SrcLocScope {
    /// The `CXXDefaultArgExpr` / `CXXDefaultInitExpr` with the values.
    pub(crate) at: ExprId,
    /// The scope is an immediate invocation of that use's default
    /// argument evaluated for the use ([`Oven::fold_immediate_in`],
    /// [`Oven::evaluate_in`]) and no default argument was entered since:
    /// a builtin written in it keeps its own position (file, line,
    /// column) and takes the use's function (clang rebuilds the
    /// argument with the use's context, and evaluates the invocation
    /// without the use's `SourceLocExprScope`). Inside a default
    /// argument entered since, every value is the use's.
    pub(crate) own_pos: bool,
}

/// The expression a `CXXDefaultArgExpr` stands for: its parameter's
/// default argument, evaluated afresh at each call ([dcl.fct.default]/9).
fn default_arg_of(ast: &kiln_ast::Ast, e: ExprId) -> Option<ExprId> {
    ast.default_arg_expr(e)
}

impl Compiler<'_> {
    /// The stored value of immediate invocation `e`: its own, else, outside
    /// a use with source-location values, the one sema found for it at the
    /// uses of its default argument or default member initializer
    /// (`default_immediate_value`, read as codegen reads it): a trial fold
    /// through such a use reads it as a leaf instead of running the call
    /// again (WP-1171; spec/oven.md "Valued immediate invocations").
    fn stored_value(&self, e: ExprId) -> Option<kiln_ast::ConstValueId> {
        let x = &self.ast().exprs;
        x.constant_value(e).or_else(|| match self.srcloc {
            None => x.default_immediate_value(e),
            // The value sema found at that use (CWG 2631).
            Some(s) => x.use_immediate(s.at, e),
        })
    }

    /// Enters default argument (or default member initializer use) `e`:
    /// the source-location builtins in it
    /// take the values of this use unless an enclosing default argument
    /// already set them. Returns the scope to restore.
    fn enter_default_arg(&mut self, e: ExprId) -> Option<SrcLocScope> {
        let saved = self.srcloc;
        match saved {
            None if self.ast().exprs.source_loc_values(e).is_some() => {
                self.srcloc = Some(SrcLocScope { at: e, own_pos: false });
            }
            // A default argument used inside an immediate invocation of
            // the use's default argument: clang rebuilds it with the
            // outermost use's location and context
            // (`OutermostDeclarationWithDelayedImmediateInvocations`), so
            // its builtins take every value of that use.
            Some(s) if s.own_pos => self.srcloc = Some(SrcLocScope { own_pos: false, ..s }),
            _ => {}
        }
        saved
    }

    /// Whether an argument of a call of intrinsic `op` is a range read by
    /// iterating it ([`crate::Shape::Iter`]).
    fn meta_iterates(&mut self, op: crate::MetaOp, args: &[ExprId]) -> bool {
        args.iter().enumerate().any(|(i, &x)| {
            let q = self.ast().exprs.get(x).ty();
            matches!(self.b.meta_shape(op, Some(i), q), Ok(Some(crate::Shape::Iter)))
        })
    }

    /// A call of reflection intrinsic `op` (`bi::META`;
    /// spec/reflection.md §3): the arguments are evaluated in order into
    /// consecutive registers (a scalar or `info` argument by value, a
    /// class or array argument by address), whose first index and count
    /// are the builtin's raw `a`/`b` operands. A class-typed result is
    /// built in `sret` (or a temporary) through its recipe, and a
    /// `reflection_range` argument is read as a span (§3.5); a call that
    /// can throw `std::meta::exception` is followed by its throw (§8.2).
    /// Operand 3 is the call's `MetaSite` index + 1 (0: none).
    fn meta_call(
        &mut self,
        e: ExprId,
        (op, callee): (crate::MetaOp, DeclId),
        args: &[ExprId],
        sret: Option<u32>,
    ) -> u32 {
        use crate::meta::materialize::{ExcSite, MetaSite, Shape, recipe};
        assert!(
            args.len() <= crate::MAX_META_ARGS,
            "an intrinsic's declaration is not variadic and has at most MAX_META_ARGS parameters (sema's `meta_intrinsic_of`), and a call has one argument per parameter"
        );
        let mut site = MetaSite {
            e,
            callee,
            result: None,
            ranges: [None; crate::MAX_META_ARGS],
            packed: None,
            exc: None,
        };
        // The recipes, matched once per call site.
        let rty = self.ety(e);
        let is_class = |c: &Self, t: OTy| matches!(c.kind(t), TyKind::Record { .. });
        let mut bad = None;
        if is_class(self, rty) && !self.node(e).value_category().is_glvalue() {
            let q = self.ast().exprs.get(e).ty();
            match self.b.meta_shape(op, None, q) {
                Ok(Some(sh)) => match recipe(&self.o.types, rty, sh) {
                    Ok(rc) => site.result = Some(rc),
                    Err(why) => bad = Some((e, q, why)),
                },
                Ok(None) => bad = Some((e, q, "is not a result kiln materializes".into())),
                Err(why) => bad = Some((e, q, why)),
            }
        }
        for (i, &x) in args.iter().enumerate() {
            // Every argument is asked: a range parameter may be given a
            // built-in array, or a value that is no range at all.
            let xt = self.ety(x);
            if bad.is_some() {
                continue;
            }
            let q = self.ast().exprs.get(x).ty();
            match self.b.meta_shape(op, Some(i), q) {
                Ok(Some(sh)) => match recipe(&self.o.types, xt, sh) {
                    Ok(rc) => {
                        site.ranges[i] = Some(rc);
                        if sh == Shape::Elems
                            && let Some(v) = self.b.meta_packed_elem(x)
                        {
                            site.packed = Some(self.ty(v));
                        }
                        if sh == Shape::Range {
                            self.o.meta.info_ty = self.o.meta.info_ty.or(match rc {
                                crate::meta::materialize::Recipe::Vector { elem, .. }
                                | crate::meta::materialize::Recipe::Inline { elem, .. } => {
                                    Some(elem).filter(|&t| self.kind(t) == TyKind::Reflection)
                                }
                                crate::meta::materialize::Recipe::Span { ptr, .. } => {
                                    match self.kind(ptr.ty) {
                                        TyKind::Ptr(t) => Some(t),
                                        _ => None,
                                    }
                                }
                                _ => None,
                            });
                        }
                    }
                    Err(why) => bad = Some((x, q, why)),
                },
                Ok(None) => {}
                Err(why) => bad = Some((x, q, why)),
            }
        }
        if let Some((at, q, why)) = bad {
            let t = Oven::type_name(self.ast(), q);
            let msg = format!("'{t}' cannot be used by '{}': it {why}", op.display());
            self.trap(at, &msg);
            return self.reg();
        }
        let n = args.len() as u32;
        let base = self.next;
        self.next += n;
        self.max = self.max.max(self.next);
        let mut t1 = 0;
        // `reflect_object(T&)`'s and `reflect_function(T&)`'s reference
        // parameter is given its argument's address (WP-479; a class or
        // array argument is passed by address anyway).
        let value_op = matches!(op, crate::MetaOp::Value(_));
        let by_addr = matches!(
            op,
            crate::MetaOp::Value(crate::ValueOp::ReflectObject | crate::ValueOp::ReflectFunction)
        );
        let refs: Vec<bool> = if by_addr {
            let ast = self.ast();
            let fty = ast.decls.get(callee).ty();
            fty.and_then(|q| ast.types.proto(q))
                .map(|p| ast.types.params(p).iter().map(|&t| ast.types.is_reference(t)).collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        for (i, &x) in args.iter().enumerate() {
            let slot = base + i as u32;
            let xt = self.ety(x);
            let by_ref = refs.get(i).copied().unwrap_or(false)
                && self.ast().exprs.get(x).value_category().is_glvalue();
            if by_ref && !matches!(self.kind(xt), TyKind::Record { .. } | TyKind::Array { .. }) {
                let r = match self.lv(x, Access::Addr) {
                    Place::Mem(p) => p,
                    _ => {
                        // A register local has no address: it is no
                        // object of static storage duration either.
                        let r = self.reg();
                        self.konst(r, 0);
                        r
                    }
                };
                self.emit(Op::Mov, 0, &[slot, r]);
                continue;
            }
            match self.kind(xt) {
                TyKind::Record { .. } | TyKind::Array { .. } => {
                    let glvalue = self.ast().exprs.get(x).value_category().is_glvalue();
                    let r = if glvalue {
                        self.lv_mem(x, Access::Addr)
                    } else {
                        self.materialize(x, xt)
                    };
                    self.emit(Op::Mov, 0, &[slot, r]);
                }
                // A wide `_BitInt` (`reflect_constant(x)` of one) is given
                // the address of its value, as `Oven::meta_freeze` reads
                // it (WP-1743).
                _ if self.o.types.wide(xt).is_some() => {
                    let r = self.wide_place(x);
                    self.emit(Op::Mov, 0, &[slot, r]);
                }
                // A value op's `const T&` parameter bound to a scalar
                // glvalue (`reflect_constant(x)`) is given its value.
                _ if value_op && self.ast().exprs.get(x).value_category().is_glvalue() => {
                    if let TyKind::Ptr(ct) = self.kind(xt) {
                        t1 = ct.0;
                    }
                    let p = self.lv(x, Access::Read);
                    self.load(p, xt, ak::READ, x, slot);
                }
                TyKind::Ptr(ct) => {
                    t1 = ct.0;
                    self.rv_into(x, slot);
                }
                _ => self.rv_into(x, slot),
            }
        }
        let dst = self.reg();
        if site.result.is_some() {
            match sret {
                Some(p) => {
                    self.emit(Op::Mov, 0, &[dst, p]);
                }
                None => self.alloc(dst, rty, Origin::Temp(e), false, e),
            }
        }
        let exc = if self.b.cxx26() { self.b.meta_exception() } else { None };
        let exc = exc.and_then(|x| {
            let (wt, at) = (self.ty(x.what), self.ty(x.at));
            let what = recipe(&self.o.types, wt, Shape::Str).ok()?;
            let at_rc = recipe(&self.o.types, at, Shape::SrcLoc).ok()?;
            Some((x, wt, at, what, at_rc))
        });
        if let Some((_, _, _, what, at)) = exc {
            let flag = self.reg();
            self.konst(flag, 0);
            site.exc = Some(ExcSite { flag, what, at });
        }
        let idx = if value_op
            || site.result.is_some()
            || site.exc.is_some()
            || site.ranges.iter().any(Option::is_some)
        {
            self.o.meta.sites.push(site);
            self.o.meta.sites.len() as u32
        } else {
            0
        };
        let t2 = rty.0;
        let loc = self.begin(e);
        self.emit_site(
            Op::Builtin,
            crate::kbc::bi::META | op.code() << 8,
            &[dst, base, n, idx, t1, t2],
            e,
            loc,
        );
        if let (Some((x, wt, at, _, _)), Some(xs)) = (exc, site.exc) {
            self.meta_throw_block(e, (x, wt, at), xs.flag, idx, loc);
        }
        dst
    }

    /// The throw of the `std::meta::exception` a failing intrinsic call
    /// `e` (site `idx`) raises, run when its `flag` register is set
    /// (spec/reflection.md §8.2): the exception object is constructed by
    /// `ctor` from the message, `^^fn` and location `bi::META_EXC` fills
    /// in, then thrown as by a throw-expression.
    fn meta_throw_block(
        &mut self,
        e: ExprId,
        (x, wt, at): (crate::ExcCtor, OTy, OTy),
        flag: u32,
        idx: u32,
        loc: Loc,
    ) {
        use crate::kbc::NO_DTOR;
        use crate::vm::exc::EXC_FREE;
        let skip = self.jmp_if(flag, false);
        let m = self.next;
        let ty = self.ty(x.class);
        let obj = self.reg();
        let oi = self.o.push_origin(Origin::Heap(e, 0));
        self.emit_site(Op::New, 0, &[obj, ty.0, obj, oi, 0], e, loc);
        self.emit_loc(Op::PushCleanup, 4, &[obj, EXC_FREE, ty.0], loc);
        let base = self.next;
        for _ in 0..4 {
            self.reg();
        }
        self.emit(Op::Mov, 0, &[base, obj]);
        self.alloc(base + 1, wt, Origin::Temp(e), false, e);
        self.alloc(base + 3, at, Origin::Temp(e), false, e);
        self.emit_site(
            Op::Builtin,
            crate::kbc::bi::META_EXC,
            &[base + 2, base + 1, base + 3, idx, 0, 0],
            e,
            loc,
        );
        let f = self.o.func_index(self.b.ast(), x.ctor);
        self.emit_at(Op::Call, 0, &[f, base], e);
        let dtor = self.dtor_of(ty).unwrap_or(NO_DTOR);
        self.emit_site(Op::Throw, 0, &[obj, ty.0, dtor], e, loc);
        self.next = m;
        self.patch_here(skip);
    }

    /// `__builtin_LINE()` and the other source-location builtins
    /// ([support.srcloc.cons]): the values sema recorded for the
    /// expression, or for the default argument use enclosing it.
    fn source_loc(&mut self, e: ExprId, dst: u32) {
        use kiln_ast::expr::SourceLocKind as K;
        let ast = self.ast();
        let kind = ast.exprs.source_loc_kind(e);
        let (key, own) = match self.srcloc {
            None => (e, None),
            Some(s) if s.own_pos => (s.at, Some(e)),
            Some(s) => (s.at, None),
        };
        let Some(v) = ast.exprs.source_loc_values(key).copied() else {
            unreachable!(
                "sema records the values of a source-location builtin where it builds one (`act_on_source_loc_expr`, `image_source_loc_use`), and `enter_default_arg` keys a default argument use only when sema recorded values for it"
            )
        };
        // Written directly in an immediate invocation evaluated for use
        // `key` ([`SrcLocScope::own_pos`]): the builtin's own position,
        // the use's function. Its own file name is the use's string when
        // the contents agree (one maker, the use's context).
        let mine = own.and_then(|o| ast.exprs.source_loc_values(o).copied());
        let same = |a: kiln_ast::ConstValueId, b: kiln_ast::ConstValueId| {
            let lit = |x| match ast.consts.scalar(x) {
                Some(Scalar::Pointer { base: PtrBase::StringLit { lit, .. }, .. }) => Some(lit),
                _ => None,
            };
            lit(a).is_some_and(|l| lit(b) == Some(l))
        };
        let cv = match (kind, mine) {
            (K::Line, Some(m)) => return self.konst(dst, u128::from(m.line)),
            (K::Column, Some(m)) => return self.konst(dst, u128::from(m.column)),
            (K::Line, None) => return self.konst(dst, u128::from(v.line)),
            (K::Column, None) => return self.konst(dst, u128::from(v.column)),
            (K::File, Some(m)) if !same(m.file, v.file) => m.file,
            (K::FileName, Some(m)) if !same(m.file_name, v.file_name) => m.file_name,
            (K::File, _) => v.file,
            (K::FileName, _) => v.file_name,
            (K::Function, _) => v.function,
            (K::SourceLocStruct, Some(_)) => {
                let o = own.unwrap_or(e);
                match self.b.srcloc_object_at(o, key) {
                    Some(c) => c,
                    None => srcloc_object(&v),
                }
            }
            (K::SourceLocStruct, None) => srcloc_object(&v),
        };
        let ty = self.ety(e);
        let raw = kiln_ast::RawId::raw(cv);
        let loc = self.begin(e);
        self.emit_site(
            Op::Builtin,
            crate::kbc::bi::THAW_PTR,
            &[dst, dst, dst, dst, raw, ty.0],
            e,
            loc,
        );
    }

    /// The stored value of immediate invocation `e` initializing an
    /// object of type `ty`, when it is used as a leaf (WP-1140; spec/oven.md
    /// "Valued immediate invocations"): `(cv, true)` for a class object
    /// copied from its thawed value, `(cv, false)` for a scalar
    /// `rv_inner` reads. A value is stored only once the invocation has
    /// been evaluated successfully, so it is final. `None` (the call is
    /// evaluated again): a glvalue, a vector, complex or wide integer, and
    /// a class with a `mutable` member (its thawed copy is not readable,
    /// [expr.const]/5.9) or a virtual table pointer.
    fn valued_leaf(&self, e: ExprId, ty: OTy) -> Option<(kiln_ast::ConstValueId, bool)> {
        let ast = self.ast();
        if self.node(e).value_category().is_glvalue() {
            return None;
        }
        let cv = self.stored_value(e)?;
        if let Some(s) = ast.consts.scalar(cv) {
            let ok = (scalar_bits(&s).is_some() || matches!(s, Scalar::Pointer { .. }))
                && !self.o.types.is_aggregate(ty)
                && self.o.types.wide(ty).is_none()
                && self.lanes(ty).is_none()
                && self.cx_elem(ty).is_none();
            return ok.then_some((cv, false));
        }
        let info = self.o.types.info(ty);
        (ast.consts.aggregate(cv).is_some()
            && (matches!(info.kind, TyKind::Record { .. }) || self.lanes(ty).is_some())
            && !info.has_mutable
            && !info.has_vptr)
            .then_some((cv, true))
    }

    /// Initializes the object of type `ty` at `p` from the stored value
    /// `cv` of immediate invocation `e`: a copy of its thawed static object
    /// ([`Self::valued_leaf`]).
    fn thaw_obj_init(&mut self, e: ExprId, cv: kiln_ast::ConstValueId, p: u32, ty: OTy) {
        let r = self.reg();
        let raw = kiln_ast::RawId::raw(cv);
        let loc = self.begin(e);
        self.emit_site(Op::Builtin, crate::kbc::bi::THAW_OBJ, &[r, r, r, r, raw, ty.0], e, loc);
        self.emit_at(Op::Copy, 1, &[p, r, ty.0], e);
    }
}

/// Whether `q` is a variable length array, or an array of them (GNU
/// extension; clang `VariableArrayType`).
pub(crate) fn is_vla(ast: &kiln_ast::Ast, q: QualType) -> bool {
    let mut q = q;
    loop {
        match ast.types.canonical_view(q) {
            TypeView::VariableArray { .. } => return true,
            TypeView::ConstantArray(a) => q = a.elem,
            _ => return false,
        }
    }
}

/// Whether `e` is type- or value-dependent and not erroneous
/// ([temp.dep.expr], [temp.dep.constexpr]): it has no value until its
/// template is instantiated. `value::eval_at` refuses such a root, but a
/// body the Oven compiles can still hold one: the call operator of a
/// closure type clang makes never dependent though its body names an
/// open template parameter (a lambda in a default template argument,
/// `Sema::substituted_lambda_never_dependent`). Its evaluation fails
/// without a note, as clang's does (`EvaluateCond`,
/// `EvaluateDependentExpr`; WP-3845).
fn is_dependent_valid(ast: &kiln_ast::Ast, e: ExprId) -> bool {
    use kiln_ast::expr::ExprDeps;
    let deps = ast.exprs.get(e).deps();
    deps.intersects(ExprDeps::TYPE.with(ExprDeps::VALUE)) && !deps.contains(ExprDeps::ERROR)
}

/// Whether `q` (or its array element type) is a class whose definition
/// is invalid ([class.mem]): its layout is clang's size-1 placeholder.
fn is_invalid_record(ast: &kiln_ast::Ast, mut q: QualType) -> bool {
    while let Some(e) = ast.types.element(q) {
        q = e;
    }
    ast.types
        .as_record(q)
        .and_then(|r| ast.definition(r))
        .is_some_and(|d| ast.decls.get(d).has(kiln_ast::decl::DeclFlags::INVALID))
}
