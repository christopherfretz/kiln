//! The constant-folding prepass (spec/codegen.md §3).
//!
//! clang's code generator asks the constant evaluator about individual
//! expressions while it emits IR (`ConstantFoldsToSimpleInteger`,
//! `tryEmitAsConstant`, `ConstantEmitter::tryEmitForInitializer`). Kiln's
//! evaluator (the Oven) needs `&mut Ast` while code generation holds the
//! AST shared, so every expression codegen may ask about is folded up
//! front, through the TU's own Oven (shared bytecode and memo), and the
//! answers are kept in [`Folds`].

use std::cell::RefCell;

use kiln_abi::{LayoutReads, Target};
use kiln_ast::consts::ConstStore;
use kiln_ast::decl::{DeclFlags, DeclKind, TlsKind, VarStorage};
use kiln_ast::expr::{BinaryOp, CastKind, ExprFlags, ExprKind, UnaryOp};
use kiln_ast::static_init::{StaticDestruction, StaticInit};
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::{RecordLayout, TypeFlags, TypeView};
use kiln_ast::{Ast, ConstValueId, DeclId, ExprId, QualType, StmtId};
use kiln_diag::Diag;
use kiln_oven::{Oven, SemaBridge, StaticInitEval, Subobject, SubobjectId};
use kiln_source::fx::{FxHashMap, FxHashSet};

/// The folded values of the expressions codegen may ask about.
#[derive(Debug, Default)]
pub(crate) struct Folds {
    /// Expression → value, for every candidate that folded.
    expr: FxHashMap<ExprId, ConstValueId>,
    /// The value of a variable's initializer, by first declaration, where
    /// variables share one initializer (the instantiations of a template's
    /// static local or static data member with a non-dependent one) and
    /// their answers differ: each is initialized where it is declared, so
    /// one can be constant and another not (WP-5584). `expr` has no value
    /// for such an initializer. Read with [`Folds::get_var`].
    var: FxHashMap<DeclId, Option<ConstValueId>>,
    /// The values of the immediate invocations inside default arguments,
    /// per use: (invocation, the enclosing default argument use whose
    /// source-location values apply, as [`crate::module`]'s `srcloc`).
    imm: FxHashMap<(ExprId, Option<ExprId>), ConstValueId>,
    /// The variables (first declarations) whose type has a non-trivial
    /// destructor but which have constant destruction ([expr.const]/7):
    /// they need no destructor call (clang `VarDecl::needsDestruction`
    /// is `DK_none` once `evaluateDestruction` succeeded).
    const_destroyed: FxHashSet<DeclId>,
    /// WP-808: the object sizes of the `pass_object_size(t)` arguments
    /// that fold (clang `Expr::tryEvaluateObjectSize`), by (argument,
    /// `t`).
    obj_size: FxHashMap<(ExprId, u32), u64>,
    /// WP-5556: the expressions inside a default argument or default
    /// member initializer that hold a source-location builtin (or a use
    /// with source-location values). `expr` has the value of those that
    /// are candidates at the place they are written in, `uses` the one in
    /// a use.
    pub located: FxHashSet<ExprId>,
    /// The values of the `located` candidates per use: (expression, the
    /// use whose source-location values apply).
    uses: FxHashMap<(ExprId, ExprId), ConstValueId>,
    /// The classes whose layout each fold read, while a recording runs
    /// (`CodegenOptions::record_touched`). The pre-pass folds the bodies
    /// of functions that are never emitted too, so a read counts only for
    /// the code that asks for the fold: every answer of this type, `None`
    /// too, notes them again there.
    reads: Option<Box<FoldReads>>,
}

/// What each fold read ([`Folds::reads`]).
#[derive(Debug, Default)]
struct FoldReads {
    /// By the expression folded, all its uses together.
    expr: FxHashMap<ExprId, Vec<DeclId>>,
    /// By the variable (first declaration) whose destruction was
    /// evaluated.
    destruction: FxHashMap<DeclId, Vec<DeclId>>,
    /// What was read to decide whether a variable (first declaration)
    /// needs code, outside of every function. It counts when the module
    /// has the variable ([`Folds::note_decided`]).
    decided: RefCell<FxHashMap<DeclId, FxHashSet<DeclId>>>,
}

impl FoldReads {
    fn decide(&self, first: DeclId, classes: Option<&Vec<DeclId>>) {
        self.decided.borrow_mut().entry(first).or_default().extend(classes.into_iter().flatten());
    }
}

impl Folds {
    /// The folded value of `e`, if it is a candidate that folded.
    pub fn get(&self, e: ExprId) -> Option<ConstValueId> {
        self.note(e);
        self.expr.get(&e).copied()
    }

    /// The value of the immediate invocation `e` in the default argument
    /// use `at` (`None`: outside of one).
    pub fn immediate(&self, e: ExprId, at: Option<ExprId>) -> Option<ConstValueId> {
        self.note(e);
        self.imm.get(&(e, at)).copied()
    }

    /// The object size, of kind `t`, of the `pass_object_size` argument
    /// `a`, if it folded.
    pub fn object_size(&self, a: ExprId, t: u32) -> Option<u64> {
        self.note(a);
        self.obj_size.get(&(a, t)).copied()
    }

    /// Whether the variable `first` (its first declaration), whose type
    /// has a non-trivial destructor, has constant destruction.
    pub fn is_const_destroyed(&self, first: DeclId) -> bool {
        if let Some(reads) = &self.reads {
            let classes = reads.destruction.get(&first);
            if LayoutReads::reader().is_some() {
                LayoutReads::note(classes.map_or(&[], Vec::as_slice));
            } else {
                reads.decide(first, classes);
            }
        }
        self.const_destroyed.contains(&first)
    }

    /// Whether the initializer `e` of variable `d` needs code, asked to
    /// decide whether an unused `d` is emitted at all.
    pub fn needs_code(&self, ast: &Ast, d: DeclId, e: ExprId) -> bool {
        if let Some(reads) = &self.reads {
            reads.decide(ast.first(d), reads.expr.get(&e));
        }
        self.var_value(ast, d, e).is_none()
    }

    /// Notes what was read to decide on the variables that `emitted` says
    /// the module has.
    pub fn note_decided(&self, emitted: impl Fn(DeclId) -> bool) {
        let Some(reads) = &self.reads else { return };
        for (_, classes) in reads.decided.borrow().iter().filter(|(d, _)| emitted(**d)) {
            for &c in classes {
                LayoutReads::note(&[c]);
            }
        }
    }

    fn var_value(&self, ast: &Ast, d: DeclId, e: ExprId) -> Option<ConstValueId> {
        if !self.var.is_empty()
            && let Some(&v) = self.var.get(&ast.first(d))
        {
            return v;
        }
        self.expr.get(&e).copied()
    }

    /// The code that asks for the fold of `e` depends on what it read.
    fn note(&self, e: ExprId) {
        if let Some(reads) = &self.reads {
            LayoutReads::note(reads.expr.get(&e).map_or(&[], Vec::as_slice));
        }
    }

    /// Files what was read since the last call under expression `e`.
    fn file(&mut self, b: &Bridge<'_>, oven: &mut Oven, e: ExprId) {
        if let Some(reads) = &mut self.reads {
            reads.expr.entry(e).or_default().extend(b.take_reads(oven));
        }
    }

    /// The folded value of `e`, the initializer of variable `d`.
    pub fn get_var(&self, ast: &Ast, d: DeclId, e: ExprId) -> Option<ConstValueId> {
        self.note(e);
        self.var_value(ast, d, e)
    }

    /// The folded value of `e` in the default argument or default member
    /// initializer use `at` whose source-location values apply (`None`:
    /// outside of one). `None` for a located expression that did not fold
    /// in the use: its value elsewhere is not the use's.
    pub fn get_in(&self, e: ExprId, at: Option<ExprId>) -> Option<ConstValueId> {
        match at {
            Some(at) if self.located.contains(&e) => {
                self.note(e);
                self.uses.get(&(e, at)).copied()
            }
            _ => self.get(e),
        }
    }
}

/// The bridge codegen gives the Oven: no instantiation in M2, layouts
/// from `kiln_abi`, diagnostics dropped (folding is silent), the language
/// mode sema recorded in the Oven ([`Oven::cxx_year`]).
struct Bridge<'x> {
    ast: &'x mut Ast,
    abi: &'x Target,
    cxx_year: u32,
    /// `decl_align` / `alignof_decl` answers by declaration (`true`: the
    /// `alignof` rule): `kiln_abi::layout::decl_align` builds a new
    /// `Layouter` per call, about a tenth of the fold pre-pass of a unit
    /// whose initializers test the alignment of many globals
    /// (`__builtin_is_aligned(&x, 8)`; WP-1434). Folding runs after Sema,
    /// so a declaration's alignment cannot change.
    aligns: FxHashMap<(DeclId, bool), u64>,
    /// Whether a recording of the layout reads runs. Each fold then asks
    /// for an alignment anew: a kept one would not say which classes it was
    /// read from.
    record: bool,
}

impl Bridge<'_> {
    fn cached_align(&mut self, d: DeclId, alignof: bool) -> u64 {
        if !self.record
            && let Some(&a) = self.aligns.get(&(d, alignof))
        {
            return a;
        }
        let a = kiln_abi::layout::decl_align(self.ast, d, self.abi, alignof);
        self.aligns.insert((d, alignof), a);
        a
    }

    /// The classes whose layout was read since the last call. The Oven
    /// keeps the layouts it once asked for, those of semantic analysis
    /// too, and says which of them it used; such a class is laid out
    /// again here for the classes inside it.
    fn take_reads(&self, oven: &mut Oven) -> Vec<DeclId> {
        let used = oven.take_noted_classes();
        if !used.is_empty() {
            let mut layouter = kiln_abi::Layouter::new(self.ast, self.abi);
            for d in used {
                let _ = layouter.record(d);
            }
        }
        LayoutReads::take()
    }
}

impl SemaBridge for Bridge<'_> {
    fn ast(&self) -> &Ast {
        self.ast
    }

    fn cxx_year(&self) -> u32 {
        self.cxx_year
    }

    fn ensure_body(&mut self, f: DeclId, _oven: &mut Oven) -> Option<StmtId> {
        let d = self.ast.definition(f)?;
        self.ast.decls.function(d)?.body
    }

    fn ensure_layout(&mut self, record: DeclId) -> Option<&RecordLayout> {
        kiln_abi::ensure_layout(&mut *self.ast, record, self.abi)
    }

    fn member_layout(
        &mut self,
        s1: QualType,
        s2: QualType,
        m1: DeclId,
        m2: Option<DeclId>,
    ) -> bool {
        match m2 {
            Some(m2) => {
                kiln_abi::layout::compat::corresponding_member(self.ast, self.abi, s1, s2, m1, m2)
            }
            None => kiln_abi::layout::compat::pointer_interconvertible_member(
                self.ast, self.abi, s1, m1,
            ),
        }
    }

    // A vector's size and alignment: the Oven lays out its lanes inside
    // them (WP-173).
    fn opaque_size_align(&mut self, ty: QualType) -> (u64, u32) {
        let l = kiln_abi::type_size_align(self.ast, ty, self.abi);
        (l.size, u32::try_from(l.align).unwrap_or(1))
    }

    fn decl_align(&mut self, d: DeclId) -> u64 {
        self.cached_align(d, false)
    }

    fn alignof_decl(&mut self, d: DeclId) -> u64 {
        self.cached_align(d, true)
    }

    fn final_overrider(
        &mut self,
        most_derived: DeclId,
        at: SubobjectId,
        method: DeclId,
    ) -> Option<(DeclId, SubobjectId)> {
        let first = self.ast.first(most_derived);
        self.ast.virtuals.get(first)?.final_overrider(at, method)
    }

    fn subobjects(&mut self, record: DeclId) -> &[Subobject] {
        let first = self.ast.first(record);
        self.ast.virtuals.get(first).map_or(&[], |v| &v.subobjects)
    }

    fn consts(&mut self) -> &mut ConstStore {
        &mut self.ast.consts
    }

    fn diag(&mut self, _d: Diag) {}

    fn set_temporary_value(&mut self, t: DeclId, v: ConstValueId) {
        // The `_ZGR` global of a constant-initialized reference holds the
        // value (write-once, as sema's bridge; one recorded with the
        // static-initialization facts stays the value).
        if self.ast.temporary_value(t).is_some() {
            return;
        }
        let _ = self.ast.decls.set_lifetime_extended_value(t, v);
    }

    fn unqualified_array(&mut self, t: QualType) -> Option<QualType> {
        Some(self.ast.types.unqualified(t))
    }

    fn lvalue_ref_to(&mut self, t: QualType) -> Option<QualType> {
        Some(self.ast.types.lvalue_ref_to(t))
    }
}

/// Folds every candidate expression of the translation unit. `record`: a
/// recording of the layout reads runs on this thread, and the reads of the
/// folds are to be kept for the code that asks for them.
pub(crate) fn prepass(ast: &mut Ast, oven: &mut Oven, target: &Target, record: bool) -> Folds {
    let (
        cands,
        inits,
        shared,
        c_static,
        imm,
        statics,
        dtors,
        ps_args,
        arr_lists,
        fams,
        located,
        uses,
    ) = {
        let mut c = Collect {
            ast,
            compat: oven.clang_compat(),
            out: Vec::new(),
            inits: FxHashMap::default(),
            shared: FxHashMap::default(),
            c_static: FxHashSet::default(),
            imm: Vec::new(),
            defaults: FxHashSet::default(),
            statics: Vec::new(),
            dtors: FxHashMap::default(),
            ps_args: Vec::new(),
            arr_lists: Vec::new(),
            fams: Vec::new(),
            cover: None,
            srclocs: 0,
            root: None,
            located: FxHashMap::default(),
            uses: Vec::new(),
            walked: FxHashSet::default(),
        };
        c.tu();
        // Each entity once. A template's own variable, which shares its
        // non-dependent initializer with the instantiations, is not emitted.
        let mut seen = FxHashSet::default();
        for vars in c.shared.values_mut() {
            seen.clear();
            vars.retain(|&d| seen.insert(c.ast.first(d)) && !is_pattern_var(c.ast, d));
        }
        (
            c.out,
            c.inits,
            c.shared,
            c.c_static,
            c.imm,
            c.statics,
            c.dtors,
            c.ps_args,
            c.arr_lists,
            c.fams,
            c.located,
            c.uses,
        )
    };
    // The initializer lists by their flexible array member's elements.
    let objects: FxHashMap<ExprId, ExprId> = fams.iter().map(|&(init, x)| (x, init)).collect();
    let mut b = Bridge {
        ast,
        abi: target,
        cxx_year: oven.cxx_year(),
        aligns: FxHashMap::default(),
        record,
    };
    let mut folds = Folds { reads: record.then(Box::default), ..Folds::default() };
    // What the walk itself read belongs to no fold and counts in any case.
    let walk = if record { LayoutReads::take() } else { Vec::new() };
    if record {
        oven.note_classes();
    }
    let mut refolded = FxHashSet::default();
    // [`Folds::var`]'s variables whose value is a fallback fold's.
    let mut var_refolded = FxHashSet::default();
    let mut tried = FxHashSet::default();
    // clang's `ConstantEmitter` folds in modes that evaluate past
    // floating arithmetic yielding a NaN or dividing by zero
    // (`keepEvaluatingAfterUndefinedBehavior`).
    oven.set_fold_float_ub(true);
    // clang's folds outside a constant context let allocations leak
    // (`CheckMemoryLeaks` is a `CCEDiag`): `(bool)new int(4)` is `true`
    // (WP-1108).
    oven.set_fold_leaks(true);
    for e in cands {
        if !tried.insert(e) {
            continue;
        }
        // A constant initializer is manifestly constant-evaluated
        // ([expr.const]/20, clang `EvaluateAsInitializer`); anything else
        // is a trial fold (`__builtin_is_constant_evaluated()` is false),
        // lax as clang's `EvaluateAsRValue`: a `const double` or
        // `const _Atomic(int)` variable reads as its value. Under an
        // environment-dependent FP scope (`ColdExprData::fp_env`), the Oven's
        // non-manifest folds decline inexact/exception-raising FP operations
        // while still folding exact results and manifest initializers
        // (WP-3742).
        // A C static's initializer is evaluated in a constant context
        // (clang: every C variable `hasConstantInitialization`).
        oven.set_fold_c_static(c_static.contains(&e));
        // A value holding the address of an automatic variable (a
        // `constexpr` reference to a local, P2686R5) has no constant
        // form: like clang's `ConstantEmitter`, which cannot emit it,
        // codegen evaluates the expression at run time.
        let form = |b: &Bridge<'_>, v: Option<ConstValueId>| {
            v.filter(|&v| kiln_oven::automatic_referent(b.ast, v).is_none())
        };
        let (v, again) = if let Some(vars) = shared.get(&e)
            && !vars.iter().all(|&d| no_verdict(b.ast, d))
        {
            let all: Vec<_> = vars
                .iter()
                .map(|&d| {
                    let (v, again) = fold_var_init(&mut b, oven, e, d);
                    (b.ast.first(d), form(&b, v), again)
                })
                .collect();
            let (_, v, again) = all[0];
            if all.iter().any(|&(_, w, a)| (w, a) != (v, again)) {
                for (d, v, again) in all {
                    folds.var.insert(d, v);
                    if again {
                        var_refolded.insert(d);
                    }
                }
                (None, false)
            } else {
                (v, again)
            }
        } else if let Some(&var) = inits.get(&e) {
            // Variables that share `e` and have no verdict (a literal, a
            // trivial default constructor) all get this one answer.
            let (v, again) = fold_var_init(&mut b, oven, e, var);
            (form(&b, v), again)
        } else {
            let object = objects.get(&e).filter(|_| !b.ast.lang_c);
            let v = if let Some(init) = object {
                // The elements follow their object, which is decided first.
                let again = refolded.contains(init)
                    || shared.get(init).is_some_and(|vars| {
                        vars.iter().any(|&d| var_refolded.contains(&b.ast.first(d)))
                    });
                oven.static_elements(&mut b, e, again)
            } else {
                oven.fold_runtime_rvalue(&mut b, e, None)
            };
            (form(&b, v), false)
        };
        oven.set_fold_c_static(false);
        if again {
            refolded.insert(e);
        }
        if let Some(v) = v {
            folds.expr.insert(e, v);
        }
        folds.file(&b, oven, e);
    }
    // GNU: a union whose initialized member is a flexible array member
    // (`union { char a[]; int b[]; } u = {.b = {1, 2}};`) holds elements
    // past its size, which the Oven does not store, so its list may not
    // fold; the elements' own fold is its value (`Cg::union_const` reads
    // the elements from it, the active member from the list).
    for &e in inits.keys() {
        if folds.get(e).is_none()
            && let Some(x) = b.ast.flexible_elements_init(e)
            && let Some(v) = folds.get(x)
            && b.ast.types.as_record(b.ast.exprs.get(e).ty()).is_some_and(|r| {
                b.ast.decls.record(r).is_some_and(|d| d.tag == kiln_ast::decl::TagKind::Union)
            })
        {
            folds.expr.insert(e, v);
        }
        folds.file(&b, oven, e);
    }
    // GNU: a list whose flexible array member's elements do not fold
    // (`static A s = {1, {i}};`) is a dynamic initialization: the
    // object's value lacks them, so it is no constant (WP-1694: the
    // elements were dropped). A union's list folded only through its
    // elements (above) is kept.
    for (e, x) in fams {
        if folds.get(x).is_none() {
            folds.expr.remove(&e);
            for &d in shared.get(&e).into_iter().flatten() {
                if let Some(v) = folds.var.get_mut(&b.ast.first(d)) {
                    *v = None;
                }
            }
        }
        folds.file(&b, oven, e);
    }
    array_lists(&mut b, oven, &mut folds, &tried, arr_lists);
    use_folds(&mut b, oven, &mut folds, (&located, &uses), |e| {
        tried.contains(&e) && !inits.contains_key(&e)
    });
    for (e, init) in statics {
        let d = b.ast.exprs.decl(e);
        let again = refolded.contains(&init) || var_refolded.contains(&b.ast.first(d));
        if let Some(v) = folds.get_var(b.ast, d, init).filter(|_| !again) {
            folds.expr.entry(e).or_insert(v);
        }
        folds.file(&b, oven, e);
    }
    for key @ (e, at) in imm {
        if folds.imm.contains_key(&key) {
            continue;
        }
        // Sema's value at a use without source-location values: the same
        // evaluation, not run again (WP-1129).
        if at.is_none()
            && let Some(v) = b.ast.exprs.default_immediate_value(e)
        {
            folds.imm.insert(key, v);
            continue;
        }
        // Sema's value at that use, in its context (CWG 2631).
        if let Some(u) = at
            && let Some(v) = b.ast.exprs.use_immediate(u, e)
        {
            folds.imm.insert(key, v);
            continue;
        }
        let op = b.ast.exprs.operand(e);
        if let Some(v) = oven.fold_immediate_in(&mut b, op, at) {
            folds.imm.insert(key, v);
        }
        folds.file(&b, oven, e);
    }
    // clang `evaluateOrEmitBuiltinObjectSize` of each `pass_object_size`
    // argument (WP-808).
    for key @ (a, t) in ps_args {
        if !folds.obj_size.contains_key(&key)
            && let Some(n) = oven.fold_object_size(&mut b, a, t)
        {
            folds.obj_size.insert(key, n);
        }
        folds.file(&b, oven, a);
    }
    // clang `Sema::FinalizeVarWithDestructor`: `evaluateValue`, then
    // `evaluateDestruction` of that value (a `const` variable's object;
    // any other's is outside its lifetime), manifestly constant-evaluated
    // when the variable is constant-initialized.
    oven.set_fold_float_ub(false);
    oven.set_fold_leaks(false);
    let mut dtors: Vec<_> = dtors.into_iter().collect();
    dtors.sort_unstable_by_key(|&(first, _)| first);
    for (first, (d, init, is_static)) in dtors {
        // The destruction kind sema recorded (spec/ast.md §25).
        match recorded_destruction(b.ast, d) {
            Some(StaticDestruction::Constant) => {
                folds.const_destroyed.insert(first);
                continue;
            }
            Some(StaticDestruction::Trivial | StaticDestruction::Registered) => continue,
            // Not constant at the declaration (WP-5584).
            None if b.ast.is_dtor_final(d) => continue,
            None => {}
        }
        let value = init.and_then(|e| folds.get_var(b.ast, d, e));
        let again = init.is_some_and(|e| refolded.contains(&e)) || var_refolded.contains(&first);
        let const_context = is_static && (init.is_none() || value.is_some() && !again);
        if oven.has_constant_destruction(&mut b, d, value, const_context) {
            folds.const_destroyed.insert(first);
        }
        if let Some(reads) = &mut folds.reads {
            reads.destruction.insert(first, b.take_reads(oven));
        }
    }
    LayoutReads::note(&walk);
    folds
}

/// Whether variable `d` is a template's own, or declared inside one: no code
/// is generated for it.
fn is_pattern_var(ast: &Ast, d: DeclId) -> bool {
    ast.described_template(d).is_some()
        || std::iter::successors(ast.decls.get(d).ctx(), |&c| ast.decls.get(c).ctx()).any(|c| {
            let n = ast.decls.get(c);
            n.has(DeclFlags::DEPENDENT_CTX)
                || ast.described_template(c).is_some()
                || matches!(
                    n.kind(),
                    DeclKind::ClassTemplatePartialSpecialization
                        | DeclKind::VarTemplatePartialSpecialization
                )
        })
}

/// Whether sema left the initializer of variable `d` to code generation
/// (spec/ast.md §25.1): nothing tells it from another variable's.
fn no_verdict(ast: &Ast, d: DeclId) -> bool {
    recorded_init(ast, d).is_none()
        && !ast.is_init_final(d)
        && ast
            .decls
            .var(d)
            .is_some_and(|v| v.eval.state() == kiln_ast::decl::VarEvalState::NotEvaluated)
}

/// The folded value of `e`, the initializer of variable `var` (the
/// declaration that holds it), and whether only the fallback fold gave it:
/// the variable is then initialized statically, but not
/// constant-initialized, so its uses do not see the value, and only a
/// `const` object's destruction does.
fn fold_var_init(
    b: &mut Bridge<'_>,
    oven: &mut Oven,
    e: ExprId,
    var: DeclId,
) -> (Option<ConstValueId>, bool) {
    // The fact sema recorded (spec/ast.md §25): it decides, so code
    // generation and the fact agree by construction.
    match recorded_init(b.ast, var) {
        // Constant-initialized: sema's value of the initializer, not
        // evaluated again (none for a trivial default construction
        // whose object did not fold: zero-initialized all the same).
        Some(StaticInit::Constant) => return (b.ast.static_init_value(var), false),
        // Not constant-initialized, initialized statically: the value of
        // the fold where it is emitted, else the same fallback fold sema's
        // decision ran.
        Some(StaticInit::EarlyStatic) => {
            let v = sema_any_value(b.ast, var).or_else(|| oven.fold_static_fallback(b, e, var));
            return (v, v.is_some());
        }
        Some(StaticInit::Dynamic) => return (None, false),
        Some(StaticInit::NotEvaluated(_)) | None => {}
    }
    // A variable sema already evaluated keeps that value
    // (clang `VarDecl::evaluateValue` is cached and
    // `tryEmitForInitializer` reads it): its initializer is
    // manifestly constant-evaluated either way, and only sema's
    // bridge runs the reflection intrinsics (`constexpr bool b =
    // type_of(R) == ^^int;`, spec/reflection.md §8.3; `static
    // constexpr auto s = std::define_static_array(r);`, WP-479).
    let noted = b.ast.decls.var(var).is_some_and(|v| v.spec.is_init_noted());
    if let Some(v) = sema_any_value(b.ast, var) {
        return (Some(v), noted);
    }
    if b.ast.is_init_final(var) {
        return (None, false);
    }
    // So is its answer that the initializer is not constant, whatever the
    // variable's storage: a definition seen after the variable does not
    // make it constant (WP-5584). C has no dynamic initialization: sema's
    // `check_c_static_init` accepts what this fold does.
    let not_constant = !b.ast.lang_c
        && b.ast
            .decls
            .var(var)
            .is_some_and(|v| v.eval.state() == kiln_ast::decl::VarEvalState::NotConstant);
    let refolds = is_scalar(b.ast, var) || is_init_list(b.ast, e);
    if !not_constant {
        // A static variable without a verdict (one an imported unit
        // declares): decided as sema does.
        if !b.ast.lang_c && has_static_duration(b.ast, var) {
            return match oven.static_init(b, e, var, refolds, true) {
                StaticInitEval::Constant(v) => (Some(v), false),
                StaticInitEval::Folded(v) => (Some(v), true),
                StaticInitEval::Noted | StaticInitEval::NotConstant(_) => (None, false),
            };
        }
        if let Some(v) = oven.fold_constant_init(b, e, var) {
            return (Some(v), false);
        }
    }
    // clang `ConstantEmitter::tryEmitPrivateForVarInit`: an
    // initializer that is not constant is folded again outside
    // a constant context (`__builtin_is_constant_evaluated()`
    // is false, a cast only a fold performs continues), where the
    // variable is emitted, and a value makes it a static initializer all
    // the same. Scalars, vectors and initializer lists (spec/codegen.md
    // "Static initialization"), and an initializer of any type that sema's
    // evaluation gave a value, not constant only because of what clang notes.
    if !refolds && !noted {
        return (None, false);
    }
    // An address cast to an integer stays one
    // (`static intptr_t i = (intptr_t)&g;`, C23 6.6p9).
    let v = oven.fold_static_fallback(b, e, var);
    (v, v.is_some())
}

/// clang `AggExprEmitter::EmitArrayInit` (WP-1008): an array
/// initializer list of trivially copyable elements whose explicit
/// elements take more than 16 bytes is copied from a private `constinit`
/// global when `ConstantEmitter::tryEmitForInitializer` emits it. That
/// emitter folds each element it cannot spell directly with
/// `EvaluateAsRValue` outside a constant context, so the list folds as a
/// trial rvalue here, once. A list whose covering initializer folded is
/// never emitted (its value is), and an expression the main pass already
/// tried keeps that answer.
fn array_lists(
    b: &mut Bridge<'_>,
    oven: &mut Oven,
    folds: &mut Folds,
    tried: &FxHashSet<ExprId>,
    lists: Vec<(ExprId, Option<ExprId>)>,
) {
    let mut covered = FxHashSet::default();
    for (e, cover) in lists {
        if cover.is_some_and(|c| covered.contains(&c) || folds.expr.contains_key(&c)) {
            covered.insert(e);
            continue;
        }
        if tried.contains(&e) || folds.expr.contains_key(&e) {
            continue;
        }
        if !copied_size(b, e) {
            folds.file(b, oven, e);
            continue;
        }
        if let Some(v) = oven
            .fold_runtime_rvalue(b, e, None)
            .filter(|&v| kiln_oven::automatic_referent(b.ast, v).is_none())
        {
            folds.expr.insert(e, v);
        }
        folds.file(b, oven, e);
    }
}

/// The `located` expressions of each use of a default argument or default
/// member initializer again (WP-5556): the value there, with the
/// source-location values of the use `Use::at`, is what clang's
/// `constinit` global holds too. Nothing is evaluated for a use without
/// such values, or for an expression that holds no source location. A use
/// inside an array list that folded has its values too: the list of an
/// array new-expression is emitted element by element, and a `sizeof` or
/// the mask of `__builtin_isfpclass` there has no other form.
/// `candidate` tells the expressions the main pass tried, a variable's
/// constant initializer excepted.
fn use_folds(
    b: &mut Bridge<'_>,
    oven: &mut Oven,
    folds: &mut Folds,
    (located, uses): (&FxHashMap<ExprId, Vec<ExprId>>, &[Use]),
    candidate: impl Fn(ExprId) -> bool,
) {
    folds.located = located.values().flatten().copied().collect();
    for u in uses {
        for &e in located.get(&u.root).into_iter().flatten() {
            if !folds.uses.contains_key(&(e, u.at))
                && (candidate(e) || (is_array_list(b.ast, e) && copied_size(b, e)))
                && let Some(v) = oven
                    .fold_runtime_rvalue(b, e, Some(u.at))
                    .filter(|&v| kiln_oven::automatic_referent(b.ast, v).is_none())
            {
                folds.uses.insert((e, u.at), v);
            }
            folds.file(b, oven, e);
        }
    }
}

/// Whether the explicit elements of array list `e` take more than the 16
/// bytes from which clang copies a constant.
fn copied_size(b: &mut Bridge<'_>, e: ExprId) -> bool {
    let ty = b.ast.exprs.get(e).ty();
    let Some(elem) = b.ast.types.element(ty) else { return false };
    let n = match b.ast.exprs.get(e).kind() {
        ExprKind::CXXParenListInitExpr => b.ast.lists.get(b.ast.exprs.paren_list_inits(e)).len(),
        _ => b.ast.lists.get(b.ast.exprs.init_list_inits(e)).len(),
    };
    let size = kiln_abi::type_size_align(b.ast, elem, b.abi).size;
    (n as u64).saturating_mul(size) > 16
}

/// Whether `e` is an array initializer list clang's
/// `AggExprEmitter::EmitArrayInit` tries as a constant (WP-1008); the
/// size condition needs the layout ([`copied_size`]).
fn is_array_list(ast: &Ast, e: ExprId) -> bool {
    let n = ast.exprs.get(e);
    matches!(n.kind(), ExprKind::InitListExpr | ExprKind::CXXParenListInitExpr)
        && ast.types.is_array(n.ty())
        && !n.is_type_dependent()
        && !n.is_value_dependent()
        && crate::class::is_trivially_copyable(ast, n.ty())
}

/// A use of default argument or default member initializer `root`, whose
/// source-location builtins take the values of `at` (that use, or the
/// outermost one around it).
struct Use {
    root: ExprId,
    at: ExprId,
}

/// The value sema computed for `constexpr` variable `d`'s initializer.
/// Only a `constexpr` one: sema records values only there today
/// (`check_constexpr_init`), and a value computed for any other variable
/// is the initialization's value only if the variable really is
/// constant-initialized (`int y = std::is_constant_evaluated();` is 0 at
/// run time), so the folder decides that itself.
/// The initialization kind sema recorded for variable `d` (spec/ast.md
/// §25), when the unit records them and it was decided.
fn recorded_init(ast: &Ast, d: DeclId) -> Option<StaticInit> {
    if !ast.static_init_facts {
        return None;
    }
    ast.static_init_fact(d).map(|f| f.init).filter(|i| !matches!(i, StaticInit::NotEvaluated(_)))
}

/// The destruction kind sema recorded for variable `d` (spec/ast.md §25),
/// when the unit records them and it was decided.
fn recorded_destruction(ast: &Ast, d: DeclId) -> Option<StaticDestruction> {
    if !ast.static_init_facts {
        return None;
    }
    ast.static_init_fact(d).and_then(|f| f.destruction)
}

/// The evaluated value sema's checks recorded for variable `d`
/// (spec/ast.md §9.2), `constexpr` or not.
fn sema_any_value(ast: &Ast, d: DeclId) -> Option<ConstValueId> {
    match ast.decls.var(d)?.eval.state() {
        kiln_ast::decl::VarEvalState::Value(c) => Some(c),
        _ => None,
    }
}

/// Whether variable `d` has static or thread storage duration
/// ([basic.stc.static], [basic.stc.thread]).
fn has_static_duration(ast: &Ast, d: DeclId) -> bool {
    let Some(v) = ast.decls.var(d) else { return false };
    v.spec.tls() != TlsKind::None
        || matches!(v.spec.storage(), VarStorage::Static | VarStorage::Extern)
        || !ast.decls.get(d).ctx().is_some_and(|c| ast.decls.get(c).kind().is_function())
}

/// Whether variable `d` has a scalar type (arithmetic, enumeration,
/// pointer or pointer to member) or a vector type: clang
/// `ConstantEmitter::tryEmitPrivate` folds either with `EvaluateAsRValue`
/// (`i4 gv = cv;` with `const i4 cv = {..}` is a static initializer,
/// WP-453); aggregates go through `ConstExprEmitter` instead.
fn is_scalar(ast: &Ast, d: DeclId) -> bool {
    ast.decls.get(d).ty().is_some_and(|t| {
        matches!(
            ast.types.canonical_view(t),
            TypeView::Builtin(_)
                | TypeView::BitInt { .. }
                | TypeView::Pointer(_)
                | TypeView::MemberPointer { .. }
                | TypeView::Enum(_)
                | TypeView::Vector { .. }
        )
    })
}

/// Whether a member access of type `q` is visited by clang's
/// `ScalarExprEmitter::VisitMemberExpr` (vectors are left to the load).
fn is_scalar_member(ast: &Ast, q: QualType) -> bool {
    matches!(
        ast.types.canonical_view(q),
        TypeView::Builtin(_)
            | TypeView::BitInt { .. }
            | TypeView::Pointer(_)
            | TypeView::MemberPointer { .. }
            | TypeView::Enum(_)
    )
}

/// Whether initializer `e` is an initializer list: clang's
/// `ConstExprEmitter` emits each element with `tryEmitPrivateForMemory`,
/// which folds an element it cannot emit directly with `EvaluateAsRValue`
/// (outside a constant context once constant initialization failed), so
/// a list whose elements all fold is a static initializer (`H h =
/// {(void (*)())&f, 1};`, WP-492). A constructor call is not: the
/// emitter takes only a trivial one, and a list with temporaries
/// (`ExprWithCleanups`) is left dynamic.
fn is_init_list(ast: &Ast, e: ExprId) -> bool {
    ast.exprs.get(e).kind() == ExprKind::InitListExpr
}

/// Collects the candidate expressions.
struct Collect<'a> {
    ast: &'a Ast,
    /// The `-fclang-compat` level ([`crate::builtins::is_fold_candidate`]).
    compat: u32,
    out: Vec<ExprId>,
    /// Candidates that are constant initializers of a variable (static
    /// storage, `constexpr`, or usable in constant expressions as a
    /// `const` non-volatile integral or enumeration).
    inits: FxHashMap<ExprId, DeclId>,
    /// The variables (more than one entity) of each of those that several
    /// share ([`Folds::var`]).
    shared: FxHashMap<ExprId, Vec<DeclId>>,
    /// The initializers of a C translation unit's static-storage
    /// variables, folded in a constant context
    /// ([`Oven::set_fold_c_static`]).
    c_static: FxHashSet<ExprId>,
    /// Immediate invocations inside default arguments, with the use
    /// they are evaluated in ([`Folds::imm`]).
    imm: Vec<(ExprId, Option<ExprId>)>,
    /// Parameters whose default argument was already walked: a
    /// `CXXDefaultArgExpr` has no children, its expression is shared.
    defaults: FxHashSet<DeclId>,
    /// Member accesses naming a `const` static data member, with that
    /// member's initializer: the access folds to its value.
    statics: Vec<(ExprId, ExprId)>,
    /// Variables whose type has a non-trivial destructor, by first
    /// declaration: the declaration with the initializer (if any), its
    /// initializer, and whether it has static storage.
    dtors: FxHashMap<DeclId, (DeclId, Option<ExprId>, bool)>,
    /// The `pass_object_size(t)` arguments with their `t` ([`Folds::obj_size`]).
    ps_args: Vec<(ExprId, u32)>,
    /// WP-1008: the array initializer lists clang's `EmitArrayInit` may
    /// copy from a `constinit` global, in pre-order, each with the
    /// nearest enclosing initializer whose folded value would be emitted
    /// in its place ([`Collect::cover`]).
    arr_lists: Vec<(ExprId, Option<ExprId>)>,
    /// GNU: the variable initializers that give a flexible array member
    /// elements, each with those elements' initializer
    /// ([`Ast::flexible_elements_init`]).
    fams: Vec<(ExprId, ExprId)>,
    /// The innermost enclosing initializer that covers the expressions
    /// being walked: an array list, or a variable initializer whose value
    /// is emitted as a constant when it folds.
    cover: Option<ExprId>,
    /// How many source-location builtins, and uses with source-location
    /// values, the walk has met: an expression holds one when it grew
    /// inside.
    srclocs: u32,
    /// The default argument or default member initializer being walked.
    root: Option<ExprId>,
    /// The expressions that hold a source location, by `root`.
    located: FxHashMap<ExprId, Vec<ExprId>>,
    /// The uses with source-location values.
    uses: Vec<Use>,
    /// The initializers [`Collect::immediates`] has walked, by use.
    walked: FxHashSet<(ExprId, Option<ExprId>)>,
}

impl Collect<'_> {
    fn tu(&mut self) {
        let ast = self.ast;
        for d in ast.decls.ids() {
            let n = ast.decls.get(d);
            if n.has(DeclFlags::INVALID) {
                continue;
            }
            match n.kind() {
                DeclKind::Function
                | DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion => {
                    if let Some(body) = ast.decls.function(d).and_then(|f| f.body) {
                        if n.kind() == DeclKind::CXXConstructor {
                            for ci in ast.ctor_inits(d) {
                                self.expr(ci.init);
                            }
                        }
                        self.stmt(body);
                        // Its contract assertions (spec/contracts.md §6.3).
                        if ast.contract_semantic.checks()
                            && let Some(l) = ast.function_contracts(d)
                        {
                            for c in ast.lists.iter::<StmtId>(l) {
                                self.stmt(c);
                            }
                        }
                    } else if ast.contract_semantic.checks()
                        && let Some(&l) = ast.decls.cold.contracts.get(d)
                    {
                        // WP-1485: a declaration's own assertions, which a
                        // caller checks under -fcontracts-client-check=.
                        for c in ast.lists.iter::<StmtId>(l) {
                            self.stmt(c);
                        }
                    }
                }
                DeclKind::Var if !is_local(ast, d) => self.var(d, true),
                // A default member initializer's immediate invocations
                // are left unevaluated by sema, like a default argument's.
                // Its other candidates are folded once, shared by every
                // constructor that uses it (clang folds `int m = c;` with
                // `static const int c = 5;` to `store i32 5`).
                DeclKind::Field => {
                    if let Some(init) = ast.decls.field(d).and_then(|f| f.init) {
                        self.immediates(Some((init, None)));
                        let n = ast.exprs.get(init);
                        if !n.is_type_dependent() && !n.is_value_dependent() {
                            self.initializer(init);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// A variable's initializer: folded when the variable is static, an
    /// aggregate, or usable in constant expressions (clang
    /// `mightBeUsableInConstantExpressions` / `IsConstantAggregate`).
    fn var(&mut self, d: DeclId, is_static: bool) {
        let ast = self.ast;
        let Some(v) = ast.decls.var(d) else { return };
        let Some(ty) = ast.decls.get(d).ty() else { return };
        if !ast.types.is_reference(ty) && !ast.types.is_dependent(ty) && ast.needs_destruction(ty) {
            let e = self.dtors.entry(ast.first(d)).or_insert((d, v.init, is_static));
            if e.1.is_none() {
                *e = (d, v.init, is_static);
            }
        }
        let Some(init) = v.init else { return };
        let quals = ast.types.effective_quals(ty);
        // A reference is usable in constant expressions when its
        // initializer is constant ([expr.const]/4): its named uses read
        // through the value (`Cg::constant_ref_lvalue`, WP-231).
        let constant_init = is_static
            || v.spec.is_constexpr()
            || ast.types.is_reference(ty)
            || (quals.is_const()
                && !quals.is_volatile()
                && (ast.types.is_integral(ty)
                    || matches!(ast.types.canonical_view(ty), TypeView::Enum(_))));
        // An automatic aggregate's value is used only when it is POD
        // (clang `IsConstantAggregate`, `Cg::emit_var_init`) or, for
        // its destruction, when it is `const` ([expr.const]/7,
        // `Oven::has_constant_destruction`): any other is not evaluated,
        // which would build its whole object once per variable (a
        // non-trivial class holding a large class by value, WP-633).
        let fold = constant_init
            || match ast.types.canonical_view(ty) {
                TypeView::ConstantArray(_) | TypeView::Record(_) => {
                    quals.is_const() || crate::class::is_pod(ast, ty)
                }
                TypeView::LValueRef(_) | TypeView::RValueRef(_) => true,
                _ => false,
            };
        // A template pattern's variable of dependent type has no value, though
        // its initializer need not be dependent: the list of `const A<T> &r =
        // {C(1)};` has no type until it is instantiated (WP-6441).
        if fold && !ast.types.is_dependent(ty) {
            self.out.push(init);
            if let Some(x) = ast.flexible_elements_init(init) {
                self.out.push(x);
                self.fams.push((init, x));
            }
            if constant_init {
                self.var_init(init, d);
            }
        }
        if is_static && ast.lang_c {
            self.c_static.insert(init);
        }
        // The folded value replaces the whole initializer when the
        // variable is static or an automatic aggregate clang emits as a
        // constant (`IsConstantAggregate`, `Cg::emit_var_init`), so no
        // array list inside it is emitted. Any other variable (one in a
        // statement expression inside a list, say) starts uncovered.
        let covers = is_static
            || (v.spec.is_constexpr() && !ast.types.is_reference(ty))
            || (matches!(
                ast.types.canonical_view(ty),
                TypeView::ConstantArray(_) | TypeView::Record(_)
            ) && crate::class::is_pod(ast, ty));
        let saved = std::mem::replace(&mut self.cover, covers.then_some(init));
        self.expr(init);
        self.cover = saved;
    }

    /// Notes `init` as the initializer of variable `d`, to fold as one.
    fn var_init(&mut self, init: ExprId, d: DeclId) {
        let Some(other) = self.inits.insert(init, d) else { return };
        let ast = self.ast;
        if ast.first(other) != ast.first(d) {
            self.shared.entry(init).or_insert_with(|| vec![other]).push(d);
        }
    }

    fn stmt(&mut self, s: StmtId) {
        let ast = self.ast;
        let n = *ast.stmts.get(s);
        match n.kind() {
            StmtKind::CompoundStmt => {
                for &c in ast.lists.get(ast.stmts.compound_body(s)) {
                    self.stmt(StmtId::new(c));
                }
            }
            StmtKind::DeclStmt => {
                for &d in ast.lists.get(ast.stmts.decl_stmt_decls(s)) {
                    self.local_decl(DeclId::new(d));
                }
            }
            StmtKind::ExprStmt => self.expr(ast.stmts.expr_stmt_expr(s)),
            StmtKind::IfStmt => {
                let d = *ast.stmts.if_data(s);
                d.init.into_iter().for_each(|x| self.stmt(x));
                d.cond_var.into_iter().for_each(|x| self.local_decl(x));
                d.cond.into_iter().for_each(|x| self.cond(x));
                d.then.into_iter().for_each(|x| self.stmt(x));
                d.els.into_iter().for_each(|x| self.stmt(x));
            }
            StmtKind::SwitchStmt => {
                let d = *ast.stmts.switch_data(s);
                d.init.into_iter().for_each(|x| self.stmt(x));
                d.cond_var.into_iter().for_each(|x| self.local_decl(x));
                self.cond(d.cond);
                self.stmt(d.body);
            }
            StmtKind::CaseStmt => {
                let c = *ast.stmts.case_data(s);
                self.out.push(c.lhs);
                self.out.extend(c.rhs);
                self.stmt(c.sub);
            }
            StmtKind::DefaultStmt => self.stmt(ast.stmts.default_sub(s)),
            StmtKind::LabelStmt | StmtKind::AttributedStmt => {
                if n.kind() == StmtKind::AttributedStmt {
                    for a in ast.lists.iter::<kiln_ast::AttrId>(ast.stmts.stmt_attrs(s)) {
                        let node = *ast.attrs.get(a);
                        let Some(e) = <ExprId as kiln_ast::ids::RawId>::from_raw(node.a) else {
                            continue;
                        };
                        match node.kind {
                            kiln_ast::attr::AttrKind::ASSUME => self.expr(e),
                            // A loop hint's value is folded, not emitted
                            // (clang `EvaluateKnownConstInt` in
                            // `LoopInfoStack::push`).
                            kiln_ast::attr::AttrKind::LOOP_HINT => self.out.push(e),
                            _ => {}
                        }
                    }
                }
                if n.b() != 0 {
                    self.stmt(StmtId::new(n.b()));
                }
            }
            StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                let d = *ast.stmts.loop_data(s);
                d.init.into_iter().for_each(|x| self.stmt(x));
                d.cond_var.into_iter().for_each(|x| self.local_decl(x));
                d.cond.into_iter().for_each(|x| self.cond(x));
                d.inc.into_iter().for_each(|x| self.expr(x));
                d.body.into_iter().for_each(|x| self.stmt(x));
            }
            StmtKind::CXXForRangeStmt => {
                let d = *ast.stmts.range_for_data(s);
                d.init.into_iter().for_each(|x| self.stmt(x));
                self.local_decl(d.range);
                d.begin.into_iter().for_each(|x| self.local_decl(x));
                d.end.into_iter().for_each(|x| self.local_decl(x));
                d.cond.into_iter().for_each(|x| self.cond(x));
                d.inc.into_iter().for_each(|x| self.expr(x));
                self.local_decl(d.loop_var);
                self.stmt(d.body);
            }
            StmtKind::CXXExpansionStmt if ast.stmts.expansion_expanded(s) => {
                let d = *ast.stmts.expansion_data(s);
                d.init.into_iter().for_each(|x| self.stmt(x));
                let l = &ast.lists;
                for x in l.iter::<StmtId>(d.prelude).chain(l.iter::<StmtId>(d.expansions)) {
                    self.stmt(x);
                }
            }
            StmtKind::ReturnStmt => {
                if let Some(v) = ast.stmts.return_value(s) {
                    self.expr(v);
                }
            }
            StmtKind::IndirectGotoStmt => self.expr(ast.stmts.indirect_goto_target(s)),
            StmtKind::ContractAssertStmt if ast.contract_semantic.checks() => {
                self.expr(ast.stmts.contract_cond(s));
            }
            StmtKind::GCCAsmStmt => {
                for op in ast.stmts.asm_operands(s) {
                    self.expr(op.expr);
                }
            }
            // The try block and its handlers are emitted (a constant read
            // there must fold as anywhere else, or it loads from a static
            // member that has no definition).
            StmtKind::CXXTryStmt => {
                self.stmt(ast.stmts.try_block(s));
                for h in ast.lists.iter::<StmtId>(ast.stmts.try_handlers(s)) {
                    self.stmt(h);
                }
            }
            StmtKind::CXXCatchStmt => {
                ast.stmts.catch_var(s).into_iter().for_each(|v| self.local_decl(v));
                self.stmt(ast.stmts.catch_block(s));
            }
            // Every piece of a coroutine body is emitted (spec/codegen.md
            // §7o).
            StmtKind::CoroutineBodyStmt => {
                let c = *ast.stmts.coroutine_body(s);
                for m in ast.lists.iter::<StmtId>(c.param_moves).collect::<Vec<_>>() {
                    self.stmt(m);
                }
                self.stmt(c.promise_stmt);
                self.expr(c.allocate);
                self.expr(c.deallocate);
                self.expr(c.return_value);
                c.result_decl.into_iter().for_each(|d| self.local_decl(d));
                c.return_stmt.into_iter().for_each(|x| self.stmt(x));
                c.return_on_alloc_failure.into_iter().for_each(|x| self.stmt(x));
                self.expr(c.init_suspend);
                self.stmt(c.body);
                c.on_exception.into_iter().for_each(|x| self.stmt(x));
                c.on_fallthrough.into_iter().for_each(|x| self.stmt(x));
                self.expr(c.final_suspend);
            }
            StmtKind::CoreturnStmt => {
                ast.stmts.coreturn_operand(s).into_iter().for_each(|x| self.expr(x));
                ast.stmts.coreturn_promise_call(s).into_iter().for_each(|x| self.expr(x));
            }
            _ => {}
        }
    }

    fn local_decl(&mut self, d: DeclId) {
        let ast = self.ast;
        // The variable length array bounds `EmitVariablyModifiedType`
        // evaluates (WP-183).
        match ast.decls.get(d).kind() {
            DeclKind::Var => {
                if let Some(t) = ast.decls.get(d).ty() {
                    self.vla_bounds(t);
                }
            }
            DeclKind::Typedef | DeclKind::TypeAlias => {
                if let Some(t) = ast.decls.typedef(d) {
                    self.vla_bounds(t.underlying);
                }
            }
            _ => {}
        }
        if ast.decls.get(d).kind() == DeclKind::Var {
            let is_static = is_static_local(ast, d)
                || ast.decls.var(d).is_some_and(|v| v.spec.storage() == VarStorage::Extern);
            self.var(d, is_static);
            // A tuple-like decomposition's holding variables are not in
            // the `DeclStmt` ([dcl.struct.bind]/4): a `static constexpr`
            // one's are constant-initialized like `e` (clang emits
            // `@_ZZ1fvE1x = internal constant ptr @_ZZ1fvEDC1x1yE`).
            if let Some(l) = ast.decls.decomp_bindings(d) {
                for b in ast.lists.iter::<DeclId>(l) {
                    if let Some(h) = ast.decls.binding_var(b) {
                        self.var(h, is_static_local(ast, h));
                    }
                }
            }
        }
    }

    /// The bounds of the variable length arrays in `q` (through arrays,
    /// pointers and references, like codegen's `emit_vla_bounds`).
    fn vla_bounds(&mut self, mut q: QualType) {
        let ast = self.ast;
        loop {
            if !ast.types.qflags(q).contains(TypeFlags::VARIABLY_MODIFIED) {
                return;
            }
            match ast.types.canonical_view(q) {
                TypeView::VariableArray { elem, size } => {
                    self.expr(size);
                    q = elem;
                }
                TypeView::ConstantArray(a) => q = a.elem,
                TypeView::IncompleteArray(e)
                | TypeView::Pointer(e)
                | TypeView::LValueRef(e)
                | TypeView::RValueRef(e) => q = e,
                _ => return,
            }
        }
    }

    /// A condition: the whole and its `&&`/`||`/`!`/`?:` pieces.
    fn cond(&mut self, e: ExprId) {
        self.out.push(e);
        self.expr(e);
    }

    /// Default argument or default member initializer `e`, whose uses
    /// share the expression.
    fn initializer(&mut self, e: ExprId) {
        let saved = self.root.replace(e);
        self.expr(e);
        self.root = saved;
    }

    fn expr(&mut self, e: ExprId) {
        let before = self.srclocs;
        self.candidates(e);
        if self.srclocs != before
            && let Some(root) = self.root
        {
            self.located.entry(root).or_default().push(e);
        }
    }

    /// The candidates in `e` (inlined: the walk recurses once per level).
    #[allow(clippy::inline_always, reason = "a second frame per level costs stack")]
    #[inline(always)]
    fn candidates(&mut self, e: ExprId) {
        let ast = self.ast;
        let n = ast.exprs.get(e);
        match n.kind() {
            // The operand is unevaluated: nothing in it is emitted.
            ExprKind::CXXNoexceptExpr
            | ExprKind::TypeTraitExpr
            | ExprKind::ArrayTypeTraitExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::ConceptSpecializationExpr
            | ExprKind::RequiresExpr => return,
            ExprKind::BinaryOperator
                if matches!(ast.exprs.binary_op(e), BinaryOp::LAnd | BinaryOp::LOr) =>
            {
                self.out.extend(ast.exprs.operands(e));
            }
            ExprKind::ConditionalOperator => {
                self.out.push(ExprId::new(n.a()));
                self.out.extend(ast.exprs.cond_arms(e));
            }
            ExprKind::UnaryOperator if ast.exprs.unary_op(e) == UnaryOp::LNot => {
                self.out.push(ast.exprs.operand(e));
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                self.out.push(e);
                if let Some(t) = ast.exprs.trait_type_arg(e) {
                    self.vla_bounds(t);
                }
            }
            // clang `ScalarExprEmitter::VisitMemberExpr` tries
            // `tryEmitAsConstant` on a scalar member access, then
            // `EvaluateAsInt` on an integral one.
            ExprKind::MemberExpr if is_scalar_member(ast, n.ty()) => {
                let integral = ast.types.is_integral(n.ty())
                    || matches!(ast.types.canonical_view(n.ty()), TypeView::Enum(_));
                // clang `tryEmitAsConstant(MemberExpr)` converts a named
                // `const` static data member to its variable first
                // (`tryToConvertMemberExprToDeclRefExpr`): the value is the
                // variable's, whatever the base (`this->b.w`), for any
                // scalar type (`static constexpr const char *name`, WP-940).
                let d = ast.exprs.decl(e);
                let stat = ast.decls.get(d).kind() == DeclKind::Var
                    && ast.decls.get(d).ty().is_some_and(|t| {
                        let q = ast.types.effective_quals(t);
                        q.is_const() && !q.is_volatile()
                    });
                if integral || stat || names_reflection_holder(ast, e) {
                    self.out.push(e);
                }
                if stat && let Some(init) = ast.decls.var(d).and_then(|v| v.init) {
                    self.out.push(init);
                    self.var_init(init, d);
                    self.statics.push((e, init));
                }
            }
            // clang `EmitBuiltinExpr` first tries the call as a constant.
            ExprKind::CallExpr => {
                if crate::builtins::is_fold_candidate(ast, e, self.compat) {
                    self.out.push(e);
                }
                self.out.extend(crate::builtins::folded_args(ast, e, self.compat));
                self.ps_args.extend(crate::builtins::object_size_args(ast, e));
            }
            ExprKind::CXXMemberCallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::CXXConstructExpr
            | ExprKind::CXXTemporaryObjectExpr => {
                self.ps_args.extend(crate::builtins::object_size_args(ast, e));
            }
            ExprKind::InitListExpr | ExprKind::CXXParenListInitExpr if is_array_list(ast, e) => {
                self.arr_lists.push((e, self.cover));
                let saved = self.cover.replace(e);
                for c in ast.exprs.children(e, &ast.lists) {
                    self.expr(c);
                }
                self.cover = saved;
                return;
            }
            ExprKind::SourceLocExpr => self.srclocs += 1,
            // clang `EmitCXXNewAllocSize` tries the array bound as a constant.
            ExprKind::CXXNewExpr => self.out.extend(ast.exprs.new_extra(e).array_size),
            ExprKind::StmtExpr => self.stmt(ast.exprs.stmt_expr_body(e)),
            // The default argument is emitted at each call that uses it;
            // its immediate invocations are evaluated per use.
            ExprKind::CXXDefaultArgExpr => {
                let p = ast.exprs.default_arg_param(e);
                if self.defaults.insert(p)
                    && let Some(d) = ast.decls.param(p).and_then(|x| x.default_arg)
                {
                    self.initializer(d);
                }
                if ast.exprs.source_loc_values(e).is_some() {
                    self.srclocs += 1;
                }
                self.immediates(default_arg_init(ast, e));
            }
            // A default member initializer use with its own source-location
            // values: its immediate invocations are evaluated per use.
            ExprKind::CXXDefaultInitExpr if ast.exprs.source_loc_values(e).is_some() => {
                self.srclocs += 1;
                self.immediates(default_member_init(ast, e));
            }
            // clang `ScalarExprEmitter::VisitArraySubscriptExpr` visits a
            // vector base as a scalar: `VisitDeclRefExpr`'s
            // `tryEmitAsConstant` folds a `const` vector variable, and the
            // lane is an `extractelement` of the constant (WP-453).
            ExprKind::ArraySubscriptExpr => {
                for b in ast.exprs.operands(e) {
                    if matches!(
                        ast.types.canonical_view(ast.exprs.get(b).ty()),
                        TypeView::Vector { .. }
                    ) && refers_to_const_var(ast, b)
                    {
                        self.out.push(b);
                    }
                }
            }
            // clang `ScalarExprEmitter::VisitConvertVectorExpr` visits its
            // glvalue operand as a scalar: a `const` vector variable folds
            // through `tryEmitAsConstant` like a subscript base (WP-490).
            ExprKind::ConvertVectorExpr => {
                let b = ast.exprs.operand(e);
                if matches!(
                    ast.types.canonical_view(ast.exprs.get(b).ty()),
                    TypeView::Vector { .. }
                ) && refers_to_const_var(ast, b)
                {
                    self.out.push(b);
                }
            }
            ExprKind::ImplicitCastExpr
                if ast.exprs.cast_kind(e) == CastKind::LValueToRValue
                    && refers_to_const_var(ast, ast.exprs.operand(e)) =>
            {
                self.out.push(e);
            }
            _ => {}
        }
        for c in ast.exprs.children(e, &ast.lists) {
            self.expr(c);
        }
    }
}

impl Collect<'_> {
    /// The immediate invocations of the default argument or default member
    /// initializer `init` of a use (an initializer, with the use when that
    /// has source-location values): sema leaves them unevaluated in the
    /// parameter's default argument (spec/sema.md §5.10), so the prepass
    /// evaluates them per use, with that use's source-location values
    /// (clang `BuildCXXDefaultArgExpr`'s rewritten argument). The uses in
    /// it, at any depth, are evaluated in the outermost one with values.
    /// An initializer is walked once per such use, however often the use
    /// takes it.
    fn immediates(&mut self, init: Option<(ExprId, Option<ExprId>)>) {
        let ast = self.ast;
        let mut roots: Vec<_> = init.into_iter().collect();
        let mut stack = Vec::new();
        while let Some(key @ (root, at)) = roots.pop() {
            if !self.walked.insert(key) {
                continue;
            }
            if let Some(at) = at {
                self.uses.push(Use { root, at });
            }
            let first = roots.len();
            stack.push(root);
            while let Some(x) = stack.pop() {
                let init = match ast.exprs.get(x).kind() {
                    ExprKind::ConstantExpr if ast.exprs.constant_value(x).is_none() => {
                        self.imm.push((x, at));
                        continue;
                    }
                    ExprKind::CXXDefaultArgExpr => default_arg_init(ast, x),
                    ExprKind::CXXDefaultInitExpr if at.is_some() => default_member_init(ast, x),
                    ExprKind::CXXNoexceptExpr
                    | ExprKind::TypeTraitExpr
                    | ExprKind::ArrayTypeTraitExpr
                    | ExprKind::ExpressionTraitExpr => continue,
                    _ => {
                        ast.exprs.children_into(x, &ast.lists, &mut stack);
                        continue;
                    }
                };
                roots.extend(init.map(|(d, u)| (d, at.or(u))));
            }
            roots[first..].reverse();
        }
    }
}

/// The default argument the use `u` takes, with `u` when it has
/// source-location values.
fn default_arg_init(ast: &Ast, u: ExprId) -> Option<(ExprId, Option<ExprId>)> {
    let d = ast.decls.param(ast.exprs.default_arg_param(u))?.default_arg?;
    Some((d, ast.exprs.source_loc_values(u).map(|_| u)))
}

/// As [`default_arg_init`], for the default member initializer use `u`.
fn default_member_init(ast: &Ast, u: ExprId) -> Option<(ExprId, Option<ExprId>)> {
    let d = ast.decls.field(ast.exprs.default_init_field(u))?.init?;
    Some((d, ast.exprs.source_loc_values(u).map(|_| u)))
}

/// Whether `e` (through parentheses and no-op casts) names a variable of const,
/// non-volatile type, or a reference to one (clang
/// `checkVarTypeForConstantEmission`: a reference whose referent type is
/// const-emittable is `CEK_AsValueOrReference`, so `tryEmitAsConstant`
/// folds its value when the referent is constant; `const int& a = {}` at
/// namespace scope reads as `0`, WP-233).
pub(crate) fn refers_to_const_var(ast: &Ast, mut e: ExprId) -> bool {
    // Through parentheses and no-op casts (the xvalue of an implicitly
    // movable `return x;`): clang's `VisitCastExpr` visits a `CK_NoOp`
    // operand, reaching `VisitDeclRefExpr`'s `tryEmitAsConstant`. And
    // through a reference template argument (`R` of `template <const
    // int &R>` naming `static const int cg = 3;`): clang's
    // `VisitSubstNonTypeTemplateParmExpr` visits the replacement, the
    // `DeclRefExpr` (WP-998).
    loop {
        match ast.exprs.get(e).kind() {
            ExprKind::ParenExpr => e = ast.exprs.operand(e),
            ExprKind::SubstNonTypeTemplateParmExpr => e = ast.exprs.subst_replacement(e),
            ExprKind::ImplicitCastExpr if ast.exprs.cast_kind(e) == CastKind::NoOp => {
                e = ast.exprs.operand(e);
            }
            _ => break,
        }
    }
    if ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
        return false;
    }
    let d = ast.exprs.decl(e);
    if ast.decls.get(d).kind() != DeclKind::Var {
        return false;
    }
    let Some(mut ty) = ast.decls.get(d).ty() else { return false };
    // A reference to a const object (clang `CEK_AsValueOrReference`): the
    // read folds to the referee's value when that is constant (WP-231).
    if let Some(p) = ast.types.pointee(ty).filter(|_| ast.types.is_reference(ty)) {
        ty = p;
    }
    let q = ast.types.effective_quals(ty);
    q.is_const() && !q.is_volatile()
}

/// Whether member access `e` reads a subobject of an immediate object
/// (`gs.n` of `constexpr S gs{^^int, "x", 1}` in a constant context):
/// that variable has no run-time object (spec/codegen.md "Consteval-only
/// variables"), so the read must fold.
fn names_reflection_holder(ast: &Ast, mut e: ExprId) -> bool {
    loop {
        match ast.exprs.get(e).kind() {
            ExprKind::MemberExpr if !ast.exprs.get(e).has(ExprFlags::ARROW) => {
                e = ast.exprs.operand(e);
            }
            ExprKind::ParenExpr => e = ast.exprs.operand(e),
            ExprKind::ImplicitCastExpr if ast.exprs.cast_kind(e) == CastKind::NoOp => {
                e = ast.exprs.operand(e);
            }
            _ => break,
        }
    }
    if ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
        return false;
    }
    let d = ast.exprs.decl(e);
    ast.decls.get(d).kind() == DeclKind::Var && ast.is_immediate_var(d)
}

/// Whether local variable `d` has static or thread storage duration
/// (a function-local `static` or `thread_local`; [basic.stc.thread]/1:
/// block-scope `thread_local` implies `static`).
pub(crate) fn is_static_local(ast: &Ast, d: DeclId) -> bool {
    ast.is_static_local(d)
}

/// Whether `d` is a variable declared in a function body.
pub(crate) fn is_local(ast: &Ast, d: DeclId) -> bool {
    ast.is_function_local(d)
}
