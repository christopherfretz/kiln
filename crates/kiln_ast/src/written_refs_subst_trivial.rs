//! Whether a constraint can make a selection that has no token
//! (spec/ast.md §18.14.4, §18.15): the half of
//! [`WrittenRefs::is_delegation_trivial`](crate::written_refs::WrittenRefs::is_delegation_trivial)
//! that the written names and operators of a region do not answer.
//!
//! A range-based `for`, a conversion to `bool`, an initialisation, a
//! new-expression or a coroutine selects functions where nothing is
//! written, so no region entry stands for them, and a lookup that fails
//! leaves no record either. The walk is a list of what can NOT select:
//! any other form counts as one that can, so an expression kind added
//! later fails closed (the wildcard arm of [`expr_can_select`]).

#[path = "written_refs_subst_closed.rs"]
mod closed;

use super::SubstDelegation;
use crate::Ast;
use crate::decl::{DeclFlags, DeclKind, TemplLink};
use crate::expr::{BinaryOp, ExprKind, TraitKind, TypeTrait, TypeidOperand};
use crate::ids::{ArgListId, DeclId, ExprId, QualType, TemplateParamListId};
use crate::types::{ArgView, TemplateArg, TypeFlags, TypeView};
use closed::Need;
use std::cell::OnceCell;

/// How many expressions the walk reads before it gives up (and reports
/// that the constraint can select).
const MAX_EXPRS: usize = 4096;

/// Whether the constraints of `d` (a template, a partial specialization or
/// a function: its parameters' constraints, its head's requires-clause, its
/// trailing requires-clause; a concept's constraint-expression) can make a
/// token-less selection that depends on the template arguments. True also
/// when no constraint is found, and for every abbreviated function template
/// and generic lambda ([`is_abbreviated_or_lambda`]). `key` is the check
/// asked about; `d` its written declaration; `named`: what a form with a
/// token of its own counts for.
pub(super) fn constraints_can_select(
    ast: &Ast,
    d: DeclId,
    key: SubstDelegation,
    named: Named,
) -> bool {
    if is_abbreviated_or_lambda(ast, d) {
        return true;
    }
    let mut work: Vec<ExprId> = Vec::new();
    let mut lists = Vec::new();
    if let Some(info) = ast.template_info(d) {
        work.extend(info.constraint);
        lists.push(info.params);
        if let Some(p) = info.pattern {
            work.extend(ast.templates.trailing_requires.get(p).copied());
        }
    }
    if let Some((_, partial)) = ast.partial_spec_info(d) {
        lists.push(partial.params);
    }
    let args = Arguments::of(ast, key, &lists);
    for l in lists {
        let l = ast.templates.param_list(l);
        let params = ast.lists.iter::<DeclId>(l.params);
        work.extend(params.filter_map(|p| ast.template_parm(p).and_then(|i| i.constraint)));
        work.extend(l.requires);
    }
    work.extend(ast.templates.trailing_requires.get(d).copied());
    if work.is_empty() {
        return named != Named::Read;
    }
    let mut seen = 0;
    while let Some(e) = work.pop() {
        seen += 1;
        if seen > MAX_EXPRS || expr_can_select(ast, e, &args, named) {
            return true;
        }
        ast.exprs.children_into(e, &ast.lists, &mut work);
        ast.expr_written_exprs(e, &mut work);
        if let Some(r) = ast.requires_of(e) {
            for p in ast.lists.iter::<DeclId>(r.params) {
                ast.decl_written_exprs(p, &mut work);
            }
        }
    }
    false
}

/// How the walk takes a form whose own selection is made at a token (a
/// name, an operator, a concept-id).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Named {
    /// As one that can select: the region has no entry, so none is expected.
    Selects,
    /// Every form as one that cannot, but a trait that reads a class made
    /// from a template ([`trait_instantiates`]): completing the class is a
    /// substitution of its own, and the trait leaves no record of it. Any
    /// other form that completes one is counted where it is substituted
    /// (spec/ast.md §18.14.11, "Classes completed without a name").
    Read,
}

/// Whether `d` is an abbreviated function template ([dcl.fct]/22), a
/// constructor included, or the call operator of a generic lambda, whatever
/// its head. The clause of these is not judged (spec/ast.md §18.14.4): it can
/// name a variable, a function, an alias or a concept that is itself made
/// from a template, and its key does not lead there. So their account always
/// counts, and neither it nor a key that asks for it is certified (WP-6101).
fn is_abbreviated_or_lambda(ast: &Ast, d: DeclId) -> bool {
    let invented = |p: DeclId| ast.decls.get(p).flags().contains(DeclFlags::IMPLICIT);
    ast.decls.get(d).ctx().is_some_and(|c| ast.closure_lambda(c).is_some())
        || ast.template_info(d).is_some_and(|i| {
            ast.lists.iter::<DeclId>(ast.templates.param_list(i.params).params).any(invented)
        })
}

/// What is known of a type or of a template argument, the less the smaller.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Known {
    /// It can be, or be made of, a class whose completion selects a
    /// template's definition.
    Open,
    /// A reference to such a class. `sizeof` and a conversion complete it; a
    /// trait that reads the definition of a class does not.
    OpenRef,
    /// A class whose bases and members no template has a say in
    /// ([`Need::Layout`]), but in a constructor, an operator or another
    /// function that is selected without being named.
    Laid,
    /// It is not: a closed class, an array.
    Finished,
    /// A pointer to such a class, or to a member of one. Only a conversion to
    /// another such type completes the class, to look for a base.
    OpenPointer,
    /// Any other pointer.
    Pointer,
    /// A built-in type or a closed enumeration: converting one to another
    /// and destroying one selects no function.
    Number,
}

impl Known {
    /// Whether a conversion from or to the type can depend on a template that
    /// the type does not name.
    fn is_open(self) -> bool {
        self < Known::Finished || self == Known::OpenPointer
    }
}

/// What is known of the template arguments of the check asked about, found
/// when the walk asks.
struct Arguments<'a> {
    ast: &'a Ast,
    /// For each parameter of the written declaration's own list, its
    /// argument; empty when parameters and arguments do not pair.
    own: Vec<(TemplateArg, OnceCell<Known>)>,
    /// The depth of that list.
    depth: u32,
    /// The check asked about.
    key: SubstDelegation,
    /// The least of every other argument: those of the class templates
    /// around the declaration, and all of `key` when `own` is empty.
    rest: OnceCell<Known>,
    /// Whether the layout, or anything, of one of them is made from a template
    /// that its name does not tell ([`unclosed`]).
    unclosed: [OnceCell<bool>; 2],
}

impl<'a> Arguments<'a> {
    fn of(ast: &'a Ast, key: SubstDelegation, lists: &[TemplateParamListId]) -> Self {
        let mut found = Arguments {
            ast,
            own: Vec::new(),
            depth: 0,
            key,
            rest: OnceCell::new(),
            unclosed: [const { OnceCell::new() }; 2],
        };
        if let [list] = *lists {
            let args = ast.types.args(key.args);
            let params = ast.templates.param_list(list).params;
            let first = ast.lists.iter::<DeclId>(params).next();
            if let Some(first) = first.and_then(|p| ast.template_parm(p))
                && ast.lists.iter::<DeclId>(params).count() == args.len()
            {
                found.own = args.iter().map(|&a| (a, OnceCell::new())).collect();
                found.depth = first.depth.into();
            }
        }
        found
    }

    /// The argument of the parameter at `index` of the list at `depth`.
    fn get(&self, (depth, index): (u32, u32)) -> Known {
        if self.own.is_empty() || depth != self.depth {
            return *self.rest.get_or_init(|| {
                let outer = outer_args(self.ast, self.key.template);
                if self.own.is_empty() {
                    outer.min(args_known(self.ast, self.key.args, 0))
                } else {
                    outer
                }
            });
        }
        let own = self.own.get(index as usize);
        own.map_or(Known::Open, |(a, known)| *known.get_or_init(|| arg_known(self.ast, *a, 0)))
    }

    /// Whether an argument, or one of a class around the declaration, is made
    /// of a type that is not closed as far as `need` goes, or is not found.
    fn unclosed(&self, need: Need) -> bool {
        *self.unclosed[usize::from(need != Need::Layout)].get_or_init(|| {
            args_unclosed(self.ast, self.key.args, need, 0)
                || enclosing_args(self.ast, self.key.template)
                    .is_none_or(|all| all.into_iter().any(|l| args_unclosed(self.ast, l, need, 0)))
        })
    }
}

/// Whether `e` itself, its operands aside, can make a token-less selection
/// that depends on the template arguments `args`.
fn expr_can_select(ast: &Ast, e: ExprId, args: &Arguments, named: Named) -> bool {
    let ex = &ast.exprs;
    let n = ex.get(e);
    let dependent = |x: ExprId| ex.get(x).is_type_dependent();
    match n.kind() {
        // Their statements are not walked.
        ExprKind::LambdaExpr | ExprKind::StmtExpr => true,
        // Its type requirements and parameters are not walked.
        ExprKind::RequiresExpr => n.is_instantiation_dependent() && args.unclosed(Need::All),
        _ if !n.is_instantiation_dependent() => names_unclosed(ast, e),
        _ if reads_a_definition(ast, e).is_some_and(|need| args.unclosed(need)) => true,
        _ if named == Named::Read => trait_instantiates(ast, e, args),
        ExprKind::IntegerLiteral
        | ExprKind::FloatingLiteral
        | ExprKind::CharacterLiteral
        | ExprKind::StringLiteral
        | ExprKind::CXXBoolLiteralExpr
        | ExprKind::CXXNullPtrLiteralExpr
        | ExprKind::DeclRefExpr
        | ExprKind::CXXThisExpr
        | ExprKind::PredefinedExpr
        | ExprKind::SizeOfPackExpr
        | ExprKind::ParenExpr
        | ExprKind::ConstantExpr
        | ExprKind::ImplicitCastExpr
        | ExprKind::PackExpansionExpr
        | ExprKind::CXXNoexceptExpr => false,
        // Between operands of known type an operator, a conditional and a
        // cast are the built-in ones. So is a cast of a number or a pointer
        // to a number, and one to a reference to the operand's own type
        // binds it.
        ExprKind::UnaryOperator => dependent(ex.operand(e)),
        ExprKind::BinaryOperator => ex.operands(e).into_iter().any(dependent),
        ExprKind::ConditionalOperator => {
            n.is_type_dependent() || ex.children(e, &ast.lists).into_iter().any(dependent)
        }
        // Its own type is dependent whatever the operands are.
        ExprKind::CXXFoldExpr => ex
            .children(e, &ast.lists)
            .into_iter()
            .any(|x| dependent(x) || known(ast, ex.get(x).ty(), args) < Known::Pointer),
        ExprKind::CStyleCastExpr
        | ExprKind::CXXFunctionalCastExpr
        | ExprKind::CXXStaticCastExpr
            if !n.is_type_dependent() && !ex.children(e, &ast.lists).into_iter().any(dependent) =>
        {
            false
        }
        ExprKind::CStyleCastExpr
        | ExprKind::CXXFunctionalCastExpr
        | ExprKind::CXXStaticCastExpr
        | ExprKind::CXXUnresolvedConstructExpr => cast_can_select(ast, e, args),
        // `x.~T()`: the callee tells.
        ExprKind::CallExpr => {
            let callee = ex.first_child(e, &ast.lists).map(|x| ex.get(x).kind());
            callee != Some(ExprKind::CXXPseudoDestructorExpr)
        }
        ExprKind::CXXPseudoDestructorExpr => {
            let (object, _, destroyed) = ex.pseudo_destructor(e);
            [destroyed, ex.get(object).ty()]
                .into_iter()
                .any(|t| known(ast, t, args) < Known::OpenPointer)
        }
        ExprKind::UnaryExprOrTypeTraitExpr => {
            let sized = |t| can_complete(ast, t) && known(ast, t, args) < Known::Laid;
            ex.trait_kind(e) == TraitKind::VecStep
                || match ex.trait_type_arg(e) {
                    Some(t) => sized(t),
                    None => ex.children(e, &ast.lists).into_iter().any(|x| {
                        ex.get(x).is_type_dependent()
                            && constant_parameter(ast, x).is_none_or(|p| args.get(p) < Known::Laid)
                            && sized(ex.get(x).ty())
                    }),
                }
        }
        ExprKind::CXXTypeidExpr => match ex.typeid_operand(e) {
            TypeidOperand::Type(t) => can_complete(ast, t) && known(ast, t, args) < Known::Laid,
            TypeidOperand::Expr(_) => true,
        },
        ExprKind::TypeTraitExpr => match trait_reads(ex.type_trait(e)) {
            TraitReads::Shape => false,
            TraitReads::Definition => ast
                .lists
                .iter::<QualType>(ex.type_trait_args(e))
                .any(|t| known(ast, t, args) == Known::Open),
            TraitReads::Derived => ast
                .lists
                .iter::<QualType>(ex.type_trait_args(e))
                .nth(1)
                .is_none_or(|t| known(ast, t, args) == Known::Open),
            TraitReads::Whole => ast
                .lists
                .iter::<QualType>(ex.type_trait_args(e))
                .any(|t| matches!(known(ast, t, args), Known::Open | Known::Laid)),
            TraitReads::Functions => true,
        },
        // A form not proven to select nothing, and any kind added later.
        _ => true,
    }
}

/// Whether `e`, which depends on no template parameter, asks about a type
/// written outside templates that is not closed, or names a variable or an
/// enumerator with such a value (WP-6056).
fn names_unclosed(ast: &Ast, e: ExprId) -> bool {
    let ex = &ast.exprs;
    let open = |t| matches!(type_known(ast, t), Known::Open | Known::OpenRef);
    match ex.get(e).kind() {
        ExprKind::TypeTraitExpr => {
            let read = trait_reads(ex.type_trait(e));
            let mut types = ast.lists.iter::<QualType>(ex.type_trait_args(e));
            !matches!(read, TraitReads::Shape)
                && types.any(|t| matches!(type_known(ast, t), Known::Open | Known::Laid))
        }
        ExprKind::UnaryExprOrTypeTraitExpr => match ex.trait_type_arg(e) {
            Some(t) => open(t),
            None => ex.children(e, &ast.lists).into_iter().any(|x| open(ex.get(x).ty())),
        },
        ExprKind::DeclRefExpr => {
            let d = ex.decl(e);
            matches!(ast.decls.get(d).kind(), DeclKind::EnumConstant | DeclKind::Var)
                && match in_a_template(ast, d) {
                    Some(true) => false,
                    Some(false) => !closed::constant_closed(ast, d),
                    // Too deep to tell.
                    None => true,
                }
        }
        _ => false,
    }
}

/// Whether cast `e` can call a constructor or a conversion function. One of a
/// number or a pointer to a number does not, nor one to a reference to the
/// type of its operand, which binds it.
fn cast_can_select(ast: &Ast, e: ExprId, args: &Arguments) -> bool {
    let ex = &ast.exprs;
    let n = ex.get(e);
    // A glvalue cast is written with a reference to the type of `e`.
    let to = ex.cast_written_type(e).unwrap_or(n.ty());
    let bound = match ast.types.view(to.ty()) {
        TypeView::LValueRef(t) | TypeView::RValueRef(t) => Some(t),
        _ => n.value_category().is_glvalue().then_some(to),
    };
    let own_type = |x: ExprId| {
        bound.is_some_and(|t| ast.types.canonical(t) == ast.types.canonical(ex.get(x).ty()))
    };
    let least = |t, least| known(ast, t, args) >= least;
    let operands = ex.children(e, &ast.lists);
    let built_in = least(to, Known::Number)
        && operands.iter().all(|&x| least(ex.get(x).ty(), Known::OpenPointer));
    let binds = operands.len() == 1 && operands.into_iter().all(own_type);
    !(built_in || binds)
}

/// Whether `e` is a trait that looks into a type which can be a class made
/// from a template: a specialization that the constraint forms (`X<T>`), one
/// that is the argument of a parameter, a member type, an array of one.
/// Completing the class is a substitution, and the key has no record of it.
/// (Any other form that does so, `sizeof` too, is counted where it is
/// substituted.)
fn trait_instantiates(ast: &Ast, e: ExprId, args: &Arguments) -> bool {
    let ex = &ast.exprs;
    if ex.get(e).kind() != ExprKind::TypeTraitExpr {
        return false;
    }
    let (read, converts) = match trait_reads(ex.type_trait(e)) {
        TraitReads::Shape => return false,
        TraitReads::Definition | TraitReads::Whole => (0, false),
        TraitReads::Derived => (1, false),
        // Asked of one type, it reads a class only. With more, it converts
        // one to another: `Y<int> *` to `B *` looks for a base in `Y<int>`.
        TraitReads::Functions => (0, ast.lists.len(ex.type_trait_args(e)) > 1),
    };
    let read_functions =
        matches!(trait_reads(ex.type_trait(e)), TraitReads::Functions | TraitReads::Whole);
    let mut types = ast.lists.iter::<QualType>(ex.type_trait_args(e)).skip(read);
    types.any(|t| match known(ast, t, args) {
        Known::Open => true,
        Known::OpenRef | Known::OpenPointer => converts,
        Known::Laid => read_functions,
        Known::Finished | Known::Pointer | Known::Number => false,
    })
}

/// Whether asking for the size of `t` can complete a class that depends on
/// the template arguments, which selects a partial specialization
/// ([`TokenLessRole::TypeQuery`](crate::written_refs::TokenLessRole::TypeQuery)).
fn can_complete(ast: &Ast, mut t: QualType) -> bool {
    let types = &ast.types;
    loop {
        if !types.flags(t.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
            return false;
        }
        t = match types.view(types.canonical(t).ty()) {
            TypeView::LValueRef(x) | TypeView::RValueRef(x) | TypeView::IncompleteArray(x) => x,
            TypeView::ConstantArray(a) => a.elem,
            TypeView::DependentSizedArray { elem, .. } => elem,
            TypeView::Pointer(_) => return false,
            _ => return true,
        };
    }
}

/// What a type was reached through.
#[derive(Default)]
struct Behind {
    reference: bool,
    array: bool,
    /// A pointer or a pointer to member.
    pointer: bool,
}

impl Behind {
    /// The type that a reference, an array or a pointer (to member) is made
    /// of.
    fn enter(&mut self, view: TypeView) -> Option<QualType> {
        match view {
            TypeView::LValueRef(x) | TypeView::RValueRef(x) => {
                self.reference = true;
                Some(x)
            }
            TypeView::IncompleteArray(x) => {
                self.array |= !self.pointer;
                Some(x)
            }
            TypeView::ConstantArray(a) => {
                self.array |= !self.pointer;
                Some(a.elem)
            }
            // The bound is an expression of its own, which the walk reads.
            TypeView::DependentSizedArray { elem, .. } => {
                self.array |= !self.pointer;
                Some(elem)
            }
            TypeView::Pointer(x) => {
                self.pointer = true;
                Some(x)
            }
            TypeView::MemberPointer { class, .. } => {
                self.pointer = true;
                Some(class.into())
            }
            _ => None,
        }
    }

    /// What is known of the whole type when `inner` is known of the rest.
    fn reach(&self, inner: Known) -> Known {
        match (self.pointer, inner < Known::Laid) {
            // An array of pointers converts to no other array.
            _ if self.array && self.pointer => Known::Finished,
            (true, true) => Known::OpenPointer,
            (true, false) => Known::Pointer,
            (false, true) if self.reference => Known::OpenRef,
            (false, false) if self.array && inner != Known::Laid => Known::Finished,
            (false, _) => inner,
        }
    }
}

/// What is known of `t`, a type of its own, a parameter that stands for its
/// argument, an array of or a reference to one, or the `decltype` of a
/// variable declared with one. Any other dependent type (`X<T>`, `typename
/// T::type`, that of a call) can be a specialization whatever the arguments
/// are.
fn known(ast: &Ast, mut t: QualType, args: &Arguments) -> Known {
    if !ast.types.is_dependent(t) {
        return type_known(ast, t);
    }
    let mut at = Behind::default();
    for _ in 0..64 {
        t = match ast.types.view(t.ty()) {
            TypeView::TemplateTypeParm(d) => {
                let parm = ast.template_parm(d);
                return at.reach(
                    parm.map_or(Known::Open, |p| args.get((p.depth.into(), p.index.into()))),
                );
            }
            TypeView::CanonTemplateTypeParm { depth, index, .. } => {
                return at.reach(args.get((depth, index)));
            }
            TypeView::Decltype { expr, .. } => {
                let mut e = expr;
                while ast.exprs.get(e).kind() == ExprKind::ParenExpr {
                    e = ast.exprs.operand(e);
                }
                if ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
                    return at.reach(Known::Open);
                }
                if let Some(p) = constant_parameter(ast, e) {
                    return at.reach(args.get(p));
                }
                let Some(declared) = ast.decls.get(ast.exprs.decl(e)).ty() else {
                    return at.reach(Known::Open);
                };
                declared
            }
            view => match at.enter(view) {
                Some(inner) => inner,
                None => return at.reach(Known::Open),
            },
        };
    }
    at.reach(Known::Open)
}

/// The depth and index of the constant template parameter `e` names. Its
/// type can be any dependent type (`decltype(g(T()))`), but its argument has
/// one that [`arg_known`] looks at.
fn constant_parameter(ast: &Ast, mut e: ExprId) -> Option<(u32, u32)> {
    while ast.exprs.get(e).kind() == ExprKind::ParenExpr {
        e = ast.exprs.operand(e);
    }
    let named = ast.exprs.get(e);
    if named.kind() != ExprKind::DeclRefExpr {
        return None;
    }
    let d = ast.exprs.decl(e);
    if ast.decls.get(d).kind() != DeclKind::NonTypeTemplateParm {
        return None;
    }
    ast.template_parm(d).map(|p| (p.depth.into(), p.index.into()))
}

/// The least known of the arguments of the class templates around `t`, which
/// a member's or friend's constraint can also depend on; [`Known::Open`]
/// when they are not found.
fn outer_args(ast: &Ast, t: DeclId) -> Known {
    enclosing_args(ast, t).map_or(Known::Open, |all| {
        all.into_iter().map(|l| args_known(ast, l, 0)).min().unwrap_or(Known::Number)
    })
}

/// The arguments of the specializations around `t`; none for a declaration
/// that is no instantiation, `None` when they are not found.
fn enclosing_args(ast: &Ast, t: DeclId) -> Option<Vec<ArgListId>> {
    if ast.instantiated_from(t).is_none() {
        return Some(Vec::new());
    }
    // A friend is a member of the namespace, and is written in the class.
    for first in [ast.decls.get(t).ctx(), ast.decls.lexical_ctx(t)] {
        let (mut at, mut found) = (first, Vec::new());
        for _ in 0..64 {
            let Some(d) = at else { break };
            found.extend(ast.spec_info(d).map(|(_, s)| s.args));
            at = ast.decls.get(d).ctx().filter(|&up| up != d);
        }
        if at.is_none() && !found.is_empty() {
            return Some(found);
        }
    }
    None
}

/// The least known of the arguments `args`.
fn args_known(ast: &Ast, args: ArgListId, depth: u32) -> Known {
    let all = ast.types.args(args).iter().map(|&a| arg_known(ast, a, depth));
    all.min().unwrap_or(Known::Number)
}

/// What is known of the type `a` is, or the constant `a` has.
fn arg_known(ast: &Ast, a: TemplateArg, depth: u32) -> Known {
    match a.view() {
        ArgView::Type(t) => type_known(ast, t),
        // An argument whose own substitution failed (`(no value)`) names no
        // class.
        ArgView::Null => Known::Finished,
        ArgView::Value { ty, .. } => type_known(ast, ty),
        ArgView::Pack(p) if depth < 4 => args_known(ast, p, depth + 1),
        _ => Known::Open,
    }
}

/// What is known of `t`, not a dependent type.
fn type_known(ast: &Ast, mut t: QualType) -> Known {
    let mut at = Behind::default();
    for _ in 0..64 {
        t = match ast.types.view(ast.types.canonical(t).ty()) {
            // A call converts its arguments and gives its result, which can be
            // of a class that is not known.
            TypeView::Function(p) => {
                let types = &ast.types;
                let parts = types.params(&p).iter().copied().chain([p.ret()]);
                return if parts.map(|t| type_known(ast, t)).any(Known::is_open) {
                    Known::OpenPointer
                } else {
                    at.reach(Known::Finished)
                };
            }
            // So does one through a pointer to member.
            TypeView::MemberPointer { pointee, .. } if type_known(ast, pointee).is_open() => {
                return Known::OpenPointer;
            }
            TypeView::Builtin(_) => return at.reach(Known::Number),
            // An enumeration that is a member of a specialization, too: the
            // class was completed to name it.
            TypeView::Enum(d) => {
                let closed = closed::enumeration_closed(ast, d);
                return at.reach(if closed { Known::Number } else { Known::Open });
            }
            TypeView::Record(d) if written_outside_templates(ast, d) => {
                return at.reach(if !closed::closed(ast, t, Need::Layout) {
                    Known::Open
                } else if !closed::closed(ast, t, Need::All) {
                    Known::Laid
                } else {
                    Known::Finished
                });
            }
            view => match at.enter(view) {
                Some(inner) => inner,
                None => return at.reach(Known::Open),
            },
        };
    }
    at.reach(Known::Open)
}

/// Whether neither `d` nor a declaration around it is a template's pattern,
/// a specialization or a member of one. Not proven for a `d` that is nested
/// too deep to tell.
fn written_outside_templates(ast: &Ast, d: DeclId) -> bool {
    in_a_template(ast, d) == Some(false)
}

/// Whether `d` or a declaration around it is a template's pattern, a
/// specialization or a member of one; `None` when `d` is nested too deep.
fn in_a_template(ast: &Ast, mut d: DeclId) -> Option<bool> {
    for _ in 0..64 {
        if ast.templ_link(d) != TemplLink::NONE || ast.instantiated_from(d).is_some() {
            return Some(true);
        }
        match ast.decls.get(d).ctx() {
            Some(up) if up != d => d = up,
            _ => return Some(false),
        }
    }
    None
}

/// What the answer of a type trait is read from.
enum TraitReads {
    /// The form of its operand types: it completes no class and selects no
    /// function.
    Shape,
    /// The definition of a class operand as well (its bases, its fields,
    /// its layout), as `sizeof` does: only completing the class can select.
    Definition,
    /// The definition of its second operand, a class derived from the first.
    Derived,
    /// The definition of a class operand with the types of its functions and
    /// of what its members point to.
    Whole,
    /// The functions of a class operand, or an operation built with it.
    Functions,
}

/// What the answer of `e` itself, its operands aside, can depend on in the
/// definition of an argument; `None` when it only names the arguments. A form
/// that is not listed depends on all of it.
fn reads_a_definition(ast: &Ast, e: ExprId) -> Option<Need> {
    let ex = &ast.exprs;
    let names = match ex.get(e).kind() {
        // A parameter by its name, and not a variable template's
        // specialization.
        ExprKind::DeclRefExpr => ex.decl_ref_extra(e).is_none(),
        ExprKind::ParenExpr
        | ExprKind::PackExpansionExpr
        | ExprKind::CXXNoexceptExpr
        | ExprKind::SizeOfPackExpr => true,
        ExprKind::BinaryOperator if matches!(ex.binary_op(e), BinaryOp::LAnd | BinaryOp::LOr) => {
            true
        }
        // Between values whose types are known it is the built-in one.
        ExprKind::BinaryOperator
        | ExprKind::UnaryOperator
        | ExprKind::ConditionalOperator
        | ExprKind::CXXFoldExpr
        | ExprKind::ImplicitCastExpr
        | ExprKind::CStyleCastExpr
        | ExprKind::CXXFunctionalCastExpr
        | ExprKind::CXXStaticCastExpr => {
            let mut parts = ex.children(e, &ast.lists).into_iter().chain([e]);
            !parts.any(|x| ex.get(x).is_type_dependent())
        }
        ExprKind::UnaryExprOrTypeTraitExpr => {
            let of_a_type = match ex.trait_type_arg(e) {
                Some(t) => names_arguments(ast, t, 0),
                None => ex
                    .first_child(e, &ast.lists)
                    .is_some_and(|x| ex.get(x).kind() == ExprKind::DeclRefExpr),
            };
            return Some(if of_a_type { Need::Layout } else { Need::All });
        }
        // What the trait reads of these types the walk looks at.
        ExprKind::TypeTraitExpr => {
            ast.lists.iter::<QualType>(ex.type_trait_args(e)).all(|t| names_arguments(ast, t, 0))
        }
        // The concept has a check of its own for its arguments.
        ExprKind::ConceptSpecializationExpr => ex
            .concept_spec_args(e)
            .is_some_and(|l| ast.types.args(l).iter().all(|&a| arg_names_arguments(ast, a, 0))),
        _ => false,
    };
    (!names).then_some(Need::All)
}

/// Whether `t` only names the template arguments, so that it is the same type
/// however they are defined. A member type (`typename T::type`), an
/// alias-template and a transformation (`__underlying_type(T)`) can depend on
/// the definition.
fn names_arguments(ast: &Ast, t: QualType, depth: u32) -> bool {
    if !ast.types.is_dependent(t) {
        return true;
    }
    let inner = match ast.types.view(t.ty()) {
        // The walk reads the operand of `decltype`.
        TypeView::TemplateTypeParm(_)
        | TypeView::CanonTemplateTypeParm { .. }
        | TypeView::Decltype { .. } => return true,
        TypeView::TemplateSpecialization { args, alias: false, .. } => {
            return ast.types.args(args).iter().all(|&a| arg_names_arguments(ast, a, depth + 1));
        }
        TypeView::Pointer(x)
        | TypeView::LValueRef(x)
        | TypeView::RValueRef(x)
        | TypeView::Paren(x)
        | TypeView::IncompleteArray(x)
        // The bound is an expression of its own, which the walk reads.
        | TypeView::DependentSizedArray { elem: x, .. }
        | TypeView::PackExpansion { pattern: x, .. }
        | TypeView::Elaborated { nns: None, named: x, .. } => x,
        TypeView::ConstantArray(a) => a.elem,
        _ => return false,
    };
    depth < 64 && names_arguments(ast, inner, depth + 1)
}

fn arg_names_arguments(ast: &Ast, a: TemplateArg, depth: u32) -> bool {
    match a.view() {
        ArgView::Type(t) => names_arguments(ast, t, depth),
        ArgView::Pack(l) => {
            depth < 64 && ast.types.args(l).iter().all(|&a| arg_names_arguments(ast, a, depth + 1))
        }
        // An expression is read by the walk.
        ArgView::Expr { .. } | ArgView::Value { .. } => true,
        _ => false,
    }
}

/// The specializations that trait `t` reads inside of the classes among
/// `operands` that are written outside templates; `None` when a template has
/// a say in one of them that has no name to give.
pub(super) fn trait_reads_inside(
    ast: &Ast,
    t: TypeTrait,
    operands: &[QualType],
) -> Option<Vec<DeclId>> {
    let (from, need) = match trait_reads(t) {
        TraitReads::Shape => return Some(vec![]),
        TraitReads::Definition => (0, Need::Layout),
        TraitReads::Derived => (1, Need::Layout),
        TraitReads::Whole | TraitReads::Functions => (0, Need::All),
    };
    let ends: Vec<_> = operands.iter().map(|&q| end_of(ast, q)).collect();
    let mut made = vec![];
    for (n, &(end, pointer)) in ends.iter().enumerate().skip(from) {
        let d = match ast.types.view(end.ty()) {
            TypeView::Record(d) => d,
            // The type it is stored in decides between two conversions.
            TypeView::Enum(d) if !pointer && !closed::enumeration_closed(ast, d) => return None,
            _ => continue,
        };
        // A pointer to a class reads it only on the way to another class.
        let other = |(m, &(o, _)): (usize, &(QualType, bool))| {
            m != n && o.ty() != end.ty() && matches!(ast.types.view(o.ty()), TypeView::Record(_))
        };
        if written_outside_templates(ast, d) && (!pointer || ends.iter().enumerate().any(other)) {
            made.extend(closed::made_from(ast, end, need)?);
        }
    }
    Some(made)
}

/// The type at the end of the pointers, references and arrays of `t`, and
/// whether there is a pointer among them.
fn end_of(ast: &Ast, t: QualType) -> (QualType, bool) {
    let (mut t, mut pointer) = (ast.types.canonical(t), false);
    for _ in 0..64 {
        t = match ast.types.view(t.ty()) {
            TypeView::Pointer(x) => {
                pointer = true;
                x
            }
            TypeView::MemberPointer { class, .. } => {
                pointer = true;
                class.into()
            }
            TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::ExtQual { base: x, .. } => x,
            TypeView::ConstantArray(a) => a.elem,
            TypeView::QualifiedArray { base, .. } => base.into(),
            _ => break,
        };
    }
    (t, pointer)
}

/// Whether a type that one of `args` is made of is written outside templates
/// and not closed.
fn args_unclosed(ast: &Ast, args: ArgListId, need: Need, depth: u32) -> bool {
    ast.types.args(args).iter().any(|&a| match a.view() {
        ArgView::Type(t) | ArgView::Value { ty: t, .. } => unclosed(ast, t, need, depth),
        ArgView::Pack(l) => depth > 8 || args_unclosed(ast, l, need, depth + 1),
        // The key names the template, and an argument whose own substitution
        // failed (`(no value)`) is no type.
        ArgView::Template(_) | ArgView::Null => false,
        _ => true,
    })
}

/// [`args_unclosed`] for one type. A specialization is named by the key, its
/// arguments and those of the classes around it are read.
fn unclosed(ast: &Ast, mut t: QualType, need: Need, depth: u32) -> bool {
    if depth > 8 {
        return true;
    }
    for _ in 0..64 {
        t = match ast.types.view(ast.types.canonical(t).ty()) {
            TypeView::Builtin(_) | TypeView::BitInt { .. } => return false,
            TypeView::Enum(d) => return !closed::enumeration_closed(ast, d),
            TypeView::Record(d) if written_outside_templates(ast, d) => {
                return !closed::closed(ast, t, need);
            }
            TypeView::Record(mut d) => {
                for _ in 0..64 {
                    if ast
                        .spec_info(d)
                        .is_some_and(|(_, s)| args_unclosed(ast, s.args, need, depth + 1))
                    {
                        return true;
                    }
                    match ast.decls.get(d).ctx() {
                        Some(up) if up != d => d = up,
                        _ => return false,
                    }
                }
                return true;
            }
            TypeView::Function(p) => {
                let types = &ast.types;
                if types.params(&p).iter().any(|&t| unclosed(ast, t, need, depth + 1)) {
                    return true;
                }
                p.ret()
            }
            TypeView::MemberPointer { pointee, class } => {
                if unclosed(ast, class.into(), need, depth + 1) {
                    return true;
                }
                pointee
            }
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::Vector { elem: x, .. }
            | TypeView::ExtQual { base: x, .. } => x,
            TypeView::ConstantArray(a) => a.elem,
            TypeView::QualifiedArray { base, .. } => base.into(),
            _ => return true,
        };
    }
    true
}

fn trait_reads(t: TypeTrait) -> TraitReads {
    match t {
        TypeTrait::IsSame
        | TypeTrait::IsSameAs
        | TypeTrait::IsArithmetic
        | TypeTrait::IsArray
        | TypeTrait::IsBoundedArray
        | TypeTrait::IsClass
        | TypeTrait::IsCompound
        | TypeTrait::IsConst
        | TypeTrait::IsEnum
        | TypeTrait::IsFloatingPoint
        | TypeTrait::IsFunction
        | TypeTrait::IsFundamental
        | TypeTrait::IsIntegral
        | TypeTrait::IsLvalueReference
        | TypeTrait::IsMemberFunctionPointer
        | TypeTrait::IsMemberObjectPointer
        | TypeTrait::IsMemberPointer
        | TypeTrait::IsNullptr
        | TypeTrait::IsObject
        | TypeTrait::IsPointer
        | TypeTrait::IsReference
        | TypeTrait::IsReferenceable
        | TypeTrait::IsRvalueReference
        | TypeTrait::IsScalar
        | TypeTrait::IsScopedEnum
        | TypeTrait::IsSigned
        | TypeTrait::IsUnboundedArray
        | TypeTrait::IsUnion
        | TypeTrait::IsUnsigned
        | TypeTrait::IsVoid
        | TypeTrait::IsVolatile => TraitReads::Shape,
        TypeTrait::IsAbstract | TypeTrait::IsLayoutCompatible => TraitReads::Whole,
        TypeTrait::IsAggregate
        | TypeTrait::IsEmpty
        | TypeTrait::IsFinal
        | TypeTrait::IsPointerInterconvertibleBaseOf
        | TypeTrait::IsPolymorphic
        | TypeTrait::IsStandardLayout => TraitReads::Definition,
        TypeTrait::IsBaseOf | TypeTrait::IsVirtualBaseOf => TraitReads::Derived,
        _ => TraitReads::Functions,
    }
}
