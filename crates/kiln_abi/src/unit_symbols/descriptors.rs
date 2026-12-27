//! The types other than classes whose type descriptors a unit asks for.
//!
//! A class has its rows where it is declared. Any other type has a
//! descriptor (`_ZTI`, `_ZTS`) only where an expression, a handler or an
//! exception specification asks for one, or the descriptor of a pointer or
//! pointer to member refers to it.

use kiln_ast::Ast;
use kiln_ast::expr::{ExprKind, TypeidOperand};
use kiln_ast::ids::{ExprId, QualType, StmtId};
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::{ExcSpec, TypeView};
use kiln_source::fx::FxHashSet;

/// The types without a class definition whose descriptors `ast` asks for,
/// canonical and without qualifiers, in the order they are found. Dependent
/// types are left out: the instantiations ask for theirs.
///
/// `gnu` tells how a handler and an exception specification name a reference
/// to an array or a function: g++ takes it for the pointer the type decays to
/// (`_ZTIP1I` for `catch (const I (&)[2])`, `_ZTIA2_1I` in clang).
///
/// The descriptor can be of a type the unit does not write, such as `I[2]`
/// for `typeid(const I (*)[2])`. Such a type is looked up and not made: when
/// the unit does not hold it, its descriptor has no row, and neither has the
/// type as written, whose descriptor no compiler defines.
pub(super) fn asked_for(ast: &Ast, gnu: bool) -> Vec<QualType> {
    let mut found = Found { ast, gnu, seen: FxHashSet::default(), out: Vec::new() };
    for i in 1..=ast.exprs.len() {
        let e = ExprId::new(u32::try_from(i).unwrap_or(u32::MAX));
        match ast.exprs.get(e).kind() {
            ExprKind::CXXTypeidExpr => found.operand(match ast.exprs.typeid_operand(e) {
                TypeidOperand::Type(t) => t,
                TypeidOperand::Expr(x) => ast.exprs.get(x).ty(),
            }),
            ExprKind::CXXThrowExpr => {
                if let Some(x) = ast.exprs.throw_operand(e) {
                    found.operand(ast.exprs.get(x).ty());
                }
            }
            _ => {}
        }
    }
    for i in 1..=ast.stmts.len() {
        let s = StmtId::new(u32::try_from(i).unwrap_or(u32::MAX));
        if ast.stmts.get(s).kind() == StmtKind::CXXCatchStmt
            && let Some(t) = ast.stmts.catch_var(s).and_then(|v| ast.decls.get(v).ty())
            && !found.decayed(t)
        {
            found.operand(t);
        }
    }
    for d in ast.decls.ids().filter(|&d| ast.decls.get(d).kind().is_function()) {
        if let Some(p) = ast.decls.get(d).ty().and_then(|t| ast.types.proto(t))
            && let ExcSpec::Dynamic(types) = ast.types.exc_spec(p)
        {
            for &t in ast.types.type_list_types(types) {
                if !found.decayed(t) {
                    // clang keeps the qualifiers of an array's elements here
                    // (`_ZTIA2_K1I`), and only here.
                    found.add(Some(found.referent(t)));
                }
            }
        }
    }
    found.out
}

struct Found<'a> {
    ast: &'a Ast,
    gnu: bool,
    seen: FxHashSet<QualType>,
    out: Vec<QualType>,
}

impl Found<'_> {
    /// The type a reference refers to; any other type itself.
    fn referent(&self, t: QualType) -> QualType {
        let types = &self.ast.types;
        if types.is_reference(t) { types.pointee(t).unwrap_or(t) } else { t }
    }

    /// The type whose descriptor that of a pointer (to member) to `t`
    /// refers to, if the unit holds it: `t` without qualifiers, those of an
    /// array's elements included, and a function type without `noexcept`.
    /// g++ leaves out the qualifiers of a member function too (`_ZTIFvvE`
    /// for `void (S::*)() const`, `_ZTIKFvvE` in clang).
    fn pointee(&self, t: QualType) -> Option<QualType> {
        let types = &self.ast.types;
        if types.is_function(t) {
            types.find_potentially_throwing(t, self.gnu)
        } else {
            types.find_unqualified(t)
        }
    }

    /// The descriptor of an operand is that of the type a reference refers
    /// to, for an array without the qualifiers of its elements.
    fn operand(&mut self, t: QualType) {
        self.add(self.ast.types.find_unqualified(self.referent(t)));
    }

    /// For g++, adds the pointer that type `t` of a handler or an exception
    /// specification decays to when it is a reference to an array or a
    /// function, and what the pointer points to. Whether it is one: without
    /// the reference the type is the pointer already.
    fn decayed(&mut self, t: QualType) -> bool {
        let types = &self.ast.types;
        let of = self.referent(t);
        if !self.gnu || types.is_dependent(t) {
            return false;
        }
        let to = match types.element(types.canonical(of)) {
            Some(e) if types.is_array(of) => e,
            _ if types.is_function(of) => of,
            _ => return false,
        };
        let pointee = self.pointee(to);
        self.add(pointee.and_then(|p| types.find_pointer_to(p)));
        self.add(pointee);
        true
    }

    /// Adds `t`, if there is one, and the types its descriptor refers to.
    fn add(&mut self, t: Option<QualType>) {
        let types = &self.ast.types;
        let mut next = t;
        while let Some(t) = next.take() {
            let t = QualType::unqual(types.canonical(t).ty());
            if types.is_dependent(t) || !self.seen.insert(t) {
                return;
            }
            match types.canonical_view(t) {
                TypeView::Record(d) if self.ast.definition(d).is_some() => return,
                // The type of a declaration in error, which a handler of a
                // unit with errors can have: `catch (Nope (&r)[2])`.
                TypeView::Builtin(b) if b.is_placeholder() => return,
                TypeView::Pointer(p) => next = self.pointee(p),
                TypeView::MemberPointer { pointee, class } => {
                    self.add(Some(QualType::unqual(class)));
                    next = self.pointee(pointee);
                }
                _ => {}
            }
            self.out.push(t);
        }
    }
}
