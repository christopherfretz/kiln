//! Variable, member-initializer and declared rows.

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{
    DeclKind as K, FieldData, FunctionData, ParamData, PayloadClass, TemplLinkKind, VarData,
    VarPlaceholder, VarSpec, VarStorage,
};
use kiln_ast::expr::ExprNode;
use kiln_ast::fp::FpOverride;
use kiln_ast::types::{ExcSpec, NoexceptValue};
use kiln_ast::{Ast, AttrId, DeclId, ExprId, QualType};

use super::rows::meaning;
use super::stream::{Walker, Work, Written, fact, not_covered, tag};
use super::{Uncovered, UnknownReason};

/// The declaration of variable `d` that holds its initializer, else its
/// definition, else its first declaration.
fn initialized(ast: &Ast, d: DeclId) -> DeclId {
    ast.redecls_of(d)
        .find(|&r| ast.decls.var(r).is_some_and(|v| v.init.is_some()))
        .or_else(|| ast.redecls_of(d).find(|&r| ast.is_var_definition(r)))
        .unwrap_or(d)
}

impl Walker<'_, '_> {
    /// The row of the variable whose first declaration is `d`.
    pub(super) fn variable_row(&mut self, d: DeclId) -> Written {
        let ast = self.ast;
        self.variable_facts(d)?;
        if ast.decls.decomp_bindings(d).is_some() {
            return Err(fact("structured binding outside a function"));
        }
        let holder = initialized(ast, d);
        let v = ast.decls.var(holder).ok_or(UnknownReason::ErrorNode)?;
        // Identity: the links; the index is that of a function's variable.
        // The specifiers are among the facts of all declarations.
        let VarData { redecl: _, init, spec: _, eval, templ: _, local_index: _ } = *v;
        if ast.init_fp(holder) != FpOverride::NONE {
            return Err(fact("floating-point pragma"));
        }
        self.evaluation(eval.state())?;
        self.defer(&[Work::OptExpr(init)]);
        self.run()
    }

    /// What the declarations of a variable say: how it is linked, stored
    /// and emitted, not what it holds.
    fn variable_facts(&mut self, d: DeclId) -> Written {
        let ast = self.ast;
        let queries = self.queries;
        let emit = queries.emit;
        let holder = initialized(ast, d);
        self.out.bytes(&[tag::VARIABLE_ROW, ast.decls.get(d).kind() as u8]);
        self.opt_ty(ast.decls.get(holder).ty())?;
        let chain = self.declarations(d);
        queries.value_visibility(&chain, &mut self.out);
        queries.definition_visibility(holder, &mut self.out);
        let mut first = 0;
        let mut bits = 0;
        for (i, &r) in chain.iter().enumerate() {
            let v = ast.decls.var(r).ok_or(UnknownReason::ErrorNode)?;
            let spec = specifiers(v.spec).bits();
            if i == 0 {
                first = match v.spec.storage() {
                    VarStorage::Extern => specifiers(v.spec).with_storage(VarStorage::None).bits(),
                    VarStorage::None | VarStorage::Static | VarStorage::Register => spec,
                };
            }
            bits |= spec;
        }
        // The specifiers of the first declaration, and whatever another
        // one adds. That the first one is the `extern` one, and not
        // another, says only which linkage the variable has, below.
        self.out.u32(first);
        self.out.u32(bits);
        let kind = emit.var_instantiation_linkage(ast.first(d));
        let elsewhere = emit.elsewhere_reason(ast.first(d));
        if elsewhere.is_some() || !ast.is_var_definition(holder) {
            queries.undefined_visibility(&chain)?;
        }
        let phase = emit.start_phase(holder);
        self.out.text(format!("{kind:?} {elsewhere:?} {phase:?}").as_bytes());
        // A constant that only its class declares is `available_externally`,
        // one that the unit defines is not. The definition of a member
        // template's specialization can be a declaration of the template
        // outside the class (`Cg::available_externally`), which adds none to
        // the specialization itself.
        let outside = ast.spec_info(ast.first(d)).is_some_and(|(_, s)| {
            ast.redecls_of(s.from).any(|r| {
                ast.decls
                    .lexical_ctx(r)
                    .is_some_and(|c| ast.decls.get(c).kind().payload() != PayloadClass::Record)
            })
        });
        self.out.bytes(&[
            u8::from(emit.discardable_var(holder)),
            u8::from(emit.var_is_inline(d)),
            u8::from(kiln_abi::mangle::is_internal_symbol(ast, d)),
            u8::from(ast.redecls_of(d).any(|r| ast.is_var_definition(r))),
            u8::from(outside),
        ]);
        if code_model_follows_the_use(ast, &chain) {
            return Err(fact("code model of a later declaration"));
        }
        self.labels_and_attributes(&chain)
    }

    /// What every declaration of an entity can add.
    pub(super) fn labels_and_attributes(&mut self, chain: &[DeclId]) -> Written {
        self.attrs_of(chain, AttrNode::INHERITED)?;
        match chain.iter().find_map(|&r| self.ast.decls.cold.asm_label.get(r)) {
            Some(&label) => self.asm_string(label)?,
            None => self.none(),
        }
        self.run()
    }

    /// The row of the field whose declaration is `d`: its default member
    /// initializer.
    pub(super) fn member_init_row(&mut self, d: DeclId) -> Written {
        let ast = self.ast;
        let data = ast.decls.field(d).ok_or(UnknownReason::ErrorNode)?;
        // The bit width and the other flags are in the class row; the
        // syntax decides the initializer's own form.
        let FieldData { bit_width: _, init, flags: _ } = *data;
        if ast.init_fp(d) != FpOverride::NONE {
            return Err(fact("floating-point pragma"));
        }
        self.out.byte(tag::MEMBER_INIT);
        self.opt_ty(ast.decls.get(d).ty())?;
        self.defer(&[Work::Expr(init.ok_or(UnknownReason::ErrorNode)?)]);
        self.run()
    }

    /// The node of a call. One of `__builtin_operator_new` or
    /// `__builtin_operator_delete` calls a global function that no node
    /// names: it is written in place of the callee.
    pub(super) fn call_node(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let ast = self.ast;
        let Some(f) = ast.builtin_allocation_function(e) else { return self.node(e, n) };
        self.header(e, n)?;
        self.out.bytes(&[tag::ALLOCATION, n.aux()]);
        self.decl_ref(f)?;
        let args: Vec<ExprId> = ast.lists.iter(ast.exprs.call_args(e)).collect();
        self.count(args.len());
        let args: Vec<Work> = args.into_iter().map(Work::Expr).collect();
        self.defer(&args);
        Ok(())
    }

    /// The row of an entity that a live row names and that has no
    /// definition here: what a user of it reads of its declarations, as it
    /// is stored.
    pub(super) fn declared_row(&mut self, d: DeclId) -> Written {
        let ast = self.ast;
        let kind = ast.decls.get(d).kind();
        self.out.byte(tag::DECLARED);
        match kind {
            K::Function
            | K::CXXMethod
            | K::CXXConstructor
            | K::CXXDestructor
            | K::CXXConversion => self.declared_function(d),
            K::Var | K::VarTemplateSpecialization => self.variable_facts(d),
            K::CXXRecord | K::ClassTemplateSpecialization => {
                self.out.byte(kind as u8);
                let chain = self.declarations(d);
                self.queries.type_visibility(&chain, &mut self.out);
                self.attrs_of(&chain, AttrNode::INHERITED)?;
                self.run()
            }
            K::Enum => self.enumeration_facts(d),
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
            | K::UnresolvedUsingValue
            | K::UnresolvedUsingTypename
            | K::UnresolvedUsingIfExists
            | K::Typedef
            | K::TypeAlias
            | K::EnumConstant
            | K::ClassTemplatePartialSpecialization
            | K::Field
            | K::IndirectField
            | K::AccessSpec
            | K::Friend
            | K::FriendTemplate
            | K::CXXDeductionGuide
            | K::ParmVar
            | K::ImplicitParam
            | K::Binding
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
            | K::StaticAssert
            | K::Label
            | K::ContractResultName
            | K::ConstevalBlock => Err(not_covered(Uncovered::Decl(kind))),
        }
    }

    fn declared_function(&mut self, d: DeclId) -> Written {
        let ast = self.ast;
        let latest = ast.latest(d);
        let data = ast.decls.function(latest).ok_or(UnknownReason::ErrorNode)?;
        // Identity: the links. There is no body.
        let FunctionData { redecl: _, params, body: _, spec, templ: _ } = *data;
        let node = ast.decls.get(latest);
        let queries = self.queries;
        self.out.byte(node.kind() as u8);
        let chain = self.declarations(d);
        queries.value_visibility(&chain, &mut self.out);
        queries.undefined_visibility(&chain)?;
        self.signature(node.ty())?;
        self.stored_exception(node.ty())?;
        self.out.u32(meaning(spec).bits());
        if ast.decls.cold.contracts.get(ast.contract_first(d)).is_some() || spec.has_contracts() {
            return Err(fact("function contracts"));
        }
        self.out.text(format!("{:?}", queries.emit.function(d)).as_bytes());
        self.specialization(d);
        // A call can name an earlier declaration. Keep its parameter
        // attributes even when a later declaration has none.
        self.count(chain.len());
        for &r in &chain {
            self.parameter_facts(r);
        }
        self.labels_and_attributes(&chain)?;
        self.library_identity(&chain)?;
        // A default argument is written at each call that uses it; here is
        // only that some declaration has one.
        let has_default = |i: usize| {
            chain.iter().any(|&r| {
                let list = ast.decls.function(r).map(|f| f.params);
                let p = list.and_then(|l| ast.lists.at::<DeclId>(l, i));
                p.and_then(|p| ast.decls.param(p)).is_some_and(|p| {
                    // Spelling: the type before adjustment. Derived: the
                    // position.
                    let ParamData { default_arg, original_ty: _, index: _, flags } = *p;
                    default_arg.is_some() || flags & ParamData::DEFAULT_ARG_PENDING != 0
                })
            })
        };
        let n = ast.lists.len(params);
        self.count(n);
        for i in 0..n {
            self.out.byte(u8::from(has_default(i)));
        }
        Ok(())
    }

    /// Which library function or builtin the declarations are, by the
    /// identity sema stored: a call of one can be compiled in place.
    pub(super) fn library_identity(&mut self, chain: &[DeclId]) -> Written {
        let cold = &self.ast.decls.cold;
        for map in [&cold.builtin_id, &cold.lib_builtin, &cold.gnu_lib_twin] {
            match chain.iter().find_map(|&r| map.get(r)) {
                Some(&id) => {
                    self.out.byte(tag::WORD);
                    self.out.u32(id);
                }
                None => self.none(),
            }
        }
        if chain.iter().any(|&r| cold.eval_loops.get(r).is_some()) {
            return Err(fact("library function with a body for the evaluator"));
        }
        Ok(())
    }

    /// How a specialization came to be.
    fn specialization(&mut self, d: DeclId) {
        let ast = self.ast;
        let kind = match ast.templ_link(d).get() {
            Some((TemplLinkKind::Specialization, _)) => ast.spec_info(d).map(|(_, s)| s.kind),
            Some((TemplLinkKind::MemberOfSpecialization, _)) => {
                ast.member_spec_info(d).map(|(_, m)| m.kind)
            }
            Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _)) | None => None,
        };
        match kind {
            Some(k) => self.out.bytes(&[tag::RESULT, k as u8]),
            None => self.none(),
        }
    }

    /// The type `ty` of a declared function. One whose exception
    /// specification sema has not computed names the function it is computed
    /// from and has no key: its parts are written.
    fn signature(&mut self, ty: Option<QualType>) -> Written {
        let ast = self.ast;
        let ty = ty.ok_or(UnknownReason::ErrorNode)?;
        let proto = *ast.types.proto(ty).ok_or(UnknownReason::ErrorNode)?;
        let ExcSpec::Deferred(_) = ast.types.exc_spec(&proto) else {
            return self.ty(ty);
        };
        let info = proto.info();
        if info.param_abis() != 0 {
            return Err(fact("parameter with an ABI attribute"));
        }
        self.out.u32(info.bits());
        let params = ast.types.params(&proto).to_vec();
        self.count(params.len());
        for t in std::iter::once(proto.ret()).chain(params) {
            self.ty(t)?;
        }
        Ok(())
    }

    /// The exception specification as it is stored: also that it has not
    /// been computed, since code generation cannot compute it.
    fn stored_exception(&mut self, ty: Option<QualType>) -> Written {
        let ast = self.ast;
        let Some(proto) = ty.and_then(|t| ast.types.proto(t)) else {
            return Err(UnknownReason::ErrorNode);
        };
        let state = match ast.types.exc_spec(proto) {
            ExcSpec::None | ExcSpec::NoexceptExpr { expr: _, value: NoexceptValue::False } => 0,
            ExcSpec::Nothrow
            | ExcSpec::DynamicNone
            | ExcSpec::NothrowAttr
            | ExcSpec::BasicNoexcept
            | ExcSpec::NoexceptExpr { expr: _, value: NoexceptValue::True } => 1,
            ExcSpec::Deferred(_) => 2,
            ExcSpec::Dynamic(list) => {
                let types = ast.types.type_list_types(list).to_vec();
                self.out.byte(3);
                self.count(types.len());
                for t in types {
                    self.name_type(t)?;
                }
                return Ok(());
            }
            ExcSpec::DependentNoexcept(_)
            | ExcSpec::NoexceptExpr { expr: _, value: NoexceptValue::Dependent(_) } => {
                return Err(UnknownReason::ErrorNode);
            }
        };
        self.out.byte(state);
        Ok(())
    }
}

/// The specifiers that mean something: not whether `inline` was implied
/// (the variable is inline either way), the placeholder the type was
/// deduced from, nor a bit that silences a repeated warning.
fn specifiers(spec: VarSpec) -> VarSpec {
    spec.with_inline_implied(false).with_placeholder(VarPlaceholder::None).with_init_noted(false)
}

/// Whether the declarations of a variable do not all have one code model. One
/// has that of the last attribute up to it (`Cg::code_model_of`), and code
/// generation asks the one that the first emitted use names.
fn code_model_follows_the_use(ast: &Ast, chain: &[DeclId]) -> bool {
    if !ast.attrs.has_kind(AttrKind::CODE_MODEL) {
        return false;
    }
    let of = |d: DeclId| {
        let own = ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)).map(|a| *ast.attrs.get(a));
        own.filter(|a| a.kind == AttrKind::CODE_MODEL).map(|a| a.a).next()
    };
    let first = chain.first().and_then(|&d| of(d));
    chain.iter().any(|&d| of(d).is_some_and(|m| Some(m) != first))
}
