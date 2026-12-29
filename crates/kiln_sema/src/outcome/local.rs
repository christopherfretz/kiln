//! References to declarations, and the declarations of a function's own
//! body: locals, parameters and labels by the index of their first
//! appearance.

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::builtin as id;
use kiln_ast::decl::{DeclKind as K, ParamData, VarData, VarEvalState, VarSpec};
use kiln_ast::fp::FpOverride;
use kiln_ast::roles::{Words, attr_roles};
use kiln_ast::types::TypeKind;
use kiln_ast::{AttrId, DeclId, ExprId, QualType};
use kiln_source::fx::FxHashMap;

use super::stream::{Walker, Work, Written, fact, not_covered, tag};
use super::value::Objects;
use super::{Uncovered, UnknownReason};

/// The indices given to the declarations of one row.
#[derive(Debug, Default)]
pub(super) struct Locals {
    index: FxHashMap<DeclId, u32>,
    labels: FxHashMap<DeclId, u32>,
    opaque: FxHashMap<ExprId, u32>,
    /// The objects without a name that stored values point into.
    pub(super) objects: Objects,
}

impl Locals {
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
    /// A reference to `d`.
    pub(super) fn decl_ref(&mut self, d: DeclId) -> Written {
        if let Some(&i) = self.locals.index.get(&d) {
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
            | K::IndirectField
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
            | K::ConstevalBlock => Err(not_covered(Uncovered::Decl(kind))),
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
        // Code generation looks these two up in the global scope by name.
        if let Some(id::OPERATOR_NEW | id::OPERATOR_DELETE) = self.ast.decls.builtin_id(d) {
            return Err(fact("builtin allocation call"));
        }
        let k = self.key(d)?;
        self.refs.push(self.ast.first(d));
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

    /// A field: its key holds its class and its name. An unnamed one has
    /// no name to tell it from the next.
    fn field(&mut self, d: DeclId) -> Written {
        if self.ast.decls.get(d).name().as_ident().is_none() {
            return Err(fact("unnamed field"));
        }
        let k = self.key(d)?;
        self.out.byte(tag::FIELD);
        self.out.u128(k);
        Ok(())
    }

    /// An enumerator: its key holds its enumeration and its name; then its
    /// value.
    fn enumerator(&mut self, d: DeclId) -> Written {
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
            K::Using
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
            | K::Field
            | K::IndirectField
            | K::AccessSpec
            | K::Friend
            | K::FriendTemplate
            | K::CXXMethod
            | K::CXXConstructor
            | K::CXXDestructor
            | K::CXXConversion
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
            | K::ConstevalBlock => Err(not_covered(Uncovered::Decl(kind))),
        }
    }

    /// A parameter of the row's function.
    pub(super) fn parameter(&mut self, d: DeclId) -> Written {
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
        let ast = self.ast;
        let Some(v) = ast.decls.var(d) else { return Err(UnknownReason::ErrorNode) };
        // Identity: the redeclaration and template links, the index among
        // the function's variables (the stream has its own).
        let VarData { redecl: _, init, spec, eval, templ: _, local_index: _ } = *v;
        if ast.init_fp(d) != FpOverride::NONE {
            return Err(fact("floating-point pragma"));
        }
        self.out.byte(tag::VARIABLE);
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
            self.string(label);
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
    fn evaluation(&mut self, state: VarEvalState) -> Written {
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
                    .filter(|&a| counts(ast.attrs.get(a))),
            );
        }
        self.count(list.len());
        for a in list {
            self.attr(a)?;
        }
        Ok(())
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
        self.attr_node(*self.ast.attrs.get(a))
    }

    /// [`Self::attr`] by its node.
    pub(super) fn attr_node(&mut self, n: AttrNode) -> Written {
        // Spelling: the syntax. Location: the token's. Flags outside the
        // kind's own say where the attribute came from.
        let AttrNode { kind, syntax: _, flags, loc: _, a, b } = n;
        if kind == AttrKind::ALIAS || kind == AttrKind::IFUNC || kind == AttrKind::WEAKREF {
            return Err(UnknownReason::SymbolNameString);
        }
        let Some(roles) = attr_roles(kind) else {
            return Err(not_covered(Uncovered::Attr(kind)));
        };
        let own = roles.flags.iter().fold(0, |m, f| m | f.mask() as u8);
        self.out.byte(tag::ATTR);
        self.out.u32(u32::from(kind.0));
        self.out.byte(flags & own);
        self.words(Words { flags, aux: 0, a, b }, &[(&roles.a, a), (&roles.b, b)])
    }
}

/// Writes the closure of a lambda expression.
pub(super) fn closure(_: &mut Walker<'_, '_>, _: ExprId) -> Written {
    Err(fact("closure"))
}

/// Writes a class of the function's body.
fn local_class(_: &mut Walker<'_, '_>, _: DeclId) -> Written {
    Err(fact("local class"))
}

/// Writes an enumeration of the function's body.
fn local_enumeration(_: &mut Walker<'_, '_>, _: DeclId) -> Written {
    Err(fact("local enumeration"))
}

/// Whether a function encloses `d`.
pub(super) fn in_function(ast: &kiln_ast::Ast, d: DeclId) -> bool {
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
