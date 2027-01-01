//! References to declarations, and the declarations of a function's own
//! body. The function's parameters come first in parameter order, then
//! other locals by first appearance. Labels have their own count.

use std::cell::{OnceCell, RefCell};

use kiln_abi::emission::Emit;
use kiln_ast::attr::{AttrKind, AttrNode, AttrSyntax};
use kiln_ast::availability::{Availability, Version};
use kiln_ast::decl::{
    BaseSpec, CtorInit, CtorInitKind, DeclFlags, DeclKind as K, DefinitionBits, EnumData,
    EnumeratorData, FieldData, FunctionData, ParamData, RecordData, VarData, VarEvalState, VarSpec,
    builtin,
};
use kiln_ast::expr::ExprKind;
use kiln_ast::fp::FpOverride;
use kiln_ast::ids::{RawId as _, StringLitId};
use kiln_ast::lambda::{CaptureKind, LambdaCapture, LambdaData};
use kiln_ast::names::OverloadedOperator as O;
use kiln_ast::roles::{Words, attr_roles, expr_roles};
use kiln_ast::types::{ExcSpec, TypeKind};
use kiln_ast::{Ast, AttrId, DeclId, ExprId, QualType, StmtId};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;

use super::class::{fields, is_block_union, named_class};
use super::rows::{is_predeclared_tag, row_kind};
use super::stream::{Walker, Work, Written, fact, id, tag};
use super::value::Objects;
use super::{Uncovered, UnknownReason};
use crate::UnkeyableReason;

/// The indices given to the declarations of one row.
#[derive(Debug, Default)]
pub(super) struct Locals {
    numbered: FxHashSet<DeclId>,
    defined: FxHashSet<DeclId>,
    index: FxHashMap<DeclId, u32>,
    labels: FxHashMap<DeclId, u32>,
    opaque: FxHashMap<ExprId, u32>,
    /// The objects without a name that stored values point into.
    pub(super) objects: Objects,
}

impl Locals {
    /// A function's own parameters precede even declarations in its
    /// attributes. Reserve their positions before any expression runs.
    pub(super) fn for_row(ast: &Ast, owner: DeclId) -> Self {
        let mut locals = Self::default();
        if let Some(f) = ast.decls.function(ast.definition(owner).unwrap_or(owner)) {
            for p in ast.lists.iter::<DeclId>(f.params) {
                locals.declare(p);
            }
        }
        locals
    }

    /// The index of `d`, declared now.
    fn declare(&mut self, d: DeclId) -> u32 {
        let next = self.index.len() as u32;
        *self.index.entry(d).or_insert(next)
    }

    /// The index of a label, which can be named before its statement, and
    /// whether this is its first appearance.
    fn label(&mut self, d: DeclId) -> (u32, bool) {
        let next = self.labels.len() as u32;
        let index = *self.labels.entry(d).or_insert(next);
        (index, index == next)
    }

    /// The index of the value `source` computes, and whether this is its
    /// first appearance.
    pub(super) fn opaque(&mut self, source: ExprId) -> (u32, bool) {
        let next = self.opaque.len() as u32;
        let index = *self.opaque.entry(source).or_insert(next);
        (index, index == next)
    }
}

impl Walker<'_, '_> {
    /// An attribute can come from another declaration of this function.
    /// Check ownership and the actual slot before using the definition's
    /// parameter. A nested prototype can have the same context and index.
    fn redeclared_parameter(&self, d: DeclId) -> Option<u32> {
        let ast = self.ast;
        let slot = usize::from(ast.decls.param(d)?.index);
        let function = ast.decls.get(d).ctx()?;
        if ast.first(function) != ast.first(self.owner)
            || ast.lists.at(ast.decls.function(function)?.params, slot) != Some(d)
        {
            return None;
        }
        let def = ast.definition(self.owner).unwrap_or(self.owner);
        let body_param = ast.lists.at::<DeclId>(ast.decls.function(def)?.params, slot)?;
        self.locals.index.get(&body_param).copied()
    }

    /// A reference to `d`.
    pub(super) fn decl_ref(&mut self, d: DeclId) -> Written {
        if let Some(i) = self.locals.index.get(&d).copied().or_else(|| self.redeclared_parameter(d))
        {
            self.out.byte(tag::LOCAL);
            self.out.u32(i);
            return Ok(());
        }
        let kind = self.ast.decls.get(d).kind();
        match kind {
            K::Label => {
                let (i, first) = self.locals.label(d);
                self.out.byte(tag::LABEL);
                self.out.u32(i);
                if first { self.attrs(d) } else { Ok(()) }
            }
            K::Var => {
                if self.is_block_variable(d) {
                    Err(fact("variable of an enclosing function"))
                } else {
                    self.entity(d)
                }
            }
            K::Function
            | K::CXXMethod
            | K::CXXConstructor
            | K::CXXDestructor
            | K::CXXConversion
            | K::VarTemplateSpecialization => self.entity(d),
            K::Field => self.field(d),
            K::IndirectField => self.indirect_field(d),
            K::EnumConstant => self.enumerator(d),
            K::ParmVar | K::ImplicitParam | K::Binding | K::ContractResultName => {
                Err(fact("variable of an enclosing function"))
            }
            K::UnresolvedUsingValue
            | K::UnresolvedUsingTypename
            | K::UnresolvedUsingIfExists
            | K::NonTypeTemplateParm
            | K::TemplateTypeParm
            | K::TemplateTemplateParm => Err(UnknownReason::ErrorNode),
            K::TranslationUnit
            | K::Namespace
            | K::NamespaceAlias
            | K::LinkageSpec
            | K::Export
            | K::Empty
            | K::FileScopeAsm
            | K::UsingDirective
            | K::Using
            | K::UsingEnum
            | K::UsingShadow
            | K::ConstructorUsingShadow
            | K::UsingPack
            | K::Typedef
            | K::TypeAlias
            | K::Enum
            | K::CXXRecord
            | K::ClassTemplateSpecialization
            | K::ClassTemplatePartialSpecialization
            | K::AccessSpec
            | K::Friend
            | K::FriendTemplate
            | K::CXXDeductionGuide
            | K::VarTemplatePartialSpecialization
            | K::ClassTemplate
            | K::FunctionTemplate
            | K::VarTemplate
            | K::TypeAliasTemplate
            | K::Concept
            | K::BuiltinTemplate
            | K::ImplicitConceptSpecialization
            | K::RequiresExprBody
            | K::StaticAssert
            | K::ConstevalBlock => Err(UnknownReason::RefersToUnkeyable(
                self.ast.first(d),
                UnkeyableReason::Unsupported,
            )),
            K::LifetimeExtendedTemporary | K::TemplateParamObject => self.unnamed_object(d),
        }
    }

    /// Whether `d` is a variable of a function's body. A block-scope
    /// `extern` names a namespace-scope entity.
    fn is_block_variable(&self, d: DeclId) -> bool {
        in_function(self.ast, d) && !self.ast.is_block_scope_extern(d)
    }

    /// Whether `q` holds an array bound that is computed where `q` is
    /// declared.
    fn has_run_time_bound(&self, q: QualType) -> bool {
        let types = &self.ast.types;
        let mut q = types.canonical(q);
        loop {
            if types.canonical_kind(q) == TypeKind::VariableArray {
                return true;
            }
            match types.element(q).or_else(|| types.pointee(q)) {
                Some(inner) => q = inner,
                None => return false,
            }
        }
    }

    /// The key of the entity `d` names, or the row's failure.
    pub(super) fn key(&mut self, d: DeclId) -> Result<u128, UnknownReason> {
        self.names.decl_key(d).map_err(|r| UnknownReason::RefersToUnkeyable(self.ast.first(d), r))
    }

    fn entity(&mut self, d: DeclId) -> Written {
        // A call of one names the function it stands for (`Self::call`).
        if let Some(builtin::OPERATOR_NEW | builtin::OPERATOR_DELETE) = self.ast.decls.builtin_id(d)
        {
            return Err(fact("builtin allocation call"));
        }
        // The place its call is reported at is that of a node around it.
        let n = self.ast.decls.get(d);
        if self.ast.inherited_attr(d, AttrKind::ERROR).is_some()
            && (n.kind() == K::CXXConstructor
                || n.kind() == K::CXXDestructor
                || matches!(
                    n.name().as_operator(),
                    Some(O::New | O::ArrayNew | O::Delete | O::ArrayDelete)
                ))
        {
            return Err(fact("implicit call of a function with `error`"));
        }
        self.reach(d);
        self.name_entity(d)
    }

    /// An entity, by its key alone.
    pub(super) fn name_entity(&mut self, d: DeclId) -> Written {
        let k = self.key(d)?;
        self.out.byte(tag::ENTITY);
        self.out.u128(k);
        self.parameter_facts(d);
        Ok(())
    }

    /// What a call reads from the parameters of the declaration `d` that it
    /// names, and from no other declaration of the function:
    /// `pass_object_size`, which adds an argument, and `maybe_undef`.
    /// Nothing for a variable.
    pub(super) fn parameter_facts(&mut self, d: DeclId) {
        let ast = self.ast;
        let mut facts = Vec::new();
        for (i, kind, dynamic) in ast.pass_object_size_params(d) {
            facts.push((i, [1, kind, u32::from(dynamic)]));
        }
        if ast.attrs.has_kind(AttrKind::MAYBE_UNDEF)
            && let Some(f) = ast.decls.function(d)
        {
            for (i, p) in ast.lists.iter::<DeclId>(f.params).enumerate() {
                let mut attrs = ast.lists.iter::<AttrId>(ast.attrs.of_decl(p));
                if attrs.any(|a| ast.attrs.get(a).kind == AttrKind::MAYBE_UNDEF) {
                    facts.push((i, [2, 0, 0]));
                }
            }
        }
        self.count(facts.len());
        for (i, words) in facts {
            self.out.u64(i as u64);
            for w in words {
                self.out.u32(w);
            }
        }
    }

    /// A field: its key holds its class and its name. An unnamed one and a
    /// member of an anonymous class are written by where they are.
    fn field(&mut self, d: DeclId) -> Written {
        self.reach_field(d);
        if self.ast.decls.get(d).name().as_ident().is_none()
            && let Some(owner) = self.ast.semantic_parent(d)
            && let Some(lambda) = self.ast.closure_lambda(owner)
            && let Some(pos) =
                self.ast.exprs.lambdas.get(lambda).captures.iter().position(|c| c.field == Some(d))
        {
            let key = self.key(owner)?;
            self.out.byte(CAPTURE_FIELD);
            self.out.u128(key);
            self.out.u32(pos as u32);
            return Ok(());
        }
        if let Some((class, path)) = self.field_path(d)? {
            self.out.byte(tag::FIELD);
            return self.path(class, &path);
        }
        let k = self.key(d)?;
        self.out.byte(tag::FIELD);
        self.out.u128(k);
        Ok(())
    }

    // A constructor initializer names the injected declaration. An
    // ordinary member access already visits each field as a MemberExpr.
    // Both write each link by its place in the enclosing class, whose
    // definition holds what the anonymous class is.
    fn indirect_field(&mut self, d: DeclId) -> Written {
        let ast = self.ast;
        let chain = ast.indirect_field_chain(d);
        self.out.byte(INDIRECT_FIELD);
        self.count(ast.lists.len(chain));
        for field in ast.lists.iter::<DeclId>(chain) {
            self.field(field)?;
        }
        Ok(())
    }

    /// An enumerator: its key holds its enumeration and its name; then its
    /// value.
    fn enumerator(&mut self, d: DeclId) -> Written {
        if let Some(e) = self.ast.decls.get(d).ctx() {
            self.reach(e);
        }
        let k = self.key(d)?;
        self.out.byte(tag::ENUMERATOR);
        self.out.u128(k);
        match self.ast.decls.enumerator(d).and_then(|e| e.value) {
            Some(v) => self.value(v),
            None => Err(UnknownReason::ErrorNode),
        }
    }

    /// A declaration met in a statement. One that changes nothing in the
    /// code of the function (what it names is written where it is used)
    /// is an empty item.
    pub(super) fn local_decl(&mut self, d: DeclId) -> Written {
        let kind = self.ast.decls.get(d).kind();
        match kind {
            K::Var => {
                if self.is_block_variable(d) {
                    self.variable(d)
                } else {
                    self.none();
                    Ok(())
                }
            }
            K::CXXRecord => local_class(self, d),
            K::Enum => local_enumeration(self, d),
            K::Typedef | K::TypeAlias => {
                if self.ast.decls.get(d).ty().is_some_and(|t| self.has_run_time_bound(t)) {
                    return Err(fact("name for a type with a run-time bound"));
                }
                self.none();
                Ok(())
            }
            K::Field => self.local_field(d),
            K::IndirectField => self.indirect_field(d),
            K::CXXMethod | K::CXXConstructor | K::CXXDestructor | K::CXXConversion => {
                self.local_method(d)
            }
            K::AccessSpec
            | K::Using
            | K::UsingDirective
            | K::UsingEnum
            | K::UsingShadow
            | K::NamespaceAlias
            | K::StaticAssert
            | K::Empty
            | K::Function => {
                self.none();
                Ok(())
            }
            K::TranslationUnit
            | K::Namespace
            | K::LinkageSpec
            | K::Export
            | K::FileScopeAsm
            | K::ConstructorUsingShadow
            | K::UsingPack
            | K::UnresolvedUsingValue
            | K::UnresolvedUsingTypename
            | K::UnresolvedUsingIfExists
            | K::EnumConstant
            | K::ClassTemplateSpecialization
            | K::ClassTemplatePartialSpecialization
            | K::Friend
            | K::FriendTemplate
            | K::CXXDeductionGuide
            | K::ParmVar
            | K::ImplicitParam
            | K::Binding
            | K::VarTemplateSpecialization
            | K::VarTemplatePartialSpecialization
            | K::ClassTemplate
            | K::FunctionTemplate
            | K::VarTemplate
            | K::TypeAliasTemplate
            | K::Concept
            | K::BuiltinTemplate
            | K::TemplateTypeParm
            | K::NonTypeTemplateParm
            | K::TemplateTemplateParm
            | K::ImplicitConceptSpecialization
            | K::RequiresExprBody
            | K::LifetimeExtendedTemporary
            | K::TemplateParamObject
            | K::Label
            | K::ContractResultName
            | K::ConstevalBlock => Err(UnknownReason::Unkeyable(UnkeyableReason::Unsupported)),
        }
    }

    /// A parameter of the row's function.
    pub(super) fn parameter(&mut self, d: DeclId) -> Written {
        self.names.check_identifier(d)?;
        let ast = self.ast;
        self.out.byte(tag::PARAMETER);
        let i = self.locals.declare(d);
        self.out.u32(i);
        self.opt_ty(ast.decls.get(d).ty())?;
        if let Some(p) = ast.decls.param(d) {
            // The default argument is written at each call that uses it.
            // Derived: the position. Spelling: the type before adjustment,
            // unless the function computes its bounds. Identity: the flags;
            // that the parameter is the explicit object is in the function's
            // key and its `FnSpec`.
            let ParamData { default_arg: _, original_ty, index: _, flags: _ } = *p;
            if original_ty.is_some_and(|t| self.has_run_time_bound(t)) {
                return Err(fact("parameter type with a run-time bound"));
            }
        }
        self.attrs(d)
    }

    /// A variable of the function's body, or that of a compound literal: its
    /// facts, then its initializer, then what its structured bindings hold.
    pub(super) fn variable(&mut self, d: DeclId) -> Written {
        self.names.check_identifier(d)?;
        let ast = self.ast;
        let Some(v) = ast.decls.var(d) else { return Err(UnknownReason::ErrorNode) };
        // Identity: the redeclaration and template links, the index among
        // the function's variables (the stream has its own).
        let VarData { redecl: _, init, spec, eval, templ: _, local_index: _ } = *v;
        if ast.init_fp(d) != FpOverride::NONE {
            return Err(fact("floating-point pragma"));
        }
        self.out.byte(tag::VARIABLE);
        if ast.is_static_local(d) {
            // That of the function around it is not enough: one that is
            // hidden only as an inline function says nothing of this one.
            self.queries.value_visibility(&[d], &mut self.out);
        }
        let i = self.locals.declare(d);
        self.out.u32(i);
        self.opt_ty(ast.decls.get(d).ty())?;
        // Spelling: whether `inline` was implied, the placeholder the type
        // was deduced from; the last bit only silences a repeated warning.
        let bits = spec
            .with_inline_implied(false)
            .with_placeholder(kiln_ast::decl::VarPlaceholder::None)
            .with_init_noted(false);
        self.var_spec(bits);
        self.evaluation(eval.state())?;
        if let Some(&label) = ast.decls.cold.asm_label.get(d) {
            self.asm_string(label)?;
        } else {
            self.none();
        }
        self.attrs(d)?;
        let mut parts = vec![Work::OptExpr(init)];
        if let Some(list) = ast.decls.decomp_bindings(d) {
            self.count(ast.lists.len(list));
            for b in ast.lists.iter::<DeclId>(list) {
                let i = self.locals.declare(b);
                self.out.u32(i);
                parts.push(Work::OptLocal(ast.decls.binding_var(b)));
                parts.push(Work::OptExpr(ast.decls.binding_expr(b)));
            }
        } else {
            self.none();
        }
        self.defer(&parts);
        Ok(())
    }

    fn var_spec(&mut self, spec: VarSpec) {
        self.out.byte(tag::WORD);
        self.out.u32(spec.bits());
    }

    /// The stored state and value of a variable's constant evaluation.
    pub(super) fn evaluation(&mut self, state: VarEvalState) -> Written {
        self.out.byte(tag::EVALUATION);
        match state {
            VarEvalState::NotEvaluated => {
                self.out.byte(0);
                Ok(())
            }
            VarEvalState::Evaluating => Err(UnknownReason::ErrorNode),
            VarEvalState::NotConstant => {
                self.out.byte(1);
                Ok(())
            }
            VarEvalState::Value(v) => {
                self.out.byte(2);
                self.value(v)
            }
        }
    }

    /// The attributes of one declaration `d`.
    pub(super) fn attrs(&mut self, d: DeclId) -> Written {
        self.attrs_of(&[d], 0)
    }

    /// The attributes of `decls`, without those that have a bit of `skip`.
    pub(super) fn attrs_of(&mut self, decls: &[DeclId], skip: u8) -> Written {
        self.attrs_where(decls, |a| a.flags & skip == 0)
    }

    /// The alignment operands of `decls` and those of their attributes that
    /// `counts` says yes to.
    fn attrs_where(&mut self, decls: &[DeclId], counts: impl Fn(&AttrNode) -> bool) -> Written {
        let ast = self.ast;
        let mut list = Vec::new();
        for &d in decls {
            if ast.annots.has_list(d) {
                return Err(fact("annotation"));
            }
            if let Some(&e) = ast.decls.cold.alignment.get(d) {
                self.defer(&[Work::Expr(e)]);
            }
            list.extend(
                ast.lists
                    .iter::<AttrId>(ast.attrs.of_decl(d))
                    .filter(|&a| counts(ast.attrs.get(a)))
                    .map(|a| (d, a)),
            );
        }
        self.count(list.len());
        let mut annotated = false;
        for (d, a) in list {
            let node = *ast.attrs.get(a);
            annotated |= node.kind == AttrKind::ANNOTATE;
            self.attr_node(node, Some(d))?;
        }
        // Code generation asks the latest declaration for its place.
        match decls.last() {
            Some(&d) if annotated => self.annotated(d),
            Some(_) | None => Ok(()),
        }
    }

    /// Declaration `d` under an `alignof`: which it is, its type and the
    /// alignment attributes it has, its own and those of the declarations
    /// before it. A later one's do not count, so the entity alone does not
    /// say them.
    pub(super) fn declared_alignment(&mut self, d: DeclId) -> Written {
        let ast = self.ast;
        self.decl_ref(d)?;
        // With the alignment that a typedef-name gives it.
        self.opt_ty(ast.decls.get(d).ty())?;
        let decls: Vec<DeclId> = ast.attr_self_and_prev(d).collect();
        self.attrs_where(&decls, |a| a.kind == AttrKind::ALIGNED)
    }

    /// One attribute: its kind, the flags of its kind, its words.
    pub(super) fn attr(&mut self, a: AttrId) -> Written {
        self.attr_node(*self.ast.attrs.get(a), None)
    }

    /// [`Self::attr`] by its node and, for a declaration attribute, its owner.
    pub(super) fn attr_node(&mut self, n: AttrNode, owner: Option<DeclId>) -> Written {
        // Spelling: the syntax. Location: the token's. Flags outside the
        // kind's own say where the attribute came from.
        let AttrNode { kind, syntax, flags, loc: _, a, b } = n;
        // A local class method can carry its label through the attributes alone.
        if kind == AttrKind::ASM_LABEL {
            self.names.check_asm_text(self.ast.strings.bytes(id(a)?))?;
        }
        // `weakref` holds the target only until an `alias` beside it does.
        if (kind == AttrKind::ALIAS || kind == AttrKind::IFUNC || kind == AttrKind::WEAKREF)
            && let Some(target) = StringLitId::from_raw(a)
        {
            self.out.byte(tag::ATTR);
            self.out.u32(u32::from(kind.0));
            // Location: `b`. The kinds have no flags of their own.
            // A #pragma weak alias can have a row of its own, bypassing
            // the unit-item check for aliases without a row.
            if syntax == AttrSyntax::Pragma && kind == AttrKind::ALIAS {
                self.names.check_asm_text(self.ast.strings.bytes(target))?;
            }
            // Sema stores weakref("x") as alias("x") and a bare weakref.
            // Use the same target as code generation, including redeclarations.
            let weakref = kind == AttrKind::WEAKREF
                || (kind == AttrKind::ALIAS
                    && owner.and_then(|d| self.ast.weakref_target(d)) == Some(target));
            return self.symbol_name(target, weakref);
        }
        let Some(roles) = attr_roles(kind) else {
            return Err(UnknownReason::NotCovered(Uncovered::Attr(kind)));
        };
        let own = roles.flags.iter().fold(0, |m, f| m | f.mask() as u8);
        self.out.byte(tag::ATTR);
        self.out.u32(u32::from(kind.0));
        self.out.byte(flags & own);
        if kind == AttrKind::AVAILABILITY {
            return self.availability(Symbol::from_index(a), b);
        }
        self.words(Words { flags, aux: 0, a, b }, &[(&roles.a, a), (&roles.b, b)])
    }

    /// The arguments of an `availability` attribute, whose list `b` holds
    /// two strings by their number in the interner.
    fn availability(&mut self, platform: Symbol, b: u32) -> Written {
        let args = Availability::of_list(&self.ast.lists, b).ok_or(UnknownReason::ErrorNode)?;
        let Availability {
            introduced,
            deprecated,
            obsoleted,
            unavailable,
            strict,
            message,
            replacement,
        } = args;
        self.symbol(platform);
        for Version { major, minor, subminor } in [introduced, deprecated, obsoleted] {
            self.out.u32(major);
            for part in [minor, subminor] {
                self.out.byte(u8::from(part.is_some()));
                self.out.u32(part.unwrap_or(0));
            }
        }
        self.out.bytes(&[u8::from(unavailable), u8::from(strict)]);
        for text in [message, replacement] {
            match text {
                Some(text) => self.symbol(text),
                None => self.none(),
            }
        }
        Ok(())
    }
}

/// The entity whose row is expected to hold what is written in `d`'s place:
/// `d` itself unless it is [`embedded`], then what it is written in. The row
/// becomes live for it; what it holds, its stream records
/// ([`super::cover`]): a function's does not hold its default arguments.
pub(super) fn holder(emit: Emit<'_>, d: DeclId) -> Option<DeclId> {
    let ast = emit.ast();
    let first = ast.first(d);
    let mut d = first;
    while embedded(ast, d) {
        let lexical = ast.closure_lambda(d).and_then(|_| ast.closure_owner(d));
        d = ast.first(lexical.or_else(|| ast.semantic_parent(d))?);
    }
    // A pattern has no row.
    (d == first || row_kind(emit, d).is_some()).then_some(d)
}

/// A local type and the members reached through it live in one stream.
/// A block-scope extern still refers to an entity at namespace scope.
pub(super) fn embedded(ast: &Ast, d: DeclId) -> bool {
    if ast.is_block_scope_extern(ast.first(d)) {
        return false;
    }
    let mut cur = Some(d);
    while let Some(c) = cur {
        if ast.closure_lambda(c).is_some() {
            return true;
        }
        cur = ast.semantic_parent(c);
        if cur.is_some_and(|p| ast.decls.get(p).kind().is_function()) {
            return true;
        }
    }
    false
}

/// Include tags declared by the decl-specifiers of a variable. Instantiated
/// statements without a lexical side list have just their own declarations.
pub(super) fn declarations(ast: &Ast, s: StmtId) -> Vec<Work> {
    if let Ok(decls) = ast.stmt_lexical_decls(s) {
        decls.map(Work::Local).collect()
    } else {
        ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(s)).map(Work::Local).collect()
    }
}

// Local item tags (spec/sema.md, block-scope entities).
const CLOSURE: u8 = 112;
const CLASS: u8 = 113;
const ENUM: u8 = 114;
const MEMBER: u8 = 115;
const SEEN: u8 = 116;
const CAPTURE_FIELD: u8 = 117;
const INDIRECT_FIELD: u8 = 118;

/// Writes the closure of a lambda expression.
pub(super) fn closure(w: &mut Walker<'_, '_>, e: ExprId) -> Written {
    let ast = w.ast;
    // Location and syntactic flags do not enter the stream. The call
    // operator owns the body. Mangling is replaced by lexical identity.
    let LambdaData {
        closure,
        call_op,
        default,
        default_loc: _,
        captures,
        inits,
        body: _,
        lbracket: _,
        rbracket: _,
        explicit_params: _,
        explicit_result: _,
        mutable,
        mangling: _,
    } = ast.exprs.lambda(e);
    let key = w.names.decl_key(*closure).map_err(UnknownReason::Unkeyable)?;
    let n = ast.exprs.get(e);
    let roles = expr_roles(n.kind()).flag_roles;
    w.expr_header(n.kind(), n.raw_bits() & (roles.semantic | roles.conditional_abi), n.ty())?;
    if !w.first_definition(*closure, CLOSURE, key) {
        return Ok(());
    }
    w.out.bytes(&[*default as u8, u8::from(*mutable)]);
    w.queries.type_visibility(&[*closure], &mut w.out);
    w.count(captures.len());
    for c in captures {
        w.capture(c)?;
    }
    let mut items = Vec::new();
    if let Some(list) = *inits {
        items.extend(ast.lists.iter::<ExprId>(list).map(Work::Expr));
    }
    if items.len() != captures.len() {
        return Err(UnknownReason::ErrorNode);
    }
    let op = call_op.ok_or(UnknownReason::ErrorNode)?;
    if let Some(t) = ast.described_template(op) {
        w.out.byte(1);
        let mut specs = Vec::new();
        for &d in ast.templates.specs_of(ast.first(t)) {
            let def = ast.definition(d).unwrap_or(d);
            if ast.decls.function(def).is_some_and(|f| f.body.is_some()) {
                let info = ast.spec_info(d).ok_or(UnknownReason::ErrorNode)?.1;
                let hash = w.names.args_key(info.args).map_err(UnknownReason::Unkeyable)?;
                specs.push((hash, ast.first(d)));
            }
        }
        specs.sort_unstable_by_key(|&(hash, _)| hash);
        if specs.windows(2).any(|s| s[0].0 == s[1].0) {
            return Err(UnknownReason::DuplicateKey);
        }
        w.count(specs.len());
        for (hash, d) in specs {
            w.out.u128(hash);
            items.push(Work::Local(d));
        }
    } else {
        w.out.byte(0);
        items.push(Work::Local(op));
    }
    w.defer(&items);
    Ok(())
}

impl Walker<'_, '_> {
    /// Include an entire lexical scope, even operands whose result alone
    /// enters the stream. Looking only at key requests would miss cache
    /// hits and would charge a caller for types defined by another row.
    pub(super) fn number_scope(&mut self, owner: DeclId) {
        let mut cache = self.names.ordinals.owners.borrow_mut();
        let index = cache.entry(owner).or_insert_with(|| type_declarations(self.ast, owner));
        self.locals.numbered.extend(index.keys().copied());
    }

    /// Only commit a digest after all deferred bodies have been written.
    pub(super) fn check_definitions(&mut self) -> Written {
        self.number_scope(self.owner);
        self.check_numbered()
    }

    /// Whether the stream holds the definition of every type numbered so
    /// far.
    pub(super) fn check_numbered(&self) -> Written {
        if self.locals.numbered.is_subset(&self.locals.defined) {
            Ok(())
        } else {
            Err(fact("unwritten block-scope definition"))
        }
    }

    fn first_definition(&mut self, d: DeclId, tag: u8, key: u128) -> bool {
        let d = self.ast.first(d);
        let fresh = self.locals.defined.insert(d);
        if fresh {
            self.defined.push(d);
        }
        self.out.byte(if fresh { tag } else { SEEN });
        self.out.u128(key);
        fresh
    }

    fn capture(&mut self, c: &LambdaCapture) -> Written {
        // Locations and spelling (explicit or implicit, expansion syntax).
        let LambdaCapture { kind, var, field, loc: _, ellipsis: _, implicit: _, init } = *c;
        // Other bytes separate these cases too: the member's type a copy
        // from a reference and `this` from `*this`, the variable captured an
        // init-capture from a plain one. No source attributes the member. Of
        // the closure's own two, `mutable` is also the `const` of the call
        // operator's type, and the default shows in the captures it led to.
        self.out.bytes(&[kind as u8, u8::from(init)]);
        let field = field.ok_or(UnknownReason::ErrorNode)?;
        self.opt_ty(self.ast.decls.get(field).ty())?;
        self.attrs(field)?;
        match kind {
            CaptureKind::This | CaptureKind::StarThis | CaptureKind::VlaBound => self.none(),
            CaptureKind::ByCopy | CaptureKind::ByRef => {
                let v = var.ok_or(UnknownReason::ErrorNode)?;
                if init {
                    self.locals.declare(v);
                }
                self.decl_ref(v)?;
            }
        }
        Ok(())
    }

    fn local_name(&mut self, d: DeclId) {
        if let Some(name) = self.ast.decls.get(d).name().as_ident() {
            self.symbol(name);
        } else {
            self.none();
        }
    }

    fn local_field(&mut self, d: DeclId) -> Written {
        let data = self.ast.decls.field(d).ok_or(UnknownReason::ErrorNode)?;
        let FieldData { bit_width, init, flags } = *data;
        if init.is_some() {
            self.number_scope(d);
        }
        self.out.byte(MEMBER);
        self.local_name(d);
        self.opt_ty(self.ast.decls.get(d).ty())?;
        self.out.u32(flags);
        self.attrs(d)?;
        self.defer(&[Work::OptExpr(bit_width), Work::OptExpr(init)]);
        Ok(())
    }

    /// Schedule the body rather than re-entering the row's work loop.
    fn local_method(&mut self, d: DeclId) -> Written {
        self.names.check_identifier(d)?;
        let ast = self.ast;
        let def = ast.definition(d).unwrap_or(d);
        let first = ast.first(d);
        let f = ast.decls.function(def).ok_or(UnknownReason::ErrorNode)?;
        // Identity links are accounted for by the member key.
        let FunctionData { redecl: _, params, body, spec, templ: _ } = *f;
        let key = self.key(d)?;
        if !self.first_definition(d, tag::FUNCTION, key) {
            return Ok(());
        }
        self.number_scope(d);
        self.out.byte(ast.decls.get(def).kind() as u8);
        let queries = self.queries;
        queries.value_visibility(&[first, def], &mut self.out);
        queries.definition_visibility(def, &mut self.out);
        // An implicit declaration with no definition can still have a
        // deferred exception specification. Its signature is in the key.
        let node = ast.decls.get(def);
        if body.is_none()
            && node.flags().contains(DeclFlags::IMPLICIT)
            && let Some(proto) = node.ty().and_then(|ty| ast.types.proto(ty))
            && let ExcSpec::Deferred(_) = ast.types.exc_spec(proto)
        {
            self.none();
        } else {
            self.function_type(node.ty())?;
        }
        self.out.u32(super::rows::meaning(spec).bits());
        if spec.has_contracts() {
            return Err(fact("function contracts"));
        }
        self.attrs(def)?;
        self.count(ast.overridden_methods(def).len());
        for base in ast.overridden_methods(def) {
            self.decl_ref(base)?;
        }
        self.count(ast.lists.len(params));
        for p in ast.lists.iter::<DeclId>(params) {
            self.parameter(p)?;
        }
        let mut parts = Vec::new();
        if let Some(base) =
            ast.decls.inherited_ctor(def).or_else(|| ast.decls.inherited_ctor(first))
        {
            self.decl_ref(base)?;
        } else {
            self.none();
        }
        self.count(ast.ctor_inits(def).len());
        for &i in ast.ctor_inits(def) {
            // Location and spelling. The list is in initialization order.
            let CtorInit { target, kind, written_index: _, init, loc: _ } = i;
            self.out.bytes(&[tag::CTOR_INIT, kind as u8]);
            match kind {
                CtorInitKind::Base | CtorInitKind::VirtualBase => {
                    self.ty(QualType::unqual(id(target)?))?;
                }
                CtorInitKind::Field | CtorInitKind::IndirectField => {
                    self.decl_ref(id(target)?)?;
                }
                CtorInitKind::Delegating => {}
            }
            parts.push(Work::Expr(init));
        }
        let cold = &ast.decls.cold;
        if let Some(&op) = cold.dtor_delete.get(def).or_else(|| cold.dtor_delete.get(first)) {
            self.decl_ref(op)?;
        } else {
            self.none();
        }
        let this = cold.dtor_delete_this.get(def).or_else(|| cold.dtor_delete_this.get(first));
        parts.extend([Work::OptExpr(this.copied()), Work::OptStmt(body)]);
        self.defer(&parts);
        Ok(())
    }
}

/// Writes a class of the function's body.
fn local_class(w: &mut Walker<'_, '_>, d: DeclId) -> Written {
    let ast = w.ast;
    let key = w.names.decl_key(d).map_err(UnknownReason::Unkeyable)?;
    if !w.first_definition(d, CLASS, key) {
        return Ok(());
    }
    let def = ast.definition(d).unwrap_or(d);
    let data = ast.decls.record(def).ok_or(UnknownReason::ErrorNode)?;
    // Redeclaration and template links are identity. The member and base
    // lists use their iterators. Closures are written at the expression.
    let RecordData { redecl: _, members: _, bases: _, defn, templ: _, lambda: _, tag } = *data;
    if ast.is_anonymous_record(def)
        && is_block_union(ast, named_class(ast, def))
        && fields(ast, def).any(|f| holds_nontrivial_class(ast, f))
    {
        return Err(fact("anonymous union with a member that is not trivial"));
    }
    w.local_name(def);
    w.queries.type_visibility(&[def], &mut w.out);
    w.out.byte(tag as u8);
    w.out.u64(defn.bits());
    w.out.u32(u32::from(ast.decls.cold.record_pack.get(def).copied().unwrap_or(0)));
    w.attrs(def)?;
    w.count(ast.decls.bases(def, &ast.lists).count());
    for &base in ast.decls.bases(def, &ast.lists) {
        // Location of the base specifier.
        let BaseSpec { ty, loc: _, is_virtual, access, pack_expansion } = base;
        w.ty(ty)?;
        w.out.bytes(&[u8::from(is_virtual), access as u8, u8::from(pack_expansion)]);
    }
    let mut items = Vec::new();
    for m in ast.members(def) {
        let n = ast.decls.get(m);
        if n.flags().contains(DeclFlags::INJECTED) || ast.closure_lambda(m).is_some() {
            continue;
        }
        items.push(Work::Local(m));
    }
    w.count(items.len());
    w.defer(&items);
    Ok(())
}

/// Whether member `f` of an anonymous union is of a class, or an array of
/// one, that has a constructor or a destructor that is not trivial.
fn holds_nontrivial_class(ast: &Ast, f: DeclId) -> bool {
    // The bits say what the declared constructors do not: an implicit member
    // function can be not declared yet, a class can have no default
    // constructor, and a defaulted copy or move constructor that its
    // constraint rules out is itself trivial.
    const TRIVIAL: DefinitionBits = DefinitionBits::TRIVIAL_DEFAULT_CTOR
        .with(DefinitionBits::TRIVIAL_COPY_CTOR)
        .with(DefinitionBits::TRIVIAL_MOVE_CTOR)
        .with(DefinitionBits::TRIVIAL_DTOR);
    let types = &ast.types;
    let Some(mut q) = ast.decls.get(f).ty() else { return true };
    while let Some(element) = types.element(q) {
        q = element;
    }
    let Some(class) = types.as_record(q) else { return false };
    // An anonymous struct is a definition of its own, with its own check.
    // An initializer in it makes its constructor not trivial.
    if ast.is_anonymous_record(class) {
        return false;
    }
    let Some(def) = ast.definition(class) else { return true };
    let bits = ast.decls.record(def).map_or(DefinitionBits::empty(), |r| r.defn);
    let is_trivial = |c| ast.decls.function(c).is_some_and(|f| f.spec.is_trivial());
    !bits.contains(TRIVIAL) || !ast.constructors(def).iter().all(is_trivial)
}

/// Writes an enumeration of the function's body.
fn local_enumeration(w: &mut Walker<'_, '_>, d: DeclId) -> Written {
    let ast = w.ast;
    let key = w.names.decl_key(d).map_err(UnknownReason::Unkeyable)?;
    if !w.first_definition(d, ENUM, key) {
        return Ok(());
    }
    let def = ast.definition(d).unwrap_or(d);
    let data = ast.decls.enumeration(def).ok_or(UnknownReason::ErrorNode)?;
    // Identity links and the list walked below.
    let EnumData { redecl: _, members: _, int_type, promotion_type, flags, templ: _ } = *data;
    w.local_name(def);
    w.queries.type_visibility(&[def], &mut w.out);
    w.opt_ty(int_type)?;
    w.opt_ty(promotion_type)?;
    w.out.u32(flags & !EnumData::SCOPED_STRUCT);
    w.attrs(def)?;
    w.count(ast.members(def).count());
    for m in ast.members(def) {
        let item = ast.decls.enumerator(m).ok_or(UnknownReason::ErrorNode)?;
        // The value subsumes the spelling of the initializer.
        let EnumeratorData { value, init: _ } = *item;
        w.local_name(m);
        w.attrs(m)?;
        w.value(value.ok_or(UnknownReason::ErrorNode)?)?;
    }
    Ok(())
}

/// Whether a function encloses `d`.
pub(super) fn in_function(ast: &Ast, d: DeclId) -> bool {
    let mut c = ast.decls.get(d).ctx();
    while let Some(x) = c {
        let n = ast.decls.get(x);
        if n.kind().is_function() {
            return true;
        }
        c = n.ctx();
    }
    false
}

/// Lexical declaration order, independent of which row first mentions the
/// type. The two key caches share this index for the duration of one run.
#[derive(Default, Debug)]
pub(crate) struct Ordinals {
    members: OnceCell<FxHashMap<DeclId, u32>>,
    owners: RefCell<FxHashMap<DeclId, FxHashMap<DeclId, u32>>>,
    /// What the row of a key depends on and the key does not say, by first
    /// declaration: the local types [`Self::get`] was asked for, and the
    /// entities [`Self::depend`] was told of.
    asked: RefCell<Vec<DeclId>>,
    /// Resolve these with the unit's emission rules when the key is complete.
    dependencies: RefCell<Vec<DeclId>>,
}

type LocalId = (DeclId, u32, u32);

/// The implicit object of an anonymous union or struct is the only
/// unnamed field of its type in the declaring class. In particular a
/// captured object can have the same type in a different context.
fn anonymous_object(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let field = ast.decls.get(d);
    if field.kind() != K::Field || !field.name().is_empty() {
        return None;
    }
    let record = ast.types.as_record(field.ty()?)?;
    (ast.is_anonymous_record(record) && ast.decls.get(record).ctx() == field.ctx())
        .then_some(record)
}

/// Match the class case of the ABI's unnamed-tag discriminator. An
/// unnamed enum consumes a position too, even with a first enumerator.
fn unnamed_member_owner(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let n = ast.decls.get(d);
    if !matches!(n.kind(), K::CXXRecord | K::Enum)
        || !n.name().is_empty()
        || ast.first(d) != d
        || ast.closure_lambda(d).is_some()
        || ast.decls.typedef_for_anon(d).is_some()
    {
        return None;
    }
    n.ctx().filter(|&c| ast.decls.record(c).is_some())
}

impl Ordinals {
    /// A class member belongs to its class definition, outside the
    /// function's lexical count. Index all classes once in declaration
    /// order so a wide class costs no scan per member.
    pub(crate) fn unnamed_member(&self, ast: &Ast, d: DeclId) -> Option<(DeclId, u32)> {
        // The unit key also includes the declaration kind. Reuse the
        // tag's position for its implicit Field without counting it twice.
        let d = anonymous_object(ast, d).unwrap_or(d);
        let owner = unnamed_member_owner(ast, d)?;
        let table = self.members.get_or_init(|| {
            let mut counts = FxHashMap::default();
            let mut table = FxHashMap::default();
            for tag in ast.decls.ids() {
                if let Some(class) = unnamed_member_owner(ast, tag) {
                    let next = counts.entry(class).or_insert(0);
                    table.insert(tag, *next);
                    *next += 1;
                }
            }
            table
        });
        Some((owner, *table.get(&d)?))
    }

    /// The encoder expands the owner on its own work stack. In particular
    /// a lambda in a local method names that method through its local class.
    pub(crate) fn get(&self, ast: &Ast, d: DeclId) -> Option<Result<LocalId, UnkeyableReason>> {
        let node = ast.decls.get(d);
        if !matches!(node.kind(), K::CXXRecord | K::Enum) {
            return None;
        }
        let owner = if let Some(lexical) = ast.closure_owner(d) {
            lexical
        } else {
            ast.semantic_parent(d).filter(|&c| ast.decls.get(c).kind().is_function())?
        };
        self.asked.borrow_mut().push(ast.first(d));
        let mut cache = self.owners.borrow_mut();
        let index = cache.entry(owner).or_insert_with(|| type_declarations(ast, owner));
        let Some(&ordinal) = index.get(&ast.first(d)) else {
            return Some(Err(UnkeyableReason::Local));
        };
        // A parameter's default is a separate stream. Zero denotes the
        // ordinary body or initializer, 1 + i denotes parameter i.
        if ast.decls.get(owner).kind() == K::ParmVar {
            let Some(f) = ast.decls.get(owner).ctx() else {
                return Some(Err(UnkeyableReason::Local));
            };
            let Some(slot) = ast
                .decls
                .function(f)
                .and_then(|fun| ast.lists.iter::<DeclId>(fun.params).position(|p| p == owner))
            else {
                return Some(Err(UnkeyableReason::Local));
            };
            return Some(Ok((f, slot as u32 + 1, ordinal)));
        }
        Some(Ok((owner, 0, ordinal)))
    }

    /// The key holds a value whose symbol name follows from facts of `d` that
    /// the key leaves out: its row, or the one `d` is written in, has them.
    pub(crate) fn depend(&self, ast: &Ast, d: DeclId) {
        let d = named_class(ast, d);
        if !is_predeclared_tag(ast, d) {
            self.dependencies.borrow_mut().push(d);
        }
    }

    /// The key holds an object of type `q`. It has the bytes. Which members
    /// and bases they are, and of which types, the row of the class says. A
    /// local class is asked for with the key of its type.
    pub(crate) fn depend_on_class(&self, ast: &Ast, q: QualType) {
        let mut q = ast.types.canonical(q);
        while let Some(element) = ast.types.element(q) {
            q = ast.types.canonical(element);
        }
        if let Some(class) = ast.types.as_record(q)
            && !embedded(ast, class)
        {
            self.depend(ast, class);
        }
    }

    /// What [`Self::asked`] has since the last call. A local type is there
    /// with an ordinal or not.
    pub(super) fn take_asked(&self, emit: Emit<'_>) -> Vec<DeclId> {
        let mut asked = self.asked.take();
        asked.extend(self.dependencies.borrow_mut().drain(..).filter_map(|d| holder(emit, d))); // outcome: open ok: full range of drain
        asked
    }
}

/// Count type declarations only, never references. A nested body has its
/// own owner. Expression children include capture initializers but exclude
/// shared default arguments and default member initializers.
fn type_declarations(ast: &Ast, owner: DeclId) -> FxHashMap<DeclId, u32> {
    let mut index = FxHashMap::default();
    let mut todo = Vec::new();
    let def = ast.definition(owner).unwrap_or(owner);
    if let Some(f) = ast.decls.function(def) {
        todo.extend(ast.ctor_inits(def).map(|i| Work::Expr(i.init)));
        todo.push(Work::OptStmt(f.body));
    } else if let Some(p) = ast.decls.param(owner) {
        todo.push(Work::OptExpr(p.default_arg));
    } else if let Some(field) = ast.decls.field(owner) {
        todo.push(Work::OptExpr(field.init));
    } else if let Some(v) = ast.decls.var(def) {
        todo.push(Work::OptExpr(v.init));
    }
    todo.reverse();
    let mut seen = FxHashSet::default();
    let mut statements = FxHashSet::default();
    let mut children = Vec::new();
    while let Some(item) = todo.pop() {
        let mark = todo.len();
        let mut declare = |d| {
            let next = index.len() as u32;
            index.entry(ast.first(d)).or_insert(next);
        };
        match item {
            Work::Local(d) | Work::OptLocal(Some(d)) => {
                if matches!(ast.decls.get(d).kind(), K::CXXRecord | K::Enum) {
                    declare(d);
                } else if let Some(v) = ast.decls.var(d) {
                    todo.push(Work::OptExpr(v.init));
                }
            }
            Work::Expr(e) | Work::OptExpr(Some(e)) => {
                if !seen.insert(e) {
                    continue;
                }
                let x = &ast.exprs;
                if x.get(e).kind() == ExprKind::LambdaExpr {
                    declare(x.lambda(e).closure);
                }
                if x.get(e).kind() == ExprKind::StmtExpr {
                    todo.push(Work::Stmt(x.stmt_expr_body(e)));
                }
                x.children_into(e, &ast.lists, &mut children);
                todo.extend(children.drain(..).map(Work::Expr));
            }
            Work::Stmt(s) | Work::OptStmt(Some(s)) => {
                if statements.insert(s) {
                    declaration_children(ast, s, &mut todo);
                }
            }
            // The ends belong to the walk that writes a stream.
            Work::OptStmt(None)
            | Work::OptLocal(None)
            | Work::OptExpr(None)
            | Work::Ref(_)
            | Work::EndUse(_)
            | Work::EndShared
            | Work::Discarded
            | Work::Emitted => {}
        }
        todo[mark..].reverse();
    }
    index
}

/// Statement children in lexical order. Only expressions, declarations
/// and statements can introduce types. Other facts are written by stmt.rs.
fn declaration_children(ast: &Ast, s: StmtId, todo: &mut Vec<Work>) {
    use kiln_ast::stmt::{
        AsmOperand, CaseData, IfData, LoopData, RangeForData, StmtKind as S, SwitchData,
    };
    let a = &ast.stmts;
    match a.get(s).kind() {
        S::CompoundStmt => {
            todo.extend(ast.lists.iter::<StmtId>(a.compound_body(s)).map(Work::Stmt));
        }
        S::DeclStmt => {
            todo.extend(declarations(ast, s));
        }
        S::ExprStmt => todo.push(Work::Expr(a.expr_stmt_expr(s))),
        S::ReturnStmt => todo.push(Work::OptExpr(a.return_value(s))),
        S::IfStmt => {
            let IfData { init, cond_var, cond, then, els } = *a.if_data(s);
            todo.extend([
                Work::OptStmt(init),
                Work::OptLocal(cond_var),
                Work::OptExpr(cond),
                Work::OptStmt(then),
                Work::OptStmt(els),
            ]);
        }
        S::SwitchStmt => {
            // Derived list of cases, visited in the body.
            let SwitchData { init, cond_var, cond, body, cases: _ } = *a.switch_data(s);
            todo.extend([
                Work::OptStmt(init),
                Work::OptLocal(cond_var),
                Work::Expr(cond),
                Work::Stmt(body),
            ]);
        }
        S::CaseStmt => {
            let CaseData { lhs, rhs, sub } = *a.case_data(s);
            todo.extend([Work::Expr(lhs), Work::OptExpr(rhs), Work::Stmt(sub)]);
        }
        S::DefaultStmt => todo.push(Work::Stmt(a.default_sub(s))),
        S::DoStmt => {
            // A do-statement has no init, condition variable or increment.
            let LoopData { init: _, cond_var: _, cond, inc: _, body } = *a.loop_data(s);
            todo.extend([Work::OptStmt(body), Work::OptExpr(cond)]);
        }
        S::WhileStmt | S::ForStmt => {
            let LoopData { init, cond_var, cond, inc, body } = *a.loop_data(s);
            todo.extend([
                Work::OptStmt(init),
                Work::OptLocal(cond_var),
                Work::OptExpr(cond),
                Work::OptExpr(inc),
                Work::OptStmt(body),
            ]);
        }
        S::CXXForRangeStmt => {
            // Location of the colon.
            let RangeForData { init, range, begin, end, cond, inc, loop_var, body, colon: _ } =
                *a.range_for_data(s);
            todo.extend([
                Work::OptStmt(init),
                Work::Local(range),
                Work::OptLocal(begin),
                Work::OptLocal(end),
                Work::OptExpr(cond),
                Work::OptExpr(inc),
                Work::Local(loop_var),
                Work::Stmt(body),
            ]);
        }
        S::CXXExpansionStmt => expansion_children(a.expansion_data(s), todo, ast),
        S::CXXTryStmt => {
            todo.push(Work::Stmt(a.try_block(s)));
            todo.extend(ast.lists.iter::<StmtId>(a.try_handlers(s)).map(Work::Stmt));
        }
        S::CXXCatchStmt => todo.push(Work::Stmt(a.catch_block(s))),
        S::LabelStmt | S::AttributedStmt => todo.push(Work::Stmt(a.sub_stmt(s))),
        S::IndirectGotoStmt => todo.push(Work::Expr(a.indirect_goto_target(s))),
        S::CoreturnStmt => todo.push(Work::OptExpr(a.coreturn_operand(s))),
        S::CoroutineBodyStmt => todo.push(Work::Stmt(written_body(a.coroutine_body(s)))),
        S::ContractAssertStmt => todo.push(Work::Expr(a.contract_cond(s))),
        S::GCCAsmStmt => {
            for &op in a.asm_operands(s) {
                // Operand metadata and location contain no declarations.
                let AsmOperand { name: _, constraint: _, constraint_loc: _, expr } = op;
                todo.push(Work::Expr(expr));
            }
        }
        S::NullStmt | S::BreakStmt | S::ContinueStmt | S::GotoStmt => {}
    }
}

fn expansion_children(data: &kiln_ast::stmt::ExpansionData, todo: &mut Vec<Work>, ast: &Ast) {
    use kiln_ast::stmt::ExpansionData;

    // Skip pattern, counting probes and location. Walk the copies.
    let ExpansionData {
        init,
        prelude,
        expansions,
        decl: _,
        exprs: _,
        range_init: _,
        body: _,
        count: _,
        count_form: _,
        colon: _,
    } = *data;
    todo.push(Work::OptStmt(init));
    for list in [prelude, expansions] {
        todo.extend(ast.lists.iter::<StmtId>(list).map(Work::Stmt));
    }
}

fn written_body(data: &kiln_ast::stmt::CoroutineBodyData) -> StmtId {
    use kiln_ast::stmt::CoroutineBodyData;

    // The remaining parts are synthesized around the written body.
    let CoroutineBodyData {
        body,
        promise: _,
        promise_stmt: _,
        init_suspend: _,
        final_suspend: _,
        on_exception: _,
        on_fallthrough: _,
        allocate: _,
        deallocate: _,
        return_value: _,
        result_decl: _,
        return_stmt: _,
        return_on_alloc_failure: _,
        param_moves: _,
    } = *data;
    body
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_ast::DeclHead;
    use kiln_ast::decl::{FnSpec, TagKind};
    use kiln_ast::names::DeclName;
    use kiln_ast::types::{FuncInfo, TypeContext};
    use kiln_source::symbol::Interner;
    use kiln_source::{Loc, SourceManager};

    use super::*;
    use crate::outcome::masks::Sites;
    use crate::outcome::names::Names;
    use crate::outcome::queries::Queries;
    use crate::outcome::{OutcomeConfig, OutcomeMap};

    #[test]
    fn an_indirect_field_writes_each_field_of_its_path() {
        use kiln_ast::decl::{DefinitionBits, TagKind};
        let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
        let name = DeclName::ident(ast.symbols().intern("Box"));
        let h = DeclHead::new(ast.tu, name, Loc::INVALID);
        let class = ast.builder().record(h, TagKind::Struct, None);
        let h = DeclHead::new(class, DeclName::EMPTY, Loc::INVALID);
        let union = ast.builder().record(h, TagKind::Union, None);
        ast.decls.begin_definition(union);
        ast.decls.set_definition_bits(union, DefinitionBits::ANONYMOUS);
        let name = DeclName::ident(ast.symbols().intern("x"));
        let h = DeclHead::new(union, name, Loc::INVALID);
        let leaf = ast.builder().field(h, QualType::INT, None, 0);
        ast.decls.complete_definition(union);
        let ty = ast.decls.get(union).ty().unwrap();
        let h = DeclHead::new(class, DeclName::EMPTY, Loc::INVALID);
        let object = ast.builder().field(h, ty, None, 0);
        let h = DeclHead::new(class, name, Loc::INVALID);
        let path = ast.builder().indirect_field(h, QualType::INT, &[object, leaf]);
        let queries = Queries::new(&ast, OutcomeConfig::default());
        let sm = SourceManager::new();
        let sites = Sites::new(&ast, &sm, OutcomeConfig::default());
        let mut names = Names::new(&ast, &queries, OutcomeMap::Identity, sites);
        let mut w = Walker::new(&queries, &mut names, class);
        w.decl_ref(path).unwrap();
        w.run().unwrap();
        let first = w.out.finish();

        let mut explicit = Walker::new(&queries, &mut names, class);
        explicit.out.byte(INDIRECT_FIELD);
        explicit.count(2);
        explicit.decl_ref(object).unwrap();
        explicit.decl_ref(leaf).unwrap();
        explicit.run().unwrap();
        assert_eq!(first, explicit.out.finish());
    }

    #[test]
    fn own_parameters_have_their_body_indices_before_attributes_run() {
        let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
        let ty = ast.types.function(
            QualType::INT,
            &[QualType::INT; 2],
            FuncInfo::default(),
            ExcSpec::None,
        );
        let mut make = |name, prev| {
            let name = DeclName::ident(ast.symbols().intern(name));
            let h = DeclHead::new(ast.tu, name, Loc::INVALID);
            let f = ast.builder().function(h, K::Function, ty, FnSpec::new(), prev);
            let params = [0, 1].map(|i| {
                ast.builder().param(f, DeclName::EMPTY, Loc::INVALID, QualType::INT, i, 0)
            });
            ast.builder().set_params(f, &params).unwrap();
            (f, params)
        };
        let (f, first) = make("f", None);
        let (def, own) = make("f", Some(f));
        let (_, other) = make("g", None);
        let body = ast.builder().compound(&[], Loc::INVALID, Loc::INVALID);
        ast.builder().set_body(def, body).unwrap();
        let queries = Queries::new(&ast, OutcomeConfig::default());
        let sm = SourceManager::new();
        let sites = Sites::new(&ast, &sm, OutcomeConfig::default());
        let mut names = Names::new(&ast, &queries, OutcomeMap::Identity, sites);
        let [a, b, x, y] = [first[0], first[1], own[0], own[1]].map(|p| {
            let mut w = Walker::new(&queries, &mut names, f);
            w.decl_ref(p).unwrap();
            w.out.finish()
        });
        assert_eq!((a, b), (x, y));
        assert_ne!(a, b);
        let mut w = Walker::new(&queries, &mut names, f);
        // The second parameter is used first. Writing the parameter
        // declarations later must not assign either a new index.
        w.decl_ref(own[1]).unwrap();
        w.decl_ref(own[0]).unwrap();
        assert_eq!(w.locals.declare(own[0]), 0);
        assert_eq!(w.locals.declare(own[1]), 1);
        assert_eq!(w.decl_ref(other[0]), Err(fact("variable of an enclosing function")));
    }

    #[test]
    fn cached_default_types_are_local_to_the_row_that_names_them() {
        let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
        let name = DeclName::ident(ast.symbols().intern("f"));
        let head = DeclHead::new(ast.tu, name, Loc::INVALID);
        let ty = ast.types.function(
            QualType::VOID,
            &[QualType::INT],
            FuncInfo::default(),
            ExcSpec::None,
        );
        let f = ast.builder().function(head, K::Function, ty, FnSpec::new(), None);
        let p = ast.builder().param(f, DeclName::EMPTY, Loc::INVALID, QualType::INT, 0, 0);
        ast.builder().set_params(f, &[p]).unwrap();
        let h = DeclHead::new(ast.tu, DeclName::EMPTY, Loc::INVALID);
        let c = ast.builder().record(h, TagKind::Class, None);
        let l = ast.exprs.lambdas.push(LambdaData::new(c, Loc::INVALID));
        ast.decls.set_closure(c, l);
        ast.set_closure_owner(c, p);
        let ty = ast.decls.get(c).ty().unwrap();
        let e = ast.builder().lambda_expr(l, ty, false, Loc::INVALID, Loc::INVALID);
        ast.decls.set_default_arg(p, e).unwrap();

        let queries = Queries::new(&ast, OutcomeConfig::default());
        let sm = SourceManager::new();
        let sites = Sites::new(&ast, &sm, OutcomeConfig::default());
        let mut names = Names::new(&ast, &queries, OutcomeMap::Identity, sites);
        // The first time from the encoder, the second from the cache. The
        // next row starts with no name.
        for _ in 0..2 {
            names.type_key(ty).unwrap();
            assert_eq!(*names.take_named(), [c]);
            names.decl_key(c).unwrap();
            assert_eq!(*names.take_named(), [c]);
            names.decl_key(f).unwrap();
            assert!(names.take_named().is_empty());
        }
    }
}
