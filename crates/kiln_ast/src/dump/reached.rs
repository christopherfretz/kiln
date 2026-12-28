//! What the evaluation of an initializer can reach (spec/ast.md §25.1,
//! WP-5584): the walk behind the mark of an instantiated variable whose
//! initialization is decided at the end of the translation unit.
//!
//! The walk fails closed: every `match` below names each kind, an arm that
//! answers "not late" says why nothing declared later can matter there, and
//! what the walk does not follow counts as late.

// One arm per reason: arms with the same answer say different things.
#![allow(clippy::match_same_arms)]

use std::io;

use kiln_source::Loc;
use kiln_source::fx::FxHashSet;

use super::{DumpOptions, Dumper, Node};
use crate::Ast;
use crate::attr::AttrKind;
use crate::consts::{ConstValue, PtrBase, Scalar, ShadowKind};
use crate::decl::DeclKind;
use crate::expr::{ExprKind, OffsetofNode, TypeTrait, TypeidOperand};
use crate::ids::{ConstValueId, DeclId, ExprId, QualType, StmtId};
use crate::names::OverloadedOperator;
use crate::stmt::StmtKind;
use crate::templates::Requirement;
use crate::types::{ArgView, TemplateArg, TypeView};

/// What [`reaches_late`] asks about each thing it reaches.
pub trait Late {
    /// Whether location `l` is seen too late.
    fn loc(&mut self, l: Loc) -> bool;
    /// The same for a declaration of an entity.
    fn decl(&mut self, d: DeclId) -> bool;
    /// The same for a constant computed while `d` was instantiated of which
    /// the result keeps the value only: an enumerator, an array bound, a
    /// template argument, `noexcept` and the like. The walk itself does not
    /// see it, so it is late for whoever does not follow it.
    fn computed(&mut self, d: DeclId) -> bool {
        let _ = d;
        true
    }
    /// The same without the constants of the body of function `d`.
    fn computed_outside_body(&mut self, d: DeclId) -> bool {
        self.computed(d)
    }
    /// The next of the constants that `computed` left to follow, asked once
    /// nothing else is. What the walk has visited it does not visit again:
    /// they come latest computed first, and what one could depend on is no
    /// more than for the one before.
    fn next(&mut self) -> Option<ExprId> {
        None
    }
}

/// Whether the evaluation of variable `var`'s initializer `init` can reach
/// something `late` calls late: an expression, a declaration or its definition.
/// Followed are the functions it calls or names, with their bodies and
/// constructor initializers, the variables and their initializers, the classes
/// of every expression and trait operand with their bases and members, and with
/// their destructors where an expression has the type, what the template
/// arguments of all these and of `var` name, values included (a constraint or a
/// substitution can depend on them), and once a virtual function is reached
/// the virtual functions of all classes reached. In doubt true: also for a
/// reflection, and once more than `budget` nodes were visited.
pub fn reaches_late(
    ast: &Ast,
    var: DeclId,
    init: ExprId,
    budget: u32,
    late: &mut dyn Late,
) -> bool {
    walk(ast, Some(var), init, budget, late)
}

/// [`reaches_late`] for the constant expression `e` alone.
pub fn constant_reaches_late(ast: &Ast, e: ExprId, budget: u32, late: &mut dyn Late) -> bool {
    walk(ast, None, e, budget, late)
}

fn walk(ast: &Ast, var: Option<DeclId>, init: ExprId, budget: u32, late: &mut dyn Late) -> bool {
    let opts = DumpOptions { all_files: true, implicit: true, ..DumpOptions::default() };
    let mut w = Walk {
        ast,
        tree: Dumper::new(ast, &opts, io::sink()),
        late,
        todo: vec![Node::Expr(init)],
        decls: FxHashSet::default(),
        named: false,
        named_decls: FxHashSet::default(),
        objects: FxHashSet::default(),
        traits: FxHashSet::default(),
        exprs: FxHashSet::default(),
        values: FxHashSet::default(),
        virtual_call: false,
        virtuals: Vec::new(),
    };
    if var.is_some_and(|v| w.template_args(v) || w.computed(v)) {
        return true;
    }
    let mut left = budget;
    let mut kids = Vec::new();
    loop {
        let Some(n) = w.todo.pop() else {
            let Some(e) = w.late.next() else { return false };
            w.todo.push(Node::Expr(e));
            continue;
        };
        crate::expr::note_walk_step();
        left = left.saturating_sub(1);
        if left == 0 || w.node(n) {
            return true;
        }
        kids.clear();
        if w.has_children(n) {
            w.tree.children(n, &mut kids);
        }
        w.todo.extend(kids.iter().map(|&(k, _)| k));
    }
}

/// Whether type trait `t` has the same answer for a class or enumeration
/// whatever its definition holds.
fn trait_names_only(t: TypeTrait) -> bool {
    matches!(
        t,
        TypeTrait::IsArithmetic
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
            | TypeTrait::IsSame
            | TypeTrait::IsSameAs
            | TypeTrait::IsScalar
            | TypeTrait::IsScopedEnum
            | TypeTrait::IsSigned
            | TypeTrait::IsUnboundedArray
            | TypeTrait::IsUnion
            | TypeTrait::IsUnsigned
            | TypeTrait::IsVoid
            | TypeTrait::IsVolatile
    )
}

/// Which functions of a class a type trait can choose. Its constructors,
/// destructor, conversion functions and assignment operators always count.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Choice {
    /// Also `operator()`.
    call: bool,
    /// Also every other function.
    all: bool,
    /// Their *noexcept-specifiers* count: they are no part of the choice
    /// itself ([over.match]).
    noexcept: bool,
}

/// What type trait `t` chooses. In doubt everything.
fn trait_choice(t: TypeTrait) -> Choice {
    use TypeTrait as T;
    let made = Choice { call: false, all: false, noexcept: false };
    match t {
        T::HasTrivialAssign
        | T::HasTrivialDefaultConstructor
        | T::HasTrivialCopy
        | T::HasTrivialDestructor
        | T::HasTrivialMoveAssign
        | T::HasTrivialMoveConstructor
        | T::IsDestructible
        | T::IsTriviallyDestructible
        | T::IsTrivial
        | T::IsTriviallyCopyable
        | T::IsAssignable
        | T::IsTriviallyAssignable
        | T::IsConvertible
        | T::IsConvertibleTo
        | T::IsConstructible
        | T::IsTriviallyConstructible
        | T::ReferenceBindsToTemporary
        | T::ReferenceConstructsFromTemporary
        | T::ReferenceConvertsFromTemporary => made,
        T::HasNothrowAssign
        | T::HasNothrowConstructor
        | T::HasNothrowCopy
        | T::HasNothrowMoveAssign
        | T::IsNothrowDestructible
        | T::IsNothrowAssignable
        | T::IsNothrowConvertible
        | T::IsNothrowConstructible => Choice { noexcept: true, ..made },
        T::IsInvocable => Choice { call: true, ..made },
        T::IsNothrowInvocable => Choice { call: true, noexcept: true, ..made },
        _ => Choice { call: true, all: true, noexcept: true },
    }
}

struct Walk<'a, 'l> {
    ast: &'a Ast,
    tree: Dumper<'a, io::Sink>,
    late: &'l mut dyn Late,
    todo: Vec<Node>,
    decls: FxHashSet<DeclId>,
    /// What a template argument, or the operand of a type trait that asks
    /// for the kind of a type only, names is followed. The constants computed
    /// for a class or enumeration do not count then: what depends on them
    /// uses the class elsewhere.
    named: bool,
    /// The classes and enumerations reached only so.
    named_decls: FxHashSet<DeclId>,
    /// The classes whose destructors are followed.
    objects: FxHashSet<DeclId>,
    /// The classes whose functions [`Self::chosen`] followed.
    traits: FxHashSet<(DeclId, Choice)>,
    exprs: FxHashSet<ExprId>,
    values: FxHashSet<ConstValueId>,
    /// A virtual function was reached: a call may enter any other.
    virtual_call: bool,
    virtuals: Vec<DeclId>,
}

impl Walk<'_, '_> {
    /// Whether the children the dump prints under `n` are evaluated with it.
    fn has_children(&self, n: Node) -> bool {
        let ast = self.ast;
        match n {
            // A parameter's default argument is evaluated where a call uses
            // it, a class's members where they are reached; a template and
            // its parameters are patterns, whose specializations are reached
            // on their own.
            Node::Decl(d) => {
                let k = ast.decls.get(d).kind();
                ast.decls.record(d).is_none()
                    && ast.decls.param(d).is_none()
                    && !crate::templates::is_template_kind(k)
                    && !crate::templates::is_template_parm_kind(k)
            }
            // The body of a generic lambda is such a pattern too: `expr`
            // queues what else there is.
            Node::Expr(e) => !self.is_generic_lambda(e),
            _ => true,
        }
    }

    fn is_generic_lambda(&self, e: ExprId) -> bool {
        let ast = self.ast;
        ast.exprs.get(e).kind() == ExprKind::LambdaExpr
            && ast.exprs.lambda(e).call_op.is_some_and(|op| ast.template_info(op).is_some())
    }

    /// Visits `n`, queueing what it reaches besides its children; true if
    /// it is late.
    fn node(&mut self, n: Node) -> bool {
        match n {
            Node::Expr(e) => self.expr(e),
            Node::Stmt(s) => self.stmt(s),
            Node::Arg(a) => self.arg(a),
            Node::Decl(d) => self.local(d),
            Node::Req(e, i) => self.requirement(e, i),
            // Its declaration is its child.
            Node::CondVar(_) => false,
            // Its initializer is its child, and calls the constructor.
            Node::CtorInit(..) => false,
            // The selected expression is among the children. The types were
            // compared where the expression was formed.
            Node::GenericAssoc(..) => false,
            // Evaluation reads no other attribute; the condition of an
            // assumption is its child.
            Node::Attr(a) => self.ast.attrs.get(a).kind == AttrKind::CLEANUP,
            // Only a reflection reads an annotation, and is late itself.
            Node::Annot(_) => false,
            // Text of the dump about functions that `decl` reaches.
            Node::Overrides(_) | Node::Fixed(_) => false,
            // Under a class or a template, whose children are not followed.
            Node::Base(..) | Node::InheritedArg(_) | Node::InheritedFrom(_) | Node::SpecRef(_) => {
                true
            }
        }
    }

    /// Declaration `d` inside a function: its children are queued.
    fn local(&mut self, d: DeclId) -> bool {
        let ast = self.ast;
        let n = ast.decls.get(d);
        match n.kind() {
            // Makes an object; its initializer is a child.
            DeclKind::Var
            | DeclKind::VarTemplateSpecialization
            | DeclKind::ParmVar
            | DeclKind::ImplicitParam
            | DeclKind::Binding
            | DeclKind::ContractResultName => n.ty().is_some_and(|t| self.object(t)),
            // A definition that `function_def` queued or a local declaration.
            DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion => false,
            // Checked where it was written: no evaluation does it again.
            DeclKind::StaticAssert | DeclKind::ConstevalBlock => false,
            // Names a type, a scope or a declaration: an expression that uses
            // the name has the type or the declaration itself.
            DeclKind::Typedef
            | DeclKind::TypeAlias
            | DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::Enum
            | DeclKind::EnumConstant
            | DeclKind::NamespaceAlias
            | DeclKind::UsingDirective
            | DeclKind::Using
            | DeclKind::UsingEnum
            | DeclKind::UsingShadow
            | DeclKind::Label
            | DeclKind::Empty => false,
            // The parameter a constant was substituted for: a child follows
            // the constant, not the parameter.
            DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm => false,
            // Not inside a function that is evaluated.
            DeclKind::TranslationUnit
            | DeclKind::Namespace
            | DeclKind::LinkageSpec
            | DeclKind::Export
            | DeclKind::FileScopeAsm
            | DeclKind::ConstructorUsingShadow
            | DeclKind::UsingPack
            | DeclKind::UnresolvedUsingValue
            | DeclKind::UnresolvedUsingTypename
            | DeclKind::UnresolvedUsingIfExists
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::Field
            | DeclKind::IndirectField
            | DeclKind::AccessSpec
            | DeclKind::Friend
            | DeclKind::FriendTemplate
            | DeclKind::CXXDeductionGuide
            | DeclKind::VarTemplatePartialSpecialization
            | DeclKind::ClassTemplate
            | DeclKind::FunctionTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::Concept
            | DeclKind::BuiltinTemplate
            | DeclKind::ImplicitConceptSpecialization
            | DeclKind::RequiresExprBody
            | DeclKind::LifetimeExtendedTemporary
            | DeclKind::TemplateParamObject => true,
        }
    }

    fn stmt(&self, s: StmtId) -> bool {
        match self.ast.stmts.get(s).kind() {
            // Their expressions, declarations and statements are children,
            // or they have none.
            StmtKind::CompoundStmt
            | StmtKind::DeclStmt
            | StmtKind::ExprStmt
            | StmtKind::NullStmt
            | StmtKind::IfStmt
            | StmtKind::SwitchStmt
            | StmtKind::CaseStmt
            | StmtKind::DefaultStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::WhileStmt
            | StmtKind::DoStmt
            | StmtKind::ForStmt
            | StmtKind::ReturnStmt
            | StmtKind::LabelStmt
            | StmtKind::GotoStmt
            | StmtKind::AttributedStmt
            | StmtKind::CXXForRangeStmt
            | StmtKind::CXXTryStmt
            | StmtKind::CXXCatchStmt
            | StmtKind::ContractAssertStmt => false,
            StmtKind::CXXExpansionStmt => !self.ast.stmts.expansion_expanded(s),
            // Not in a constant expression, or not followed.
            StmtKind::IndirectGotoStmt
            | StmtKind::CoroutineBodyStmt
            | StmtKind::CoreturnStmt
            | StmtKind::GCCAsmStmt => true,
        }
    }

    fn requirement(&mut self, e: ExprId, i: u32) -> bool {
        let ast = self.ast;
        let Some(r) = ast.requires_of(e) else { return true };
        match ast.templates.requirements(r).get(i as usize) {
            // Their expressions are children.
            Some(
                Requirement::Simple(_) | Requirement::Compound { .. } | Requirement::Nested(_),
            ) => false,
            Some(&Requirement::Type(t, _)) => self.ty(t),
            None => true,
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per expression kind")]
    fn expr(&mut self, e: ExprId) -> bool {
        if !self.exprs.insert(e) {
            return false;
        }
        let (ast, exprs) = (self.ast, &self.ast.exprs);
        let n = exprs.get(e);
        if self.late.loc(n.loc()) || self.object(n.ty()) {
            return true;
        }
        match n.kind() {
            // What a reflection query answers is not followed.
            ExprKind::CXXReflectExpr | ExprKind::CXXSpliceExpr => true,
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => self.decl(exprs.decl(e)),
            ExprKind::CXXConstructExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXInheritedCtorInitExpr => self.decl(exprs.constructor(e)),
            ExprKind::CXXNewExpr => {
                let x = exprs.new_extra(e);
                let functions = [x.operator_new, x.operator_delete];
                self.object(x.allocated_ty) || functions.into_iter().flatten().any(|f| self.decl(f))
            }
            ExprKind::CXXDeleteExpr => {
                let t = exprs.get(exprs.delete_operand(e)).ty();
                ast.types.pointee(t).is_none_or(|t| self.object(t))
                    || exprs.operator_delete(e).is_some_and(|f| self.decl(f))
            }
            ExprKind::CXXTypeidExpr => match exprs.typeid_operand(e) {
                TypeidOperand::Type(t) => self.ty(t),
                // Its child.
                TypeidOperand::Expr(_) => false,
            },
            ExprKind::UnaryExprOrTypeTraitExpr => {
                exprs.trait_type_arg(e).is_some_and(|t| self.ty(t))
            }
            ExprKind::TypeTraitExpr => {
                let mut args = ast.lists.iter::<QualType>(exprs.type_trait_args(e));
                if trait_names_only(exprs.type_trait(e)) {
                    self.naming(|w| args.any(|t| w.ty(t)))
                } else {
                    let choice = trait_choice(exprs.type_trait(e));
                    args.any(|t| self.ty(t) || self.chosen(t, choice))
                }
            }
            ExprKind::ArrayTypeTraitExpr => self.ty(exprs.array_trait_type(e)),
            ExprKind::OffsetOfExpr => exprs.offsetof_designator(e).is_none_or(|(t, path)| {
                self.ty(t)
                    || path.iter().any(|p| match *p {
                        OffsetofNode::Base { class } => self.decl(class),
                        OffsetofNode::Field { field, .. } => self.decl(field),
                        // Its expression is a child.
                        OffsetofNode::Index { .. } => false,
                    })
            }),
            ExprKind::ConceptSpecializationExpr => exprs
                .concept_spec_args(e)
                .is_none_or(|l| ast.types.args(l).iter().any(|&a| self.arg(a))),
            // Its requirements are children; what a substituted one checked
            // was not kept.
            ExprKind::RequiresExpr => {
                ast.requires_of(e).is_none_or(|r| ast.templates.requirements(r).is_empty())
            }
            // The argument or the member initializer is the child, once it
            // was built.
            ExprKind::CXXDefaultArgExpr => ast.default_arg_expr(e).is_none(),
            ExprKind::CXXDefaultInitExpr => ast.default_init_expr(e).is_none(),
            ExprKind::OpaqueValueExpr => exprs.opaque_source(e).is_none(),
            ExprKind::LambdaExpr => {
                if self.is_generic_lambda(e) {
                    self.todo.extend(exprs.children(e, &ast.lists).into_iter().map(Node::Expr));
                }
                false
            }
            // A conversion between class pointers needs both complete.
            ExprKind::ImplicitCastExpr
            | ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::CXXDynamicCastExpr
            | ExprKind::BuiltinBitCastExpr => {
                let from = exprs.get(exprs.operand(e)).ty();
                self.ty(from) || self.ty(n.ty())
            }
            // Built into the language: the value depends on the operands,
            // which are children, and on the type, which `object` followed.
            // The callee of a call is a child too.
            ExprKind::ImaginaryLiteral
            | ExprKind::PredefinedExpr
            | ExprKind::SubstNonTypeTemplateParmExpr
            | ExprKind::UnaryOperator
            | ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::ConditionalOperator
            | ExprKind::BinaryConditionalOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::ParenExpr
            | ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::CXXRewrittenBinaryOperator
            | ExprKind::InitListExpr
            | ExprKind::DesignatedInitExpr
            | ExprKind::CXXParenListInitExpr
            | ExprKind::ArrayInitLoopExpr
            | ExprKind::CXXStdInitializerListExpr
            | ExprKind::CompoundLiteralExpr
            | ExprKind::DesignatedInitUpdateExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::CXXPseudoDestructorExpr
            | ExprKind::CXXThrowExpr
            | ExprKind::CXXNoexceptExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::ConstantExpr
            | ExprKind::StmtExpr
            | ExprKind::ChooseExpr
            | ExprKind::GenericSelectionExpr
            | ExprKind::AtomicExpr
            | ExprKind::ShuffleVectorExpr
            | ExprKind::ConvertVectorExpr
            | ExprKind::ExtVectorElementExpr
            | ExprKind::PseudoObjectExpr => false,
            // Its value is in the expression itself, or zero.
            ExprKind::IntegerLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CharacterLiteral
            | ExprKind::StringLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CXXNullPtrLiteralExpr
            | ExprKind::EmbedExpr
            | ExprKind::GNUNullExpr
            | ExprKind::SourceLocExpr
            | ExprKind::ImplicitValueInitExpr
            | ExprKind::CXXScalarValueInitExpr
            | ExprKind::NoInitExpr
            | ExprKind::SizeOfPackExpr
            | ExprKind::AddrLabelExpr => false,
            // The object, or the index, that an expression around it made.
            ExprKind::CXXThisExpr | ExprKind::ArrayInitIndexExpr => false,
            // Only in a pattern or after an error, or not in a constant
            // expression.
            ExprKind::UserDefinedLiteral
            | ExprKind::UnresolvedLookupExpr
            | ExprKind::UnresolvedMemberExpr
            | ExprKind::DependentScopeDeclRefExpr
            | ExprKind::CXXDependentScopeMemberExpr
            | ExprKind::SubstNonTypeTemplateParmPackExpr
            | ExprKind::FunctionParmPackExpr
            | ExprKind::ParenListExpr
            | ExprKind::PackExpansionExpr
            | ExprKind::CXXFoldExpr
            | ExprKind::PackIndexingExpr
            | ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::CoawaitExpr
            | ExprKind::DependentCoawaitExpr
            | ExprKind::CoyieldExpr
            | ExprKind::VAArgExpr
            | ExprKind::RecoveryExpr
            | ExprKind::CXXExpansionSelectExpr
            | ExprKind::IntegerPackExpr => true,
        }
    }

    fn arg(&mut self, a: TemplateArg) -> bool {
        match a.view() {
            ArgView::Type(t) => self.ty(t),
            ArgView::Pack(l) => self.ast.types.args(l).iter().any(|&a| self.arg(a)),
            ArgView::Value { ty, value } => self.ty(ty) || self.value(value),
            ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                self.ast.types.template_decl(n).is_none_or(|d| self.decl(d))
            }
            // Not resolved.
            ArgView::Expr { .. } | ArgView::Profile(_) => true,
            // No argument.
            ArgView::Null => false,
        }
    }

    /// A constant value: the functions and the objects it points to.
    fn value(&mut self, v: ConstValueId) -> bool {
        if !self.values.insert(v) {
            return false;
        }
        let ast = self.ast;
        match ast.consts.get(v) {
            ConstValue::Scalar(s) => match s {
                // The value itself.
                Scalar::Int { .. }
                | Scalar::Bool { .. }
                | Scalar::Float { .. }
                | Scalar::Null { .. } => false,
                Scalar::Pointer { base, .. } => match base {
                    PtrBase::Decl(d) | PtrBase::Function(d) | PtrBase::Temporary(d) => self.decl(d),
                    PtrBase::Const(c) => self.value(c),
                    PtrBase::TypeInfo(t) => self.ty(t),
                    // Characters, or a number.
                    PtrBase::StringLit { .. } | PtrBase::Absolute => false,
                    PtrBase::Label { .. } | PtrBase::LabelDiff { .. } => true,
                },
                Scalar::MemberPtr { member, path, .. } => {
                    self.decl(member) || path.iter().any(|&c| self.decl(c))
                }
                Scalar::Reflection { .. } => true,
            },
            ConstValue::Aggregate(_) => ast.consts.shadow(v).any(|r| match r.kind {
                ShadowKind::Pointer(c) => self.value(c),
                // Bytes: the value itself, or none.
                ShadowKind::Value | ShadowKind::Padding => false,
            }),
        }
    }

    /// Type `t` is named: the classes and enumerations in it, also behind
    /// pointers and in function types.
    fn ty(&mut self, t: QualType) -> bool {
        let types = &self.ast.types;
        match types.canonical_view(t) {
            // Dependent placeholders are builtin types too.
            TypeView::Builtin(_) => types.is_dependent(t),
            // A number of bits.
            TypeView::BitInt { .. } => false,
            TypeView::Pointer(t)
            | TypeView::LValueRef(t)
            | TypeView::RValueRef(t)
            | TypeView::IncompleteArray(t)
            | TypeView::Complex(t)
            | TypeView::Atomic(t)
            | TypeView::Vector { elem: t, .. } => self.ty(t),
            TypeView::ConstantArray(a) => self.ty(a.elem),
            TypeView::MemberPointer { pointee, class } => {
                self.ty(pointee) || self.ty(QualType::unqual(class))
            }
            TypeView::Function(p) => {
                self.ty(p.ret()) || types.params(&p).iter().any(|&t| self.ty(t))
            }
            TypeView::Record(d) | TypeView::Enum(d) => self.decl(d),
            // Dependent, or with an expression for its bound.
            _ => true,
        }
    }

    /// The class or enumeration that an object of type `t` consists of, with
    /// the elements of an array: `Err` for a type that is not followed.
    fn class_of(&self, mut t: QualType) -> Result<Option<DeclId>, ()> {
        let types = &self.ast.types;
        loop {
            match types.canonical_view(t) {
                TypeView::Record(d) | TypeView::Enum(d) => return Ok(Some(d)),
                TypeView::IncompleteArray(e)
                | TypeView::Complex(e)
                | TypeView::Atomic(e)
                | TypeView::Vector { elem: e, .. } => t = e,
                TypeView::ConstantArray(a) => t = a.elem,
                TypeView::Builtin(_) if types.is_dependent(t) => return Err(()),
                // Holds no class: an address needs nothing of what it points
                // to, a function type nothing of what it names.
                TypeView::Builtin(_)
                | TypeView::BitInt { .. }
                | TypeView::Pointer(_)
                | TypeView::LValueRef(_)
                | TypeView::RValueRef(_)
                | TypeView::MemberPointer { .. }
                | TypeView::Function(_) => return Ok(None),
                _ => return Err(()),
            }
        }
    }

    /// Whether the class of a base or a member of type `t` is late.
    fn part(&mut self, t: QualType) -> bool {
        match self.class_of(t) {
            Ok(c) => c.is_some_and(|c| self.decl(c)),
            Err(()) => true,
        }
    }

    /// An object of type `t` is made, and destroyed: also the destructors of
    /// its class, its bases and its members.
    fn object(&mut self, t: QualType) -> bool {
        let c = match self.class_of(t) {
            Ok(Some(c)) => c,
            Ok(None) => return false,
            Err(()) => return true,
        };
        if self.decl(c) {
            return true;
        }
        let ast = self.ast;
        if !self.objects.insert(ast.first(c)) {
            return false;
        }
        // An enumeration, or a class that is never complete in this unit:
        // the answer is the same everywhere.
        let Some(x) = ast.definition(c).filter(|&x| ast.decls.record(x).is_some()) else {
            return false;
        };
        ast.destructor(x).is_some_and(|d| self.decl(d)) || self.parts(x, Self::object)
    }

    /// A type trait asks about objects of type `t` or `t &`: which functions
    /// of its class, its bases and its members it chooses, and what they
    /// convert their arguments to, is not in the expression. What it can
    /// choose is followed.
    fn chosen(&mut self, t: QualType, choice: Choice) -> bool {
        let mut todo = vec![t];
        while let Some(t) = todo.pop() {
            if self.chosen_of(t, choice, &mut todo) {
                return true;
            }
        }
        false
    }

    /// The step of [`Self::chosen`] for type `t`: leaves the types to go on
    /// with in `todo`.
    fn chosen_of(&mut self, t: QualType, choice: Choice, todo: &mut Vec<QualType>) -> bool {
        let ast = self.ast;
        let t = match ast.types.canonical_view(t) {
            TypeView::LValueRef(t) | TypeView::RValueRef(t) => t,
            _ => t,
        };
        // A function that is called converts its arguments.
        if choice.call {
            let f = match ast.types.canonical_view(t) {
                TypeView::Pointer(t) | TypeView::MemberPointer { pointee: t, .. } => t,
                _ => t,
            };
            if matches!(ast.types.canonical_view(f), TypeView::Function(_)) {
                return self.signature(f, todo);
            }
        }
        let class = match self.class_of(t) {
            Ok(Some(class)) => class,
            Ok(None) => return false,
            Err(()) => return true,
        };
        if !self.traits.insert((ast.first(class), choice)) {
            return false;
        }
        let Some(def) = ast.definition(class).filter(|&d| ast.decls.record(d).is_some()) else {
            return false;
        };
        for m in ast.members(def) {
            crate::expr::note_walk_step();
            let first = ast.first(m);
            if ast.decls.get(m).kind() == DeclKind::Field {
                // Its initializer is part of a constructor.
                if choice.noexcept
                    && self.is_instantiated(ast.first(class))
                    && self.late.computed(first)
                {
                    return true;
                }
                continue;
            }
            let pattern = ast.template_info(first).and_then(|t| t.pattern);
            let function = ast.decls.get(pattern.unwrap_or(m));
            let candidate = match function.kind() {
                DeclKind::CXXConstructor | DeclKind::CXXDestructor | DeclKind::CXXConversion => {
                    true
                }
                k if !k.is_function() => false,
                _ => match function.name().as_operator() {
                    Some(OverloadedOperator::Equal) => true,
                    Some(OverloadedOperator::Call) => choice.call,
                    _ => choice.all,
                },
            };
            if !candidate {
                continue;
            }
            if function.ty().is_some_and(|t| self.signature(t, todo)) {
                return true;
            }
            // The *noexcept-specifier* of a specialization was computed for
            // whoever asked first. What choosing it takes, the trait's own
            // evaluation has.
            if !choice.noexcept {
                continue;
            }
            let own = pattern.is_none().then_some(first);
            for &f in own.iter().chain(ast.templates.specs_of(first)) {
                let late = self.is_instantiated(f) && self.late.computed_outside_body(f);
                let ty = ast.decls.get(f).ty();
                if late || ty.is_some_and(|t| self.signature(t, todo)) {
                    return true;
                }
            }
        }
        self.parts(def, |_, t| {
            todo.push(t);
            false
        })
    }

    /// What a function of type `t` converts to, the types of its parameters
    /// and of its result, is late, or left in `todo`. Not what depends on
    /// a template parameter: deducing it is part of the evaluation.
    fn signature(&mut self, t: QualType, todo: &mut Vec<QualType>) -> bool {
        let types = &self.ast.types;
        let TypeView::Function(p) = types.canonical_view(t) else { return true };
        let from = todo.len();
        let own = std::iter::once(p.ret()).chain(types.params(&p).iter().copied());
        todo.extend(own.filter(|&t| !types.is_dependent(t)));
        (from..todo.len()).any(|i| self.ty(todo[i]))
    }

    /// Whether `f` holds for the type of a base or a member of class
    /// definition `x`.
    fn parts(&mut self, x: DeclId, mut f: impl FnMut(&mut Self, QualType) -> bool) -> bool {
        let ast = self.ast;
        let bases = ast.decls.bases(x, &ast.lists).map(|b| b.ty);
        let fields = ast
            .members(x)
            .filter(|&m| ast.decls.get(m).kind() == DeclKind::Field)
            .filter_map(|m| ast.decls.get(m).ty());
        let types: Vec<QualType> = bases.chain(fields).collect();
        types.into_iter().any(|t| f(self, t))
    }

    /// Declaration `d` is named: it, and its definition, must be in time.
    fn decl(&mut self, d: DeclId) -> bool {
        let ast = self.ast;
        let first = ast.first(d);
        let named = self.named
            && matches!(
                ast.decls.get(first).kind(),
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization | DeclKind::Enum
            );
        let new = if named {
            !self.decls.contains(&first) && self.named_decls.insert(first)
        } else {
            self.decls.insert(first)
        };
        if !new {
            return false;
        }
        if self.late.decl(first) || self.template_args(first) || !named && self.computed(first) {
            return true;
        }
        // The class a member belongs to. An enumerator's enumeration is
        // reached by the type of the expression that names it.
        if let Some(c) = ast.decls.get(first).ctx()
            && (ast.decls.record(c).is_some() || ast.decls.get(c).kind() == DeclKind::Enum)
            && self.decl(c)
        {
            return true;
        }
        match ast.decls.get(d).kind() {
            DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion => self.function_def(first),
            DeclKind::Var | DeclKind::VarTemplateSpecialization => self.variable(first),
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => self.record(first),
            DeclKind::Binding => {
                self.todo.extend(ast.decls.binding_expr(d).map(Node::Expr));
                ast.decls.binding_var(d).is_some_and(|v| self.decl(v))
            }
            DeclKind::TemplateParamObject => {
                ast.templates.param_object_value(d).is_none_or(|v| self.value(v))
            }
            // Its value is fixed where the enumeration is defined, which is
            // where it is declared itself; an enumeration defined after its
            // declaration has a fixed underlying type.
            DeclKind::EnumConstant | DeclKind::Enum => false,
            // The class it belongs to is followed above, its initializer
            // where a constructor uses it.
            DeclKind::Field | DeclKind::IndirectField => false,
            // Its value is an argument of a call, or what the call makes.
            DeclKind::ParmVar | DeclKind::ImplicitParam | DeclKind::ContractResultName => false,
            // Named as a template argument: where a specialization is used,
            // the class or the variable itself is reached. But whether one
            // can be made depends on the definition.
            DeclKind::ClassTemplate | DeclKind::VarTemplate => {
                let pattern = ast.template_info(d).and_then(|t| t.pattern);
                pattern.is_none_or(|p| ast.definition(p).is_some_and(|x| self.late.decl(x)))
            }
            // Built into the language.
            DeclKind::BuiltinTemplate => false,
            // What its pattern names is not followed.
            DeclKind::TypeAliasTemplate | DeclKind::Concept => true,
            // Patterns, and what no expression names.
            DeclKind::TranslationUnit
            | DeclKind::Namespace
            | DeclKind::NamespaceAlias
            | DeclKind::LinkageSpec
            | DeclKind::Export
            | DeclKind::Empty
            | DeclKind::FileScopeAsm
            | DeclKind::UsingDirective
            | DeclKind::Using
            | DeclKind::UsingEnum
            | DeclKind::UsingShadow
            | DeclKind::ConstructorUsingShadow
            | DeclKind::UsingPack
            | DeclKind::UnresolvedUsingValue
            | DeclKind::UnresolvedUsingTypename
            | DeclKind::UnresolvedUsingIfExists
            | DeclKind::Typedef
            | DeclKind::TypeAlias
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::AccessSpec
            | DeclKind::Friend
            | DeclKind::FriendTemplate
            | DeclKind::CXXDeductionGuide
            | DeclKind::VarTemplatePartialSpecialization
            | DeclKind::FunctionTemplate
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
            | DeclKind::ImplicitConceptSpecialization
            | DeclKind::RequiresExprBody
            | DeclKind::LifetimeExtendedTemporary
            | DeclKind::StaticAssert
            | DeclKind::Label
            | DeclKind::ConstevalBlock => true,
        }
    }

    /// Whether a constant computed while `d` was instantiated is late.
    fn computed(&mut self, d: DeclId) -> bool {
        let first = self.ast.first(d);
        self.is_instantiated(first) && self.late.computed(first)
    }

    /// Whether first declaration `d` was instantiated.
    fn is_instantiated(&self, d: DeclId) -> bool {
        self.ast.spec_info(d).is_some() || self.ast.member_spec_info(d).is_some()
    }

    /// `f`, which follows what is only named.
    fn naming(&mut self, f: impl FnOnce(&mut Self) -> bool) -> bool {
        let outer = std::mem::replace(&mut self.named, true);
        let late = f(self);
        self.named = outer;
        late
    }

    /// The classes that the template arguments of `d`, and of the
    /// specializations it is declared in, name.
    fn template_args(&mut self, d: DeclId) -> bool {
        let ast = self.ast;
        let mut at = Some(d);
        while let Some(x) = at {
            if let Some((_, i)) = ast.spec_info(ast.first(x))
                && self.naming(|w| ast.types.args(i.args).iter().any(|&a| w.arg(a)))
            {
                return true;
            }
            at = ast.decls.get(x).ctx();
        }
        false
    }

    fn function_def(&mut self, f: DeclId) -> bool {
        let ast = self.ast;
        // The call of a virtual function, by whatever syntax or through a
        // pointer to it, can enter any that a class reached has.
        if !self.virtual_call && ast.decls.function(f).is_some_and(|x| x.spec.is_virtual()) {
            self.virtual_call = true;
            if std::mem::take(&mut self.virtuals).into_iter().any(|v| self.decl(v)) {
                return true;
            }
        }
        // An inheriting constructor stands for this one of the base.
        if ast.decls.inherited_ctor(f).is_some_and(|c| self.decl(c)) {
            return true;
        }
        // Without a definition in this unit no evaluation enters it.
        let Some(x) = ast.definition(f) else { return false };
        if self.late.decl(x) {
            return true;
        }
        self.todo.push(Node::Decl(x));
        false
    }

    fn variable(&mut self, v: DeclId) -> bool {
        let ast = self.ast;
        for r in ast.redecls_of(v) {
            if let Some(e) = ast.decls.var(r).and_then(|x| x.init) {
                if self.late.decl(r) {
                    return true;
                }
                self.todo.push(Node::Expr(e));
            }
        }
        false
    }

    fn record(&mut self, r: DeclId) -> bool {
        let ast = self.ast;
        // Not complete anywhere in this unit.
        let Some(x) = ast.definition(r) else { return false };
        if self.late.decl(x) {
            return true;
        }
        if self.parts(x, Self::part) {
            return true;
        }
        for m in ast.members(x) {
            if ast.decls.function(m).is_some_and(|f| f.spec.is_virtual()) {
                if self.virtual_call {
                    if self.decl(m) {
                        return true;
                    }
                } else {
                    self.virtuals.push(m);
                }
            }
        }
        false
    }
}
