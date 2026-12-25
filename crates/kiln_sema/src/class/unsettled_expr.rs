//! Whether clang knows the type of an expression of a template's pattern
//! (spec/sema-templates.md "The first name of a member access's qualifier",
//! WP-6021).

use kiln_ast::decl::VarPlaceholder;
use kiln_ast::expr::{ExprDeps, ExprKind, GenericControl, UnaryOp};
use kiln_ast::ids::{ArgListId, NnsId, TypeId};
use kiln_ast::types::{ArgView, ExcSpec, Nns, TypeOfOperand, TypeView};
use kiln_ast::written_refs::DependentBaseAnswer;
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::fx::FxHashSet;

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
    Type(QualType),
    Args(ArgListId),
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
    /// The object classes that `current` said yes to.
    currents: FxHashSet<TypeId>,
    vars: FxHashSet<(DeclId, Asked)>,
    shared: FxHashSet<(ExprId, Asked)>,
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
        let mut walk = Walk {
            sema: self,
            current,
            todo: vec![Step::Expr(e, Asked::Type)],
            children: Vec::new(),
            types: FxHashSet::default(),
            currents: FxHashSet::default(),
            vars: FxHashSet::default(),
            shared: FxHashSet::default(),
            unsettled: false,
        };
        while let Some(step) = walk.todo.pop() {
            match step {
                Step::Expr(e, asked) => walk.expr(e, asked),
                Step::Type(q) => walk.written_type(q),
                Step::Args(l) => walk.args(l),
            }
            if walk.unsettled {
                return true;
            }
        }
        false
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
                TypeView::Paren(x)
                | TypeView::ExtQual { base: x, .. }
                | TypeView::Attributed { modified: x, .. } => x,
                TypeView::QualifiedArray { base, .. } => QualType::unqual(base),
                _ => return false,
            };
        }
    }

    /// Whether operand `i` of a subscript is the index, not the array.
    pub(super) fn is_subscript_index(&self, i: ExprId) -> bool {
        let t = &self.ast.types;
        !t.is_pointer(self.ety(i)) && !t.is_array(self.ety(i))
    }
}

impl Walk<'_, '_, '_> {
    /// An operand: its dependent type is enough.
    fn operand(&mut self, mut e: ExprId, asked: Asked) {
        let s = self.sema;
        loop {
            if s.ast.types.is_dependent(s.ety(e)) {
                self.unsettled = true;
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

    fn operands(&mut self, e: ExprId, asked: Asked) {
        let s = self.sema;
        let mut children = std::mem::take(&mut self.children);
        s.ast.exprs.children_into(e, &s.ast.lists, &mut children);
        for c in children.drain(..) {
            self.operand(c, asked);
        }
        self.children = children;
    }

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
        match n.kind() {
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
                let [a, b] = x.operands(e);
                let (array, index) = if s.is_subscript_index(a) { (b, a) } else { (a, b) };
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
                if n.kind() == ExprKind::ChooseExpr {
                    self.operand(x.choose_operands(e)[0], Asked::Value);
                } else {
                    match x.generic_control(e, &s.ast.lists) {
                        GenericControl::Expr(c) => self.operand(c, Asked::Type),
                        GenericControl::Type(t, _) => self.known_type(t),
                    }
                }
                match x.selected_operand(e) {
                    Some(r) => self.todo.push(Step::Expr(r, asked)),
                    None => self.unsettled = true,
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
            ExprKind::MemberExpr => self.member(e, asked),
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
                let written = match n.kind() {
                    ExprKind::CompoundLiteralExpr => x.compound_literal_written_type(e),
                    ExprKind::VAArgExpr => x.va_arg(e).1,
                    ExprKind::CXXNewExpr => {
                        x.cast_written_type(e).unwrap_or(x.new_extra(e).allocated_ty)
                    }
                    _ => x.cast_written_type(e).unwrap_or(ty),
                };
                self.todo.push(Step::Type(written));
                if value
                    || s.is_written_placeholder(written)
                    || s.inst.concepts.new_auto_locs.contains_key(&e)
                {
                    self.operands(e, asked);
                }
            }
            // The type is that of the operator.
            ExprKind::CXXDeleteExpr
            | ExprKind::CXXThrowExpr
            | ExprKind::CXXTypeidExpr
            | ExprKind::CXXNoexceptExpr
            | ExprKind::OffsetOfExpr
            | ExprKind::TypeTraitExpr
            | ExprKind::ArrayTypeTraitExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::ConceptSpecializationExpr
            | ExprKind::UnaryExprOrTypeTraitExpr => {
                if value {
                    self.value_of_operator(e);
                }
            }
            // A requires-expression has no operand here.
            _ => self.operands(e, asked),
        }
    }

    /// What the value of `sizeof`, `noexcept`, a trait or a concept-id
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

    /// `b.m` or `b->m`: `b` as written, and as converted to a base class.
    fn member(&mut self, e: ExprId, asked: Asked) {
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
            if dependent && !self.currents.contains(&class.ty()) {
                if !(self.current)(class) {
                    self.unsettled = true;
                    return;
                }
                self.currents.insert(class.ty());
            }
            if x.get(b).kind() != ExprKind::ImplicitCastExpr {
                break Some(class).filter(|_| dependent);
            }
            b = x.operand(b);
        };
        let m = x.decl(e);
        if let Some(class) = class {
            let implicit = x.get(b).kind() == ExprKind::CXXThisExpr && x.this_is_implicit(b);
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
        if let Some(ty) = s.ast.decls.get(m).ty() {
            self.todo.push(Step::Type(ty));
        }
        self.todo.push(Step::Expr(b, asked));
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
        let s = self.sema;
        if let Some(extra) = s.ast.exprs.decl_ref_extra(e) {
            self.todo.extend(extra.template_args.map(Step::Args));
            if let Some(q) = extra.qualifier {
                self.qualifier(q);
            }
        }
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
        // A constant's value is its initializer's.
        let asked = match asked {
            Asked::Value if s.ast.types.effective_quals(ty).is_const() => Asked::Value,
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
            match a.view() {
                ArgView::Type(t) => self.todo.push(Step::Type(t)),
                ArgView::Expr { expr, .. } => self.operand(expr, Asked::Value),
                ArgView::Pack(l) => self.todo.push(Step::Args(l)),
                _ => {}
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
            | TypeView::Decayed { original: x, .. }
            | TypeView::UnaryTransform { base: x, .. }
            | TypeView::Typedef { underlying: x, .. }
            | TypeView::Using { underlying: x, .. }
            | TypeView::TypeOf { operand: TypeOfOperand::Type(x), .. } => {
                self.todo.push(Step::Type(x));
            }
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
            TypeView::TemplateSpecialization { args, alias, underlying, .. } => {
                self.todo.push(Step::Args(args));
                self.todo.extend(underlying.filter(|_| alias).map(Step::Type));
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
