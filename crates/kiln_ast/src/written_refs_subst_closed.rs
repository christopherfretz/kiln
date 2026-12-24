//! Whether a type written outside templates is *closed*: no template has a
//! say in what it is (spec/ast.md §18.14.4).
//!
//! A class or an enumeration that is no template can still be made from one.
//! `enum G : typename Tr<int>::type {}` has the size of a member of a
//! specialization, `struct D : Y<int> {}` its bases. Another specialization
//! of `Tr` or `Y` changes the answer of a constraint about `G` or `D`, and
//! nothing the constraint writes names that template. So the walk reads the
//! declarations of the type *as written* (the canonical type of
//! `typename Tr<int>::type` is only `int`), and it is a list of what is
//! closed: any other form, a class that is not complete and a type kept
//! without what was written count as made from a template.

use super::written_outside_templates;
use crate::Ast;
use crate::attr::AttrKind;
use crate::decl::{
    DeclFlags, DeclKind, DefinitionBits, FieldData, FriendTarget, ParamData, VarPlaceholder,
};
use crate::expr::{ExprKind, TraitKind};
use crate::ids::{AttrId, DeclId, ExprId, NnsId, QualType};
use crate::types::{ExcSpec, FuncProto, Nns, TypeView};
use kiln_source::fx::FxHashSet;

/// How many types and expressions the walk reads before it gives up (and
/// reports a type that is not closed).
const MAX_STEPS: usize = 4096;

/// What of a type has to be closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Need {
    /// The type that its name means.
    Name,
    /// Its size, its bases and its non-static data members as well.
    Layout,
    /// Its functions, its other members and its friends as well.
    All,
}

/// Whether `t`, not a dependent type, is closed as far as `need` goes.
pub(super) fn closed(ast: &Ast, t: QualType, need: Need) -> bool {
    let mut walk = Walk { ast, seen: FxHashSet::default(), types: vec![(t, need)], exprs: vec![] };
    walk.run()
}

/// Whether the underlying type of enumeration `e` is closed. `e` itself can
/// be a member of a specialization, which its own name tells.
pub(super) fn enumeration_closed(ast: &Ast, e: DeclId) -> bool {
    let mut walk = Walk { ast, seen: FxHashSet::default(), types: vec![], exprs: vec![] };
    walk.enumeration(e, false) && walk.run()
}

/// What the walk has begun to read of a declaration.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Part {
    /// A class or an enumeration, as far as the need goes.
    Of(Need),
    /// The values of an enumeration's enumerators.
    Values,
    /// The bases of a class around a declaration.
    Around,
    /// The value of a variable.
    Value,
}

struct Walk<'a> {
    ast: &'a Ast,
    /// What was begun: a class that reaches itself through a member function
    /// or a pointer adds nothing the second time.
    seen: FxHashSet<(DeclId, Part)>,
    types: Vec<(QualType, Need)>,
    exprs: Vec<ExprId>,
}

impl Walk<'_> {
    fn run(&mut self) -> bool {
        for _ in 0..MAX_STEPS {
            let closed = if let Some(e) = self.exprs.pop() {
                self.expr(e)
            } else if let Some((t, need)) = self.types.pop() {
                self.ty(t, need)
            } else {
                return true;
            };
            if !closed {
                return false;
            }
        }
        false
    }

    fn need(&mut self, t: QualType, need: Need) -> bool {
        self.types.push((t, need));
        true
    }

    /// Whether the outermost form of `t` is closed; what it is made of is put
    /// on the list.
    fn ty(&mut self, t: QualType, need: Need) -> bool {
        match self.ast.types.view(t.ty()) {
            TypeView::Builtin(_) => true,
            // A bound that is not kept can have been any expression.
            TypeView::ConstantArray(a) => {
                self.exprs.extend(a.size_expr);
                a.size_expr.is_some() && self.need(a.elem, need)
            }
            TypeView::Pointer(x) => need == Need::Layout || self.need(x, Need::Name),
            TypeView::LValueRef(x) | TypeView::RValueRef(x) => {
                need == Need::Layout || self.need(x, need)
            }
            // One to a function has another size than one to an object.
            TypeView::MemberPointer { pointee, class } => {
                self.need(pointee, Need::Name) && self.need(class.into(), Need::Name)
            }
            TypeView::IncompleteArray(x) | TypeView::Paren(x) => self.need(x, need),
            TypeView::QualifiedArray { base, .. } => self.need(base.into(), need),
            TypeView::Function(p) => {
                // Before C++17 the exception specification is no part of it.
                let whole = self.ast.types.proto(t);
                whole.is_none_or(|w| self.exceptions(w)) && self.function(&p, need)
            }
            TypeView::Record(d) => self.class(d, need),
            TypeView::Enum(d) => {
                written_outside_templates(self.ast, d)
                    && (need == Need::Name || self.enumeration(d, false))
            }
            TypeView::Typedef { decl, underlying } => {
                self.named(decl) && self.alignment(decl) && self.need(underlying, need)
            }
            TypeView::Using { shadow, underlying } => {
                self.named(shadow) && self.need(underlying, need)
            }
            TypeView::Elaborated { nns, named, .. } => {
                nns.is_none_or(|n| self.qualifier(n)) && self.need(named, need)
            }
            TypeView::Decltype { expr: e, .. } => self.type_of(e, need),
            _ => false,
        }
    }

    /// The parameters of function type `p`, its return type and its exception
    /// specification.
    fn function(&mut self, p: &FuncProto, need: Need) -> bool {
        let types = &self.ast.types;
        self.types.extend(types.params(p).iter().map(|&t| (t, need)));
        self.need(p.ret(), need) && self.exceptions(p)
    }

    fn exceptions(&mut self, p: &FuncProto) -> bool {
        match self.ast.types.exc_spec(p) {
            // The one of a defaulted function comes from the bases and the
            // members of its class.
            ExcSpec::None
            | ExcSpec::Nothrow
            | ExcSpec::DynamicNone
            | ExcSpec::NothrowAttr
            | ExcSpec::BasicNoexcept
            | ExcSpec::Deferred(_) => true,
            ExcSpec::NoexceptExpr { expr, .. } => {
                self.exprs.push(expr);
                true
            }
            ExcSpec::Dynamic(_) | ExcSpec::DependentNoexcept(_) => false,
        }
    }

    /// Whether the name of `d` means the same whatever a template is: `d` is
    /// written outside templates, and so are the bases of the classes around
    /// it, where a member would hide it or be found first.
    fn named(&mut self, d: DeclId) -> bool {
        written_outside_templates(self.ast, d) && self.around(d)
    }

    fn around(&mut self, mut d: DeclId) -> bool {
        for _ in 0..64 {
            match self.ast.decls.get(d).ctx() {
                Some(up) if up != d => d = up,
                _ => return true,
            }
            if self.ast.decls.record(d).is_some() && self.bases(d).is_none() {
                return false;
            }
        }
        false
    }

    /// The bases of class `d`, which a name in it can come from.
    fn bases(&mut self, d: DeclId) -> Option<()> {
        let ast = self.ast;
        let d = ast.definition_unaudited(d)?;
        if self.seen.insert((d, Part::Around)) {
            for b in ast.decls.bases(d, &ast.lists) {
                if b.pack_expansion {
                    return None;
                }
                self.types.push((b.ty, Need::Layout));
            }
        }
        Some(())
    }

    /// Whether the classes that `n` names have closed bases, where the name
    /// after it can come from.
    fn qualifier(&mut self, n: NnsId) -> bool {
        let mut next = Some(n);
        while let Some(n) = next {
            next = match self.ast.types.nns_view(n) {
                Nns::Global => None,
                Nns::Namespace { prefix, .. } | Nns::NamespaceAlias { prefix, .. } => prefix,
                Nns::Type { prefix, ty, .. } => {
                    self.types.push((ty, Need::Name));
                    match self.ast.types.view(self.ast.types.canonical(ty).ty()) {
                        TypeView::Record(d) if self.bases(d).is_none() => return false,
                        TypeView::Record(_) | TypeView::Enum(_) => prefix,
                        _ => return false,
                    }
                }
                _ => return false,
            };
        }
        true
    }

    /// The alignments written on `d` and on the declarations before it.
    fn alignment(&mut self, d: DeclId) -> bool {
        let ast = self.ast;
        for d in ast.self_and_prev(d) {
            for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)) {
                let a = ast.attrs.get(a);
                if a.kind == AttrKind::ALIGNED {
                    self.exprs.extend(ExprId::try_new(a.a));
                    self.types.extend(QualType::from_raw(a.b).map(|t| (t, Need::Layout)));
                }
            }
            self.exprs.extend(ast.decls.cold.alignment.get(d));
        }
        true
    }

    /// The type that enumeration `e` is stored in: the one it is written
    /// with, or else the one its values fit in. With `values`, its values.
    fn enumeration(&mut self, e: DeclId, values: bool) -> bool {
        let ast = self.ast;
        let first = ast.first(e);
        let part = if values { Part::Values } else { Part::Of(Need::Layout) };
        if !self.seen.insert((first, part)) {
            return true;
        }
        let e = ast.definition_unaudited(first).unwrap_or(first);
        let Some(data) = ast.decls.enumeration(e) else { return false };
        if !(self.around(first) && self.alignment(e)) {
            return false;
        }
        if data.is_fixed() {
            let Some(t) = data.int_type else { return false };
            self.types.push((t, Need::Layout));
            if !values {
                return true;
            }
        } else if data.int_type.is_none() && !values {
            return false;
        }
        // The image of a module interface keeps the value of an enumerator,
        // not what was written for it.
        let kept = ast.modules.owner(e).unit == 0;
        for m in ast.decls.members(e) {
            let init = ast.decls.enumerator(m).and_then(|c| c.init);
            if init.is_none() && !kept {
                return false;
            }
            self.exprs.extend(init);
        }
        true
    }

    fn class(&mut self, d: DeclId, need: Need) -> bool {
        let ast = self.ast;
        let first = ast.first(d);
        if !self.seen.insert((first, Part::Of(need))) {
            return true;
        }
        if !(written_outside_templates(ast, first) && self.around(first)) {
            return false;
        }
        if need == Need::Name {
            return true;
        }
        let Some(d) = ast.definition_unaudited(first) else { return false };
        let Some(data) = ast.decls.record(d) else { return false };
        // The type of a capture is that of what is captured, not one written.
        let captures =
            ast.closure_lambda(d).is_some_and(|l| !ast.exprs.lambdas.get(l).captures.is_empty());
        if data.defn.contains(DefinitionBits::BEING_DEFINED)
            || !data.defn.contains(DefinitionBits::COMPLETE)
            || captures
            || !self.alignment(d)
        {
            return false;
        }
        for b in ast.decls.bases(d, &ast.lists) {
            if b.pack_expansion {
                return false;
            }
            self.types.push((b.ty, need));
        }
        ast.decls.members(d).all(|m| self.member(m, need))
    }

    fn member(&mut self, m: DeclId, need: Need) -> bool {
        let ast = self.ast;
        let n = ast.decls.get(m);
        if let Some(f) = ast.decls.field(m) {
            self.exprs.extend(f.bit_width);
            if need == Need::All && f.flags & FieldData::HAS_DEFAULT_INIT != 0 {
                let Some(init) = f.init else { return false };
                self.exprs.push(init);
            }
            return self.alignment(m) && n.ty().is_some_and(|t| self.need(t, need));
        }
        // An implicit member comes from the bases and the other members.
        if need != Need::All || n.flags().contains(DeclFlags::IMPLICIT) {
            return true;
        }
        match n.kind() {
            // A name of a base's member or of one of an anonymous union.
            DeclKind::AccessSpec
            | DeclKind::ConstructorUsingShadow
            | DeclKind::Empty
            | DeclKind::IndirectField
            | DeclKind::StaticAssert
            | DeclKind::Using
            | DeclKind::UsingShadow => true,
            DeclKind::Typedef | DeclKind::TypeAlias => {
                self.alignment(m) && n.ty().is_some_and(|t| self.need(t, need))
            }
            DeclKind::Var => self.alignment(m) && self.static_member(m),
            DeclKind::CXXRecord => self.class(m, need),
            DeclKind::Enum => self.enumeration(m, true),
            // A friend is found through the class as a member of it is.
            DeclKind::Friend => match ast.decls.friend_target(m) {
                FriendTarget::Decl(f) => {
                    ast.decls.get(f).kind() == DeclKind::ClassTemplate || self.function_of(f)
                }
                FriendTarget::Type { ty, .. } => self.need(ty, Need::Name),
            },
            _ => self.function_of(m),
        }
    }

    /// Whether `f` is a function, and what is written on it is closed. That of
    /// a template is not.
    fn function_of(&mut self, f: DeclId) -> bool {
        let ast = self.ast;
        // A default argument can come with a later declaration.
        for f in ast.redecls_of(f) {
            let Some(data) = ast.decls.function(f) else { return false };
            for p in ast.lists.iter::<DeclId>(data.params) {
                let Some(p) = ast.decls.param(p) else { return false };
                if p.default_arg.is_none() && p.flags & ParamData::DEFAULT_ARG_PENDING != 0 {
                    return false;
                }
                self.exprs.extend(p.default_arg);
            }
        }
        self.exprs.extend(ast.templates.trailing_requires.get(f));
        self.exprs.extend(ast.decls.cold.explicit_expr.get(f));
        let mut attrs = ast.lists.iter::<AttrId>(ast.attrs.of_decl(f));
        !attrs.any(|a| ast.attrs.get(a).kind == AttrKind::ENABLE_IF)
            && ast.decls.get(f).ty().is_some_and(|t| self.need(t, Need::All))
    }

    /// Whether static data member `d` has a closed type and, if a constant
    /// expression can read it, a closed value.
    fn static_member(&mut self, d: DeclId) -> bool {
        let ast = self.ast;
        let (Some(v), Some(t)) = (ast.decls.var(d), ast.decls.get(d).ty()) else { return false };
        self.types.push((t, Need::All));
        let reads = v.spec.placeholder() != VarPlaceholder::None
            || ast.types.effective_quals(t).is_const()
            || ast.types.is_reference(t);
        !reads
            || v.init.is_some_and(|init| {
                self.exprs.push(init);
                true
            })
    }

    /// Whether variable `d` has a closed value.
    fn value(&mut self, d: DeclId) -> bool {
        let ast = self.ast;
        if !self.seen.insert((d, Part::Value)) {
            return true;
        }
        let Some(v) = ast.decls.var(d) else { return false };
        self.exprs.extend(v.init);
        v.init.is_some() && self.declared(d)
    }

    /// Whether variable `d` has a closed type, or one that its initializer
    /// gives it.
    fn declared(&mut self, d: DeclId) -> bool {
        let ast = self.ast;
        let Some(v) = ast.decls.var(d) else { return false };
        if !self.named(d) {
            return false;
        }
        if v.spec.placeholder() != VarPlaceholder::None {
            self.exprs.extend(v.init);
            return v.init.is_some();
        }
        ast.decls.get(d).ty().is_some_and(|t| self.need(t, Need::Layout))
    }

    /// Whether the type of `e` is closed, for `decltype` and `sizeof`.
    fn type_of(&mut self, mut e: ExprId, need: Need) -> bool {
        let ex = &self.ast.exprs;
        while ex.get(e).kind() == ExprKind::ParenExpr {
            e = ex.operand(e);
        }
        if ex.get(e).kind() != ExprKind::DeclRefExpr {
            self.exprs.push(e);
            return true;
        }
        let d = ex.decl(e);
        if ast_is_var(self.ast, d) && need != Need::All {
            return self.reference(e) && self.declared(d);
        }
        self.expr(e)
    }

    /// The name of declaration reference `e`, but for its declaration.
    fn reference(&mut self, e: ExprId) -> bool {
        self.ast.exprs.decl_ref_extra(e).is_none_or(|x| {
            x.template_args.is_none() && x.qualifier.is_none_or(|q| self.qualifier(q))
        })
    }

    /// Whether constant expression `e` is closed; its operands are put on the
    /// list.
    fn expr(&mut self, e: ExprId) -> bool {
        let ast = self.ast;
        let ex = &ast.exprs;
        match ex.get(e).kind() {
            ExprKind::IntegerLiteral
            | ExprKind::CharacterLiteral
            | ExprKind::CXXBoolLiteralExpr => true,
            ExprKind::ParenExpr
            | ExprKind::ConstantExpr
            | ExprKind::ImplicitCastExpr
            | ExprKind::UnaryOperator
            | ExprKind::BinaryOperator
            | ExprKind::ConditionalOperator => {
                ex.children_into(e, &ast.lists, &mut self.exprs);
                true
            }
            ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr => {
                ex.children_into(e, &ast.lists, &mut self.exprs);
                ex.cast_written_type(e).is_some_and(|t| self.need(t, Need::Layout))
            }
            ExprKind::UnaryExprOrTypeTraitExpr if ex.trait_kind(e) != TraitKind::VecStep => {
                match ex.trait_type_arg(e) {
                    Some(t) => match ast.types.view(ast.types.canonical(t).ty()) {
                        // The size is that of what it refers to.
                        TypeView::LValueRef(_) | TypeView::RValueRef(_) => false,
                        _ => self.need(t, Need::Layout),
                    },
                    None => {
                        ex.first_child(e, &ast.lists).is_some_and(|x| self.type_of(x, Need::Layout))
                    }
                }
            }
            ExprKind::DeclRefExpr => {
                let d = ex.decl(e);
                self.reference(e)
                    && match ast.decls.get(d).kind() {
                        DeclKind::EnumConstant => ast.decls.get(d).ctx().is_some_and(|en| {
                            written_outside_templates(ast, en) && self.enumeration(en, true)
                        }),
                        DeclKind::Var => self.value(d),
                        _ => false,
                    }
            }
            _ => false,
        }
    }
}

fn ast_is_var(ast: &Ast, d: DeclId) -> bool {
    ast.decls.get(d).kind() == DeclKind::Var
}
