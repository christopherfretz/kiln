//! Whether clang knows the type of an expression of a template's pattern
//! (spec/sema-templates.md "The first name of a member access's qualifier",
//! WP-6021).

use kiln_ast::decl::VarPlaceholder;
use kiln_ast::expr::{
    CastKind, ExprDeps, ExprFlags, ExprKind, GenericControl, UnaryOp, ValueCategory,
};
use kiln_ast::ids::{ArgListId, NnsId, TemplateNameId, TypeId};
use kiln_ast::types::{ArgView, ExcSpec, Nns, TemplateArg, TypeOfOperand, TypeView};
use kiln_ast::written_refs::DependentBaseAnswer;
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;

/// What is asked of an expression.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Asked {
    /// Its type: `sizeof(h.z)` is a `size_t`.
    Type,
    /// Its value too: an array bound, a template argument, the condition of
    /// `__builtin_choose_expr`. `sizeof(h.z)` is not known.
    Value,
}

enum Step {
    Expr(ExprId, Asked),
    /// The object of a member access.
    Object(ExprId),
    Type(QualType),
    Args(ArgListId),
}

/// What clang's `canThrow` says of an expression.
enum Throws {
    Never,
    /// It depends on what is not known yet.
    Open,
    Certainly,
}

/// What is done to an array or pointer of a type that is not known in full.
enum Use {
    /// `*k`.
    Star,
    /// `!k`.
    Not,
    /// The array becomes a pointer: `+k`, `({ k; })`.
    Decay,
    /// `k[0]`.
    Subscript,
}

/// A type as it is written.
#[derive(Clone, Copy)]
struct Written {
    ty: QualType,
    /// `ty` is a part of the type that this alias template names, in the
    /// parameters of the template: the `U` of `template <class U, int N>
    /// using A = U[N]`.
    alias: Option<(TemplateNameId, ArgListId)>,
}

/// Whether an expression of `kind` is unsettled over an array, a pointer or a
/// function whose bound, pointee or parameters are not known: a binary
/// operator (`k + 0`, `k == p`, the comma of `(0, k)`), a compound assignment,
/// a conditional operator (`z ? k : k`, `k ?: k`), a call (`f(k)`), `&k`, and
/// the value of `sizeof(k)`. A subscript has an arm of its own in
/// [`Walk::expr`]. Every form that is on no list keeps the answer it has
/// without this walk: settled.
fn is_open_over_pointer(kind: ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::ConditionalOperator
            | ExprKind::BinaryConditionalOperator
            | ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::UnaryOperator
            | ExprKind::UnaryExprOrTypeTraitExpr
    )
}

/// Whether [`Walk::noexcept_value`] does not look at an expression of `kind`
/// nor into it.
fn is_unevaluated(kind: ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::UnaryExprOrTypeTraitExpr
            | ExprKind::CXXNoexceptExpr
            | ExprKind::TypeTraitExpr
            | ExprKind::ArrayTypeTraitExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::OffsetOfExpr
            | ExprKind::CXXPseudoDestructorExpr
            | ExprKind::BinaryConditionalOperator
    )
}

/// The walk of [`Sema::is_unsettled_expr`]: every expression reached is one
/// that makes the queried one unsettled if it is unsettled itself. A list,
/// not a recursion: an expression can be nested deeper than the stack.
struct Walk<'a, 's, 'd> {
    sema: &'a Sema<'s, 'd>,
    /// Which dependent class types are the current instantiation.
    current: &'a dyn Fn(QualType) -> bool,
    todo: Vec<Step>,
    children: Vec<ExprId>,
    types: FxHashSet<TypeId>,
    /// The classes that `current` said yes to.
    currents: FxHashSet<TypeId>,
    vars: FxHashSet<(DeclId, Asked)>,
    shared: FxHashSet<(ExprId, Asked)>,
    /// Answers of the walks that [`Walk::noexcept_value`] starts: of an
    /// operand ([`Asked::Type`]), of a `noexcept(e)` ([`Asked::Value`]).
    known: FxHashMap<(ExprId, Asked), bool>,
    unsettled: bool,
}

impl Sema<'_, '_> {
    /// Whether expression `e` has clang's `<dependent type>` although its
    /// type is computed here.
    ///
    /// An expression with an unsettled operand, or with an operand of
    /// dependent type, is unsettled, whatever its kind: [`Walk::expr`] names
    /// only the kinds for which clang answers otherwise. What starts it is a
    /// member of an object whose class is not the current instantiation
    /// (`h.p` with a member class `H`: a specialization of `H` can declare
    /// another `p`, [temp.dep.type]/10.3), and an operand of dependent type.
    pub(super) fn is_unsettled_expr(&self, e: ExprId, current: &dyn Fn(QualType) -> bool) -> bool {
        let mut walk = Walk::new(self, current);
        walk.todo.push(Step::Expr(e, Asked::Type));
        walk.run()
    }

    /// Whether the value of array bound `e` is unsettled, with every dependent
    /// class taken for one that is not the current instantiation: then an
    /// instantiation asks the written bound, and its number is not enough.
    pub(crate) fn is_unsettled_bound(&self, e: ExprId) -> bool {
        let mut walk = Walk::new(self, &|_| false);
        walk.todo.push(Step::Expr(e, Asked::Value));
        walk.run()
    }

    /// Whether `q` is written with a placeholder (`auto *`, `const auto &`,
    /// `X` for a class template `X`), deduced or not.
    fn is_written_placeholder(&self, mut q: QualType) -> bool {
        loop {
            q = match self.ast.types.view(q.ty()) {
                TypeView::Auto { .. } | TypeView::DeducedTemplateSpecialization { .. } => {
                    return true;
                }
                TypeView::Pointer(x)
                | TypeView::LValueRef(x)
                | TypeView::RValueRef(x)
                | TypeView::Paren(x)
                | TypeView::Atomic(x)
                | TypeView::MemberPointer { pointee: x, .. }
                | TypeView::ExtQual { base: x, .. }
                | TypeView::Attributed { modified: x, .. }
                | TypeView::Elaborated { named: x, .. } => x,
                TypeView::Function(p) => p.ret(),
                _ => return false,
            };
        }
    }

    /// Whether the bound of array type `q` is that of the initializer
    /// (`int a[] = {...}`).
    fn is_array_of_unwritten_bound(&self, mut q: QualType) -> bool {
        loop {
            q = match self.ast.types.view(q.ty()) {
                TypeView::ConstantArray(a) => return a.size_expr.is_none(),
                // As written, `(int[]){...}`.
                TypeView::IncompleteArray(_) => return true,
                TypeView::Paren(x)
                | TypeView::ExtQual { base: x, .. }
                | TypeView::Attributed { modified: x, .. } => x,
                TypeView::QualifiedArray { base, .. } => QualType::unqual(base),
                _ => return false,
            };
        }
    }

    /// The type written in `e`, a cast, a compound literal, a `va_arg` or a
    /// `new`.
    fn type_written_in(&self, e: ExprId) -> QualType {
        let x = &self.ast.exprs;
        match x.get(e).kind() {
            ExprKind::CompoundLiteralExpr => x.compound_literal_written_type(e),
            ExprKind::VAArgExpr => x.va_arg(e).1,
            ExprKind::CXXNewExpr => x.cast_written_type(e).unwrap_or(x.new_extra(e).allocated_ty),
            _ => x.cast_written_type(e).unwrap_or(self.ety(e)),
        }
    }

    /// The array and the index of subscript `e`.
    fn subscript_operands(&self, e: ExprId) -> (ExprId, ExprId) {
        let [a, b] = self.ast.exprs.operands(e);
        if self.is_subscript_index(a) { (b, a) } else { (a, b) }
    }

    /// Whether operand `i` of a subscript is the index, not the array.
    pub(super) fn is_subscript_index(&self, i: ExprId) -> bool {
        let t = &self.ast.types;
        !t.is_pointer(self.ety(i)) && !t.is_array(self.ety(i))
    }
}

impl<'a, 's, 'd> Walk<'a, 's, 'd> {
    fn new(sema: &'a Sema<'s, 'd>, current: &'a dyn Fn(QualType) -> bool) -> Self {
        Walk {
            sema,
            current,
            todo: Vec::new(),
            children: Vec::new(),
            types: FxHashSet::default(),
            currents: FxHashSet::default(),
            vars: FxHashSet::default(),
            shared: FxHashSet::default(),
            known: FxHashMap::default(),
            unsettled: false,
        }
    }

    /// Whether one of the steps to do is unsettled.
    fn run(&mut self) -> bool {
        while !self.unsettled
            && let Some(step) = self.todo.pop()
        {
            match step {
                Step::Expr(e, asked) => self.expr(e, asked),
                Step::Object(e) => self.object(e, Asked::Type),
                Step::Type(q) => self.written_type(q),
                Step::Args(l) => self.args(l),
            }
        }
        self.unsettled
    }

    /// An operand: its dependent type is enough.
    fn operand(&mut self, mut e: ExprId, asked: Asked) {
        let s = self.sema;
        loop {
            if s.ast.types.is_dependent(s.ety(e)) {
                self.unsettled = true;
                return;
            }
            if let Some(&unsettled) = self.known.get(&(e, asked)) {
                self.unsettled |= unsettled;
                return;
            }
            // The conversion of `p` to `bool` in `p ? 0 : 0`.
            if s.ast.exprs.get(e).kind() != ExprKind::ImplicitCastExpr {
                break;
            }
            e = s.ast.exprs.operand(e);
        }
        self.todo.push(Step::Expr(e, asked));
    }

    /// The operands of `e`. One that is an array, a pointer or a function
    /// does not count by its bound, pointee or parameters: only in the forms
    /// of [`is_open_over_pointer`].
    fn operands(&mut self, e: ExprId, asked: Asked) {
        let s = self.sema;
        let x = &s.ast.exprs;
        let open = is_open_over_pointer(x.get(e).kind());
        let mut children = std::mem::take(&mut self.children);
        x.children_into(e, &s.ast.lists, &mut children);
        for mut c in children.drain(..) {
            while !open && x.get(c).kind() == ExprKind::ImplicitCastExpr {
                c = x.operand(c);
            }
            if open || !self.points(c) {
                self.operand(c, asked);
            } else {
                self.built_in(c, Some(Use::Not), asked);
            }
        }
        self.children = children;
    }

    #[allow(clippy::too_many_lines)]
    fn expr(&mut self, e: ExprId, asked: Asked) {
        let s = self.sema;
        let x = &s.ast.exprs;
        let n = x.get(e);
        let ty = s.ety(e);
        let value = asked == Asked::Value;
        if value && n.deps().contains(ExprDeps::VALUE) {
            self.unsettled = true;
            return;
        }
        match self.known.get(&(e, asked)) {
            Some(false) => return,
            // Of a type: known as an operand only.
            Some(true) if value => {
                self.unsettled = true;
                return;
            }
            _ => {}
        }
        match n.kind() {
            ExprKind::UnaryOperator
                if !value
                    && matches!(
                        x.unary_op(e),
                        UnaryOp::Deref | UnaryOp::Plus | UnaryOp::LNot | UnaryOp::Extension
                    ) =>
            {
                self.built_in(e, None, Asked::Type);
            }
            ExprKind::StmtExpr if !value => self.built_in(e, None, Asked::Type),
            // The type of the operand, which the operand names or not: `*p`
            // and `!p` are settled for a `p` of type `C *`.
            ExprKind::UnaryOperator if x.unary_op(e) != UnaryOp::AddrOf => {
                self.todo.push(Step::Expr(x.operand(e), asked));
            }
            ExprKind::ParenExpr
            | ExprKind::ImplicitCastExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::ExprWithCleanups => self.todo.push(Step::Expr(x.operand(e), asked)),
            ExprKind::ArraySubscriptExpr => {
                let (array, index) = s.subscript_operands(e);
                self.operand(index, asked);
                self.todo.push(Step::Expr(array, asked));
            }
            ExprKind::StmtExpr => {
                if let Some(r) = s.stmt_expr_result(x.stmt_expr_body(e)) {
                    self.todo.push(Step::Expr(r, asked));
                }
            }
            // The operands not selected do not count.
            ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr => {
                if let Some(r) = self.selected(e) {
                    self.todo.push(Step::Expr(r, asked));
                }
            }
            // The first operand of `a ?: b`, the array of `auto [i] = a`:
            // shared, so walked once.
            ExprKind::OpaqueValueExpr => {
                if self.shared.insert((e, asked))
                    && let Some(source) = x.opaque_source(e)
                {
                    self.operand(source, asked);
                }
            }
            ExprKind::MemberExpr => {
                self.object(e, asked);
                if let Some(ty) = s.ast.decls.get(x.decl(e)).ty() {
                    self.todo.push(Step::Type(ty));
                }
            }
            ExprKind::DeclRefExpr => {
                self.name(e);
                self.declaration(x.decl(e), asked);
            }
            // The type is written: only a placeholder or an expression in it
            // depends on the operand.
            ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::CXXDynamicCastExpr
            | ExprKind::BuiltinBitCastExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::CompoundLiteralExpr
            | ExprKind::CXXNewExpr
            | ExprKind::ConvertVectorExpr
            | ExprKind::VAArgExpr => {
                let written = s.type_written_in(e);
                self.todo.push(Step::Type(written));
                if value
                    || s.is_written_placeholder(written)
                    || s.is_array_of_unwritten_bound(written)
                    || s.inst.concepts.new_auto_locs.contains_key(&e)
                {
                    self.operands(e, asked);
                }
            }
            // `initializer_list<int>{h.z}`, not the list alone.
            ExprKind::CXXStdInitializerListExpr
                if !value && let Some(written) = x.cast_written_type(e) =>
            {
                self.todo.push(Step::Type(written));
            }
            // `I()`.
            ExprKind::CXXScalarValueInitExpr => self.todo.push(Step::Type(ty)),
            // `z.~I()`.
            ExprKind::CXXPseudoDestructorExpr => {
                let (object, _, destroyed) = x.pseudo_destructor(e);
                self.operand(object, asked);
                self.todo.push(Step::Type(destroyed));
            }
            ExprKind::CXXNoexceptExpr => {
                if value {
                    self.noexcept_value(e);
                }
            }
            // The type is that of the operator.
            ExprKind::CXXDeleteExpr
            | ExprKind::CXXThrowExpr
            | ExprKind::CXXTypeidExpr
            | ExprKind::OffsetOfExpr
            | ExprKind::TypeTraitExpr
            | ExprKind::ArrayTypeTraitExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::ConceptSpecializationExpr
            | ExprKind::UnaryExprOrTypeTraitExpr => {
                // `throw e` has no value.
                if value && n.kind() != ExprKind::CXXThrowExpr {
                    self.value_of_operator(e);
                }
            }
            // A requires-expression has no operand here.
            _ => self.operands(e, asked),
        }
    }

    /// Whether `e` is an array, a pointer, a function or a pointer to a
    /// member.
    fn points(&self, e: ExprId) -> bool {
        let s = self.sema;
        let q = s.ety(e);
        let t = &s.ast.types;
        t.is_pointer(q)
            || t.is_array(q)
            || t.is_function(q)
            || crate::conv::scs::member_pointer_parts(s, q).is_some()
    }

    /// `*e`, `!e`, `+e` and `({ e; })`: clang builds these operators at the
    /// definition for an `e` that is an array or a pointer, also one with a
    /// bound or a pointee that is not known. `*k` and `!k` are settled for
    /// `int k[sizeof(h.z)]`, and so is `!p` for `__typeof__(h.z) *p`; `*p`
    /// is not, nor is `k[0]` (clang gives that one no type).
    ///
    /// With `last` it asks for `last` done to `e`. An operand that is no
    /// name and has no written type is asked for `asked`.
    fn built_in(&mut self, e: ExprId, last: Option<Use>, asked: Asked) {
        let s = self.sema;
        let x = &s.ast.exprs;
        // Down to the operand that has a declared or written type. A list:
        // operators can be nested deeper than the stack.
        let mut uses: Vec<Use> = last.into_iter().collect();
        let mut base = e;
        loop {
            // Each operand of a `noexcept` operator is asked for: once. A
            // conversion has the answer of its operand, not the type.
            if x.get(base).kind() != ExprKind::ImplicitCastExpr
                && let Some(&unsettled) = self.known.get(&(base, asked))
            {
                // In `h.p->p->p` it is the object, asked for already.
                let object = |walk: &mut Self| {
                    x.get(base).kind() == ExprKind::MemberExpr
                        && s.ast.decls.get(x.decl(base)).ty().is_none_or(|declared| {
                            !walk.started(|walk| walk.todo.push(Step::Type(declared)))
                        })
                };
                if !(unsettled && self.points(base)) || object(self) {
                    self.unsettled |= unsettled;
                    return;
                }
            }
            base = match x.get(base).kind() {
                ExprKind::ParenExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::ExprWithCleanups => x.operand(base),
                ExprKind::ImplicitCastExpr
                    if x.cast_kind(base) != CastKind::UserDefinedConversion =>
                {
                    x.operand(base)
                }
                ExprKind::UnaryOperator => {
                    match x.unary_op(base) {
                        UnaryOp::Deref => uses.push(Use::Star),
                        UnaryOp::LNot => uses.push(Use::Not),
                        UnaryOp::Plus => uses.push(Use::Decay),
                        // `!k++` for a pointer `k`: clang keeps its type.
                        op if op == UnaryOp::Extension || op.is_inc_dec() => {}
                        _ => break,
                    }
                    x.operand(base)
                }
                ExprKind::ArraySubscriptExpr => {
                    let (array, index) = s.subscript_operands(base);
                    self.operand(index, Asked::Type);
                    uses.push(Use::Subscript);
                    array
                }
                ExprKind::StmtExpr => {
                    let Some(r) = s.stmt_expr_result(x.stmt_expr_body(base)) else { return };
                    uses.push(Use::Decay);
                    r
                }
                ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr => {
                    let Some(r) = self.selected(base) else { return };
                    r
                }
                _ => break,
            };
        }
        match self.type_of_name(base) {
            Some((w, deduced)) => self.used(base, w, deduced, uses),
            None => self.todo.push(Step::Expr(base, asked)),
        }
    }

    /// `base` of type `w`, and `uses` done to it, the last one first.
    fn used(&mut self, base: ExprId, mut w: Written, deduced: bool, mut uses: Vec<Use>) {
        let s = self.sema;
        // Whether the type is a pointer to `w`, not `w`.
        let mut pointer = s.ast.exprs.get(base).kind() == ExprKind::CXXNewExpr;
        while let Some(last) = uses.pop() {
            let whole = w;
            if !pointer {
                let Some(outer) = self.outermost(w) else {
                    self.todo.push(Step::Expr(base, Asked::Type));
                    return;
                };
                w.alias = outer.alias;
                w.ty = match s.ast.types.view(outer.ty.ty()) {
                    TypeView::Pointer(to) => to,
                    TypeView::ConstantArray(a) => a.elem,
                    TypeView::IncompleteArray(elem)
                    | TypeView::VariableArray { elem, .. }
                    | TypeView::DependentSizedArray { elem, .. } => elem,
                    // A function is a pointer to itself: `!f`, `*f`, `**f`.
                    TypeView::Function(_) | TypeView::MemberPointer { .. }
                        if matches!(last, Use::Not) =>
                    {
                        return;
                    }
                    TypeView::Function(_) if !matches!(last, Use::Subscript) => {
                        w = whole;
                        continue;
                    }
                    // The operator can be an overloaded one.
                    _ if !matches!(last, Use::Decay) => break,
                    _ => {
                        w = whole;
                        continue;
                    }
                };
            }
            match last {
                Use::Star => pointer = false,
                Use::Not => return,
                Use::Decay => pointer = true,
                // `k[0]` has the type of an element that is not known, and
                // none if only the bound is not known.
                Use::Subscript => {
                    if !self.started(|walk| walk.written(w)) {
                        w = whole;
                        break;
                    }
                    pointer = false;
                }
            }
        }
        // The initializer counts too: `auto`, `int k[] = {h.z}`.
        if deduced || s.is_written_placeholder(w.ty) || s.is_array_of_unwritten_bound(w.ty) {
            self.todo.push(Step::Expr(base, Asked::Type));
        } else {
            self.written(w);
        }
    }

    /// The declared type of what `e` names, or the type written in `e`, for
    /// a `new` that of the object, and whether a part of it is deduced.
    /// `None` where all of it is, or for an `e` of another kind.
    fn type_of_name(&mut self, e: ExprId) -> Option<(Written, bool)> {
        let s = self.sema;
        let x = &s.ast.exprs;
        let mut deduced = s.inst.concepts.new_auto_locs.contains_key(&e);
        let ty = match x.get(e).kind() {
            ExprKind::DeclRefExpr if s.ast.decls.binding_decomp(x.decl(e)).is_none() => {
                self.name(e);
                let d = x.decl(e);
                let ty = s.ast.decls.get(d).ty()?;
                match s.ast.decls.var(d).map_or(VarPlaceholder::None, |v| v.spec.placeholder()) {
                    VarPlaceholder::None => ty,
                    // `auto *k` is a pointer. Without the written type, `auto
                    // k` is taken for one too.
                    VarPlaceholder::Auto => {
                        deduced = true;
                        s.ast.decls.written_decl_type(d).unwrap_or(ty)
                    }
                    VarPlaceholder::DecltypeAuto | VarPlaceholder::GnuAutoType => return None,
                }
            }
            ExprKind::MemberExpr => {
                // Not at once: that would nest for each `->` of a chain.
                self.todo.push(Step::Object(e));
                s.ast.decls.get(x.decl(e)).ty()?
            }
            ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::BuiltinBitCastExpr
            | ExprKind::CXXScalarValueInitExpr
            | ExprKind::CompoundLiteralExpr
            | ExprKind::CXXNewExpr
            | ExprKind::VAArgExpr => s.type_written_in(e),
            _ => return None,
        };
        let w = Written { ty, alias: None };
        if x.get(e).kind() == ExprKind::CXXNewExpr {
            return Some((w, deduced));
        }
        let outer = self.outermost(w)?;
        let w = match s.ast.types.view(outer.ty.ty()) {
            TypeView::LValueRef(to) | TypeView::RValueRef(to) => Written { ty: to, ..outer },
            _ => w,
        };
        Some((w, deduced))
    }

    /// `w` without the typedefs, attributes and alias templates around it.
    /// `None` for a placeholder, and where an alias template does not say
    /// which argument it is.
    fn outermost(&mut self, mut w: Written) -> Option<Written> {
        let s = self.sema;
        let t = &s.ast.types;
        loop {
            w.ty = match t.view(w.ty.ty()) {
                TypeView::Auto { .. } | TypeView::DeducedTemplateSpecialization { .. } => {
                    return None;
                }
                TypeView::QualifiedArray { base, .. } => QualType::unqual(base),
                TypeView::ExtQual { base: x, .. } | TypeView::Attributed { modified: x, .. } => x,
                // `__typeof__(h.z)` can be a class.
                TypeView::TypeOf { operand: TypeOfOperand::Expr(_), .. }
                | TypeView::Decltype { .. }
                    if self.started(|walk| walk.written(w)) =>
                {
                    return Some(w);
                }
                TypeView::TemplateSpecialization {
                    name,
                    args,
                    alias: true,
                    underlying: Some(_),
                    ..
                } if w.alias.is_none() => {
                    w.alias = Some((name, args));
                    s.aliased_type(name)?
                }
                // A parameter of the alias template: its argument, or its
                // default argument, in the parameters before it.
                TypeView::CanonTemplateTypeParm { index, pack: false, .. }
                    if let Some((name, args)) = w.alias =>
                {
                    let given = t.args(args).get(index as usize).copied();
                    if given.is_some() {
                        w.alias = None;
                    }
                    let given = given.or_else(|| s.alias_default(name, index as usize))?;
                    let ArgView::Type(given) = given.view() else { return None };
                    given
                }
                _ => {
                    let next = t.desugar_once(w.ty);
                    if next == w.ty {
                        return Some(w);
                    }
                    next
                }
            };
        }
    }

    /// What is written in `w`.
    fn written(&mut self, w: Written) {
        match w.alias {
            None => self.todo.push(Step::Type(w.ty)),
            Some((name, args)) => self.alias_args(Some(w.ty), name, args),
        }
    }

    /// The operand that `__builtin_choose_expr` or `_Generic` selects, and
    /// what it selects by. `None` if that is not known.
    fn selected(&mut self, e: ExprId) -> Option<ExprId> {
        let x = &self.sema.ast.exprs;
        if x.get(e).kind() == ExprKind::ChooseExpr {
            self.operand(x.choose_operands(e)[0], Asked::Value);
        } else {
            self.selection(e);
        }
        let selected = x.selected_operand(e);
        self.unsettled |= selected.is_none();
        selected
    }

    /// What the value of `sizeof`, `typeid`, a trait or a concept-id
    /// depends on beside its type.
    fn value_of_operator(&mut self, e: ExprId) {
        let s = self.sema;
        let x = &s.ast.exprs;
        // `sizeof(e)` asks for the type of `e` only.
        let size = x.get(e).kind() == ExprKind::UnaryExprOrTypeTraitExpr;
        self.operands(e, if size { Asked::Type } else { Asked::Value });
        match x.get(e).kind() {
            ExprKind::UnaryExprOrTypeTraitExpr => {
                if let Some(t) = x.trait_type_arg(e) {
                    self.known_type(t);
                }
            }
            ExprKind::TypeTraitExpr => {
                for t in s.ast.lists.iter::<QualType>(x.type_trait_args(e)) {
                    self.known_type(t);
                }
            }
            ExprKind::ArrayTypeTraitExpr => self.known_type(x.array_trait_type(e)),
            ExprKind::ConceptSpecializationExpr => {
                self.todo.extend(x.concept_spec_args(e).map(Step::Args));
            }
            _ => {}
        }
    }

    /// What `_Generic` selects by.
    fn selection(&mut self, e: ExprId) {
        let s = self.sema;
        let x = &s.ast.exprs;
        match x.generic_control(e, &s.ast.lists) {
            GenericControl::Expr(c) if s.ast.types.is_dependent(s.ety(c)) => self.unsettled = true,
            // An array is a pointer there.
            GenericControl::Expr(c) => self.built_in(c, Some(Use::Decay), Asked::Type),
            GenericControl::Type(t, _) => self.known_type(t),
        }
        for t in x.generic_assocs(e, &s.ast.lists).iter().filter_map(|a| a.ty) {
            self.known_type(t);
        }
    }

    /// `noexcept(x)`: the value depends on `x` only through whether `x` can
    /// throw (clang's `Sema::canThrow`). Something in `x` that throws for
    /// certain settles it. Otherwise it is open with a call or an operator
    /// of unsettled type in `x`, or with a member that is not known:
    /// `noexcept(sizeof(h.z))` is settled, `noexcept(h.z)` is not.
    fn noexcept_value(&mut self, e: ExprId) {
        let s = self.sema;
        let operand = s.ast.exprs.noexcept_operand(e);
        // Operands first: the answer for one is part of the next.
        let mut nodes = vec![operand];
        let mut next = 0;
        while let Some(&n) = nodes.get(next) {
            next += 1;
            if !is_unevaluated(s.ast.exprs.get(n).kind()) {
                s.ast.exprs.children_into(n, &s.ast.lists, &mut nodes);
            }
        }
        for n in nodes.drain(..).rev() {
            self.asks(n, Asked::Type);
        }
        nodes.push(operand);
        let mut open = false;
        while let Some(n) = nodes.pop() {
            match self.throws(n, &mut nodes) {
                Throws::Never => {}
                Throws::Open => open = true,
                Throws::Certainly => {
                    open = false;
                    break;
                }
            }
        }
        self.known.insert((e, Asked::Value), open);
        self.unsettled = open;
    }

    /// Whether `n` can throw apart from its operands. Those that count go
    /// to `nodes`.
    #[allow(clippy::too_many_lines)]
    fn throws(&mut self, n: ExprId, nodes: &mut Vec<ExprId>) -> Throws {
        let s = self.sema;
        let x = &s.ast.exprs;
        let kind = x.get(n).kind();
        let open = match kind {
            _ if is_unevaluated(kind) => return Throws::Never,
            ExprKind::CXXTypeidExpr => {
                return if self.asks(n, Asked::Value) { Throws::Open } else { Throws::Never };
            }
            ExprKind::DeclRefExpr => {
                return if self.started(|w| w.qualified(n)) { Throws::Open } else { Throws::Never };
            }
            // What is not known is not looked into.
            ExprKind::MemberExpr if self.started(|w| w.object(n, Asked::Type)) => {
                return Throws::Open;
            }
            ExprKind::ChooseExpr | ExprKind::GenericSelectionExpr => {
                let open = if kind == ExprKind::ChooseExpr {
                    self.asks(n, Asked::Value)
                } else {
                    self.started(|w| w.selection(n))
                };
                if open {
                    return Throws::Open;
                }
                nodes.extend(x.selected_operand(n));
                return Throws::Never;
            }
            // `Q(e)`, `int{e}`: neither the type nor the constructor is
            // known before the operands are.
            ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::CXXScalarValueInitExpr => {
                if self.asks(n, Asked::Type) || self.started(|w| w.operands(n, Asked::Type)) {
                    return Throws::Open;
                }
                false
            }
            // An atomic builtin is a call before its operands are known.
            ExprKind::AtomicExpr => {
                if !self.asks(n, Asked::Type) {
                    return Throws::Never;
                }
                true
            }
            // A conversion or a new-initializer: not chosen yet.
            ExprKind::CXXConstructExpr | ExprKind::CXXBindTemporaryExpr
                if self.asks(n, Asked::Type) =>
            {
                self.written_operands(n, nodes);
                return Throws::Never;
            }
            ExprKind::CXXNewExpr => {
                let open = self.asks(n, Asked::Type);
                // The allocation function is not chosen: it can throw.
                let placement = x.new_extra(n).placement;
                if !open
                    && placement.is_some_and(|p| {
                        s.ast.lists.iter::<ExprId>(p).any(|a| self.asks(a, Asked::Type))
                    })
                {
                    return Throws::Certainly;
                }
                open
            }
            ExprKind::CallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::ArraySubscriptExpr
            | ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::UnaryOperator
            | ExprKind::CStyleCastExpr
            | ExprKind::CXXStaticCastExpr => self.asks(n, Asked::Type),
            // `!p` is settled for `__typeof__(h.z) *p`, but it reads `p`, an
            // expression of a type that is not known.
            ExprKind::ImplicitCastExpr
                if matches!(
                    x.cast_kind(n),
                    CastKind::LValueToRValue
                        | CastKind::ArrayToPointerDecay
                        | CastKind::FunctionToPointerDecay
                ) && self.points(x.operand(n)) =>
            {
                self.started(|w| w.built_in(x.operand(n), Some(Use::Decay), Asked::Type))
            }
            ExprKind::CXXDynamicCastExpr => {
                self.asks(n, Asked::Type)
                    || x.get(n).value_category() != ValueCategory::PRValue
                        && self.asks(x.operand(n), Asked::Type)
            }
            ExprKind::CXXDeleteExpr => {
                let object = x.delete_operand(n);
                let deleted = s.ast.types.pointee(s.ety(object));
                deleted.is_none_or(|t| s.ast.types.is_dependent(t))
                    || self.asks(object, Asked::Type)
            }
            _ => false,
        };
        if open {
            self.written_operands(n, nodes);
            return Throws::Open;
        }
        if s.throws_itself(n) {
            return Throws::Certainly;
        }
        match kind {
            ExprKind::CXXDefaultArgExpr => nodes.extend(s.ast.default_arg_expr(n)),
            ExprKind::CXXDefaultInitExpr => nodes.extend(s.ast.default_init_expr(n)),
            // These read a pointer `p` of type `C *` at the definition
            // (`!p`, `p->m`), which has an unknown type then: open.
            ExprKind::ImplicitCastExpr if s.ast.types.is_dependent(s.ety(n)) => {
                x.children_into(n, &s.ast.lists, nodes);
                return Throws::Open;
            }
            ExprKind::ImplicitCastExpr
            | ExprKind::ParenExpr
            | ExprKind::UnaryOperator
            | ExprKind::MemberExpr => x.children_into(n, &s.ast.lists, nodes),
            // `(int)o`: the conversion function that kiln chose for an `o`
            // whose type is not known is no call yet.
            _ => {
                let mut operands = Vec::new();
                x.children_into(n, &s.ast.lists, &mut operands);
                if operands.iter().any(|&c| self.asks(c, Asked::Type)) {
                    self.written_operands(n, nodes);
                } else {
                    nodes.append(&mut operands);
                }
            }
        }
        Throws::Never
    }

    /// The operands of `n` as written: with `n` not known, clang has no
    /// conversion, temporary or default argument for them yet.
    fn written_operands(&self, n: ExprId, nodes: &mut Vec<ExprId>) {
        let s = self.sema;
        let x = &s.ast.exprs;
        let converted = |e: ExprId| {
            Some(e).filter(|&e| {
                x.get(e).kind().is_cast()
                    && x.cast_kind(e) == CastKind::UserDefinedConversion
                    && x.get(x.operand(e)).kind() == ExprKind::CXXMemberCallExpr
            })
        };
        let mut todo = Vec::new();
        match converted(n) {
            Some(n) => todo.push(x.member_call_object(x.operand(n))),
            None => x.children_into(n, &s.ast.lists, &mut todo),
        }
        while let Some(c) = todo.pop() {
            match x.get(c).kind() {
                ExprKind::CXXDefaultArgExpr => {}
                ExprKind::ImplicitCastExpr if converted(c).is_some() => {
                    todo.push(x.member_call_object(x.operand(c)));
                }
                ExprKind::ImplicitCastExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::CXXConstructExpr => x.children_into(c, &s.ast.lists, &mut todo),
                _ => nodes.push(c),
            }
        }
    }

    /// The answer for operand `e` alone.
    fn asks(&mut self, e: ExprId, asked: Asked) -> bool {
        if let Some(&known) = self.known.get(&(e, asked)) {
            return known;
        }
        let unsettled = self.started(|w| w.operand(e, asked));
        self.known.insert((e, asked), unsettled);
        unsettled
    }

    /// The answer of a walk of its own that begins with `start`.
    fn started(&mut self, start: impl FnOnce(&mut Self)) -> bool {
        let mut walk = Walk::new(self.sema, self.current);
        walk.known = std::mem::take(&mut self.known);
        start(&mut walk);
        let unsettled = walk.run();
        self.known = walk.known;
        unsettled
    }

    /// Whether the member that `b.m` or `b->m` names is known: `b` as
    /// written, and as converted to a base class.
    fn object(&mut self, e: ExprId, asked: Asked) {
        let s = self.sema;
        let x = &s.ast.exprs;
        let t = &s.ast.types;
        self.name(e);
        let mut b = x.operand(e);
        let class = loop {
            let class = s.member_object_type(s.ety(b));
            // `m` of an anonymous union is a member of its class.
            let dependent = t.is_dependent(class)
                && !t.as_record(class).is_some_and(|c| s.ast.is_anonymous_record(c));
            if dependent && !self.is_current(class) {
                self.unsettled = true;
                return;
            }
            if x.get(b).kind() != ExprKind::ImplicitCastExpr {
                break Some(class).filter(|_| dependent);
            }
            b = x.operand(b);
        };
        let m = x.decl(e);
        if let Some(class) = class {
            let implicit = x.get(b).kind() == ExprKind::CXXThisExpr && x.this_is_implicit(b);
            // A member function has a type once it is called for an object
            // whose type is known; a static one named alone has no object.
            if s.ast.decls.function(m).is_some() {
                self.unsettled = !(implicit && s.is_static_method(m));
                return;
            }
            // `this->m` with an `m` of a base class, beside a base of
            // dependent type: that base can have an `m` too. A qualified or
            // unqualified name was looked up for good.
            let extra = x.decl_ref_extra(e);
            if !implicit
                && extra.is_none_or(|x| x.qualifier.is_none())
                && self.can_be_hidden(extra.and_then(|x| x.found_decl).unwrap_or(m), class)
            {
                self.unsettled = true;
                return;
            }
        }
        if asked == Asked::Type && x.get(e).has(ExprFlags::ARROW) {
            // The object is `*b`, also for an array `b`.
            self.built_in(b, Some(Use::Star), Asked::Type);
        } else {
            self.todo.push(Step::Expr(b, asked));
        }
    }

    /// Whether dependent class `class` is the current instantiation.
    fn is_current(&mut self, class: QualType) -> bool {
        self.currents.contains(&class.ty())
            || (self.current)(class) && self.currents.insert(class.ty())
    }

    /// Whether member `m` found in `class`, the current instantiation, is of
    /// a base, and a base of dependent type can have another.
    fn can_be_hidden(&self, m: DeclId, class: QualType) -> bool {
        let s = self.sema;
        let Some(class) = s.current_instantiation_record(class) else { return true };
        let own = s.ast.decls.get(m).ctx().is_some_and(|x| s.ast.first(x) == s.ast.first(class));
        let def = s.ast.definition(class).unwrap_or(class);
        !own && s.dependent_base_answer(def, 0) != DependentBaseAnswer::No
    }

    /// The qualifier and the template arguments of a name.
    fn name(&mut self, e: ExprId) {
        let extra = self.sema.ast.exprs.decl_ref_extra(e);
        self.todo.extend(extra.and_then(|x| x.template_args).map(Step::Args));
        self.qualified(e);
    }

    /// The qualifier of a name: a class that is not the current
    /// instantiation can have another member of the name (`L::f` with a
    /// local class `L`).
    fn qualified(&mut self, e: ExprId) {
        let s = self.sema;
        let Some(q) = s.ast.exprs.decl_ref_extra(e).and_then(|x| x.qualifier) else { return };
        if let Nns::Type { ty, .. } = s.ast.types.nns_view(q)
            && s.ast.types.is_dependent(ty)
            && !self.is_current(ty)
        {
            self.unsettled = true;
        }
        self.qualifier(q);
    }

    fn qualifier(&mut self, q: NnsId) {
        let t = &self.sema.ast.types;
        let mut cur = Some(q);
        while let Some(q) = cur {
            if let Nns::Type { ty, .. } = t.nns_view(q) {
                self.todo.push(Step::Type(ty));
            }
            cur = t.nns_prefix(q);
        }
    }

    /// A variable or function: its declared type, and the initializer that
    /// its type is deduced from.
    fn declaration(&mut self, d: DeclId, asked: Asked) {
        let s = self.sema;
        let d = s.ast.decls.binding_decomp(d).unwrap_or(d);
        let Some(ty) = s.ast.decls.get(d).ty() else { return };
        self.todo.push(Step::Type(ty));
        let Some((init, spec)) = s.ast.decls.var(d).and_then(|v| Some((v.init?, v.spec))) else {
            return;
        };
        let deduced = spec.placeholder() != VarPlaceholder::None
            || s.is_written_placeholder(ty)
            || s.is_array_of_unwritten_bound(ty);
        // The value of a constant is its initializer's, a reference is what
        // its initializer names. Of the `const` variables these are the
        // integers and enumerators that are not `volatile`, and the
        // `constexpr` ones.
        let t = &s.ast.types;
        let quals = t.effective_quals(ty);
        let constant = t.is_reference(ty)
            || quals.is_const()
                && !quals.is_volatile()
                && (spec.is_constexpr() || s.is_integral_or_enum(ty));
        let asked = match asked {
            Asked::Value if constant => Asked::Value,
            _ if deduced => Asked::Type,
            _ => return,
        };
        if self.vars.insert((d, asked)) {
            self.operand(init, asked);
        }
    }

    /// A type an operator asks about: a dependent one is not known.
    fn known_type(&mut self, q: QualType) {
        if self.sema.ast.types.is_dependent(q) {
            self.unsettled = true;
        } else {
            self.todo.push(Step::Type(q));
        }
    }

    fn args(&mut self, l: ArgListId) {
        for a in self.sema.ast.types.args(l) {
            self.arg(*a);
        }
    }

    fn arg(&mut self, a: TemplateArg) {
        match a.view() {
            ArgView::Type(t) => self.todo.push(Step::Type(t)),
            ArgView::Expr { expr, .. } => self.operand(expr, Asked::Value),
            ArgView::Pack(l) => self.todo.push(Step::Args(l)),
            _ => {}
        }
    }

    /// The arguments `l` of alias template `name` that the type it names,
    /// or a `part` of that type, mentions (`template <class U> using Id =
    /// U`): that type does not keep how they are written.
    fn alias_args(&mut self, part: Option<QualType>, name: TemplateNameId, l: ArgListId) {
        let s = self.sema;
        let args = s.ast.types.args(l);
        let used = match part {
            Some(part) => s.used_alias_args_in(part, name, args, 0),
            None => s.used_alias_args(name, args, 0),
        };
        for (i, &a) in args.iter().enumerate() {
            if used.is_none_or(|used| used >> i & 1 != 0) {
                self.arg(a);
            }
        }
    }

    /// The expressions written in a type that is known here, also in the one
    /// a typedef names: `__typeof__(h.z)`, `int[sizeof(h.z)]`. A dependent
    /// type says itself what it is.
    fn written_type(&mut self, q: QualType) {
        let t = &self.sema.ast.types;
        if t.is_dependent(q) || !self.types.insert(q.ty()) {
            return;
        }
        match t.view(q.ty()) {
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::UnaryTransform { base: x, .. }
            | TypeView::Typedef { underlying: x, .. }
            | TypeView::Using { underlying: x, .. }
            | TypeView::TypeOf { operand: TypeOfOperand::Type(x), .. } => {
                self.todo.push(Step::Type(x));
            }
            // `int[sizeof(h.z)]` as a parameter is an `int *`.
            TypeView::Decayed { adjusted, .. } => self.todo.push(Step::Type(adjusted)),
            TypeView::QualifiedArray { base, .. } => {
                self.todo.push(Step::Type(QualType::unqual(base)));
            }
            TypeView::MemberPointer { pointee, class } => {
                self.todo.push(Step::Type(pointee));
                self.todo.push(Step::Type(QualType::unqual(class)));
            }
            TypeView::ConstantArray(a) => {
                self.todo.push(Step::Type(a.elem));
                if let Some(n) = a.size_expr {
                    self.operand(n, Asked::Value);
                }
            }
            TypeView::Function(p) => {
                self.todo.push(Step::Type(p.ret()));
                self.todo.extend(t.params(&p).iter().map(|&q| Step::Type(q)));
                if let ExcSpec::NoexceptExpr { expr, .. } = t.exc_spec(&p) {
                    self.operand(expr, Asked::Value);
                }
            }
            TypeView::Elaborated { nns, named, .. } => {
                self.todo.push(Step::Type(named));
                if let Some(n) = nns {
                    self.qualifier(n);
                }
            }
            TypeView::TemplateSpecialization { name, args, alias, underlying } => {
                // An alias template is the type it names: an argument it
                // drops does not count.
                match underlying {
                    Some(t) if alias => {
                        self.todo.push(Step::Type(t));
                        self.alias_args(None, name, args);
                    }
                    _ => self.todo.push(Step::Args(args)),
                }
            }
            // Only the type of the operand is asked for.
            TypeView::TypeOf { operand: TypeOfOperand::Expr(e), .. } => {
                self.operand(e, Asked::Type);
            }
            _ => {
                let mut written = Vec::new();
                t.written_exprs(q, &mut written);
                for e in written {
                    self.operand(e, Asked::Value);
                }
            }
        }
    }
}
