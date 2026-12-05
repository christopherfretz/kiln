//! The query family ([meta.reflection.queries] and P3096's parameter
//! queries; spec/reflection.md §3.3, spec/reflection-queries.md).
//!
//! Every op here is O(1) in the reflection, apart from the walks over a
//! declaration's contexts or redeclarations, and allocates nothing but
//! its result. A `Stable` op leaves the call's purity untouched, so the
//! Oven's consteval-call memo caches the calls built from them. A
//! `PointDependent` op (`is_complete_type`, `is_enumerable_type`,
//! `is_defaulted`, `has_default_argument`) makes its caller impure, so a
//! call built from one is never memoized (`kiln_oven::vm::meta`).
//! No result is cached on the sema side.

mod entity;
mod linkage;
mod params;
mod pred;

use kiln_ast::consts::{PtrBase, Scalar};
use kiln_ast::decl::DeclKind;
use kiln_ast::reflect::Reflectee;
use kiln_ast::types::{Quals, TypeView};
use kiln_ast::{DeclId, QualType, ReflectionId};
use kiln_oven::{MetaCtx, MetaError, MetaOp, MetaOut, Oven, QueryOp, info_arg, info_value_arg};
use kiln_source::Loc;

use super::{ConstantReflection, fail};
use crate::Sema;

impl Sema<'_, '_> {
    #[allow(clippy::too_many_lines, reason = "one arm per query op, exhaustive")]
    pub(in crate::meta) fn meta_query(
        &mut self,
        q: QueryOp,
        args: &[u128],
        out: &mut MetaOut,
        ctx: &MetaCtx,
        oven: &mut Oven,
    ) -> Result<(), MetaError> {
        use QueryOp as Q;
        let loc = ctx.loc;
        if let QueryOp::SymbolOf | QueryOp::U8SymbolOf = q {
            let op = *args.first().ok_or_else(MetaError::invalid)?;
            let (cv, len) = self.reflect_symbol(op, q == QueryOp::U8SymbolOf, loc)?;
            // `std::[u8]string_view` (the standard's, through <meta>) or
            // the NTBS of tests/support/kiln_meta_queries.h.
            let view = ctx
                .callee
                .and_then(|f| self.ast.decls.get(f).ty())
                .and_then(|t| self.ast.types.proto(t))
                .is_some_and(|p| {
                    self.ast.types.as_record(self.ast.types.canonical(p.ret())).is_some()
                });
            *out = if view { MetaOut::Str(cv, len) } else { MetaOut::Frozen(cv) };
            return Ok(());
        }
        let (r, input_alignment) = info_value_arg(args, 0)?;
        // The queries that look at the type of an entity answer
        // differently once its placeholder type is deduced (`type_of`
        // throws before, succeeds after), so such an answer is not
        // memoized.
        if matches!(
            q,
            QueryOp::TypeOf
                | QueryOp::ReturnTypeOf
                | QueryOp::IsConst
                | QueryOp::IsVolatile
                | QueryOp::IsLvalueReferenceQualified
                | QueryOp::IsRvalueReferenceQualified
        ) && let Reflectee::Decl(d) = self.ast.reflections.get(r)
            && self.undeduced_decl(d)
        {
            oven.mark_impure();
        }
        // Every query has its arm (WP-1743): a new `QueryOp` needs a
        // decision here.
        *out = match q {
            QueryOp::TypeOf => {
                // A static data member of a class template specialization
                // (or a variable template specialization) declared with an
                // array of unknown bound gets its bound from its
                // definition, which the type depends on, so it is
                // instantiated now ([temp.inst]/4; GCC 16.1 agrees; WP-796).
                if let Some(v) = self.reflects_unbounded_array_var(r) {
                    let v = self.ast.first(v);
                    if self.ast.instantiated_from(v).is_some() && self.inst_owner(v).is_some() {
                        self.lend_oven(oven, |s| s.instantiate_static_member_def(v, loc));
                    } else {
                        self.use_reflected_var(r, loc, oven);
                    }
                }
                self.reflect_type_of(r, input_alignment, loc, oven)?.out()
            }
            QueryOp::ObjectOf => {
                self.use_reflected_var(r, loc, oven);
                MetaOut::Info(self.reflect_object_of(r, loc, oven)?)
            }
            QueryOp::ConstantOf => {
                self.use_reflected_var(r, loc, oven);
                let mut value = self.reflect_constant_of(r, ctx, oven)?;
                if value.id == r && matches!(self.ast.reflections.get(r), Reflectee::Value(_)) {
                    value.alignment = input_alignment;
                }
                value.out()
            }
            QueryOp::ParentOf => match self.parent_of(self.ast.reflections.get(r)) {
                Some(p) => MetaOut::Info(self.intern_reflection(p, loc)?),
                None => return fail(loc, "reflection does not represent an entity with parent"),
            },
            QueryOp::Dealias => {
                let alignment = if input_alignment != 0 {
                    input_alignment
                } else if let Reflectee::Type(t) = self.ast.reflections.get(r) {
                    self.reflection_type_alignment(t)
                } else {
                    0
                };
                let id = self.dealias(r, loc)?;
                MetaOut::Scalar(u128::from(id.bits_with_alignment(alignment)))
            }
            QueryOp::OperatorOf => MetaOut::Scalar(u128::from(self.reflect_operator_of(r, loc)?)),
            QueryOp::VariableOf => {
                MetaOut::Info(self.reflect_variable_of(r, ctx.nested_point, loc)?)
            }
            QueryOp::ReturnTypeOf => self.reflect_return_type_of(r, loc)?.out(),
            // The predicates ([meta.reflection.queries]): `query_pred`
            // (and its `entity_pred`) answer each of these.
            Q::HasTemplateArguments
            | Q::IsFunctionParameter
            | Q::IsExplicitObjectParameter
            | Q::HasDefaultArgument
            | Q::IsVarargFunction
            | Q::IsPublic
            | Q::IsProtected
            | Q::IsPrivate
            | Q::IsVirtual
            | Q::IsPureVirtual
            | Q::IsOverride
            | Q::IsFinal
            | Q::IsDeleted
            | Q::IsDefaulted
            | Q::IsUserProvided
            | Q::IsUserDeclared
            | Q::IsExplicit
            | Q::IsNoexcept
            | Q::IsBitField
            | Q::IsEnumerator
            | Q::IsConst
            | Q::IsVolatile
            | Q::IsMutableMember
            | Q::IsLvalueReferenceQualified
            | Q::IsRvalueReferenceQualified
            | Q::HasStaticStorageDuration
            | Q::HasThreadStorageDuration
            | Q::HasAutomaticStorageDuration
            | Q::HasInternalLinkage
            | Q::HasModuleLinkage
            | Q::HasExternalLinkage
            | Q::HasCLanguageLinkage
            | Q::HasLinkage
            | Q::IsCompleteType
            | Q::IsEnumerableType
            | Q::IsVariable
            | Q::IsType
            | Q::IsNamespace
            | Q::IsTypeAlias
            | Q::IsNamespaceAlias
            | Q::IsFunction
            | Q::IsConversionFunction
            | Q::IsOperatorFunction
            | Q::IsLiteralOperator
            | Q::IsSpecialMemberFunction
            | Q::IsConstructor
            | Q::IsDefaultConstructor
            | Q::IsCopyConstructor
            | Q::IsMoveConstructor
            | Q::IsAssignment
            | Q::IsCopyAssignment
            | Q::IsMoveAssignment
            | Q::IsDestructor
            | Q::IsTemplate
            | Q::IsFunctionTemplate
            | Q::IsVariableTemplate
            | Q::IsClassTemplate
            | Q::IsAliasTemplate
            | Q::IsConversionFunctionTemplate
            | Q::IsOperatorFunctionTemplate
            | Q::IsLiteralOperatorTemplate
            | Q::IsConstructorTemplate
            | Q::IsConcept
            | Q::IsStructuredBinding
            | Q::IsValue
            | Q::IsObject
            | Q::IsClassMember
            | Q::IsNamespaceMember
            | Q::IsNonstaticDataMember
            | Q::IsStaticMember
            | Q::IsBase
            | Q::HasDefaultMemberInitializer
            | Q::HasParent => {
                let b = self.query_pred(q, r, ctx, oven)?;
                MetaOut::Scalar(u128::from(b.unwrap_or_else(|| {
                    unreachable!("query_pred answers every predicate query, {q:?} included")
                })))
            }
            // Answered before the operand is read as a reflection
            // ([meta.reflection.names]: the operand is a `std::meta::operators`).
            Q::SymbolOf | Q::U8SymbolOf => {
                unreachable!("symbol_of and u8symbol_of return before this match")
            }
            // `Sema::meta` sends these to `meta_names` (`names::is_names_op`).
            Q::HasIdentifier
            | Q::IdentifierOf
            | Q::U8IdentifierOf
            | Q::DisplayStringOf
            | Q::U8DisplayStringOf
            | Q::SourceLocationOf
            | Q::KilnReflectionRange
            | Q::KilnMemberOffset
            | Q::KilnAccessContext => {
                unreachable!("Sema::meta sends the names query {q:?} to meta_names")
            }
        };
        Ok(())
    }

    /// `is_annotation` / `is_data_member_spec`: the reflection is an
    /// annotation ([meta.reflection.annotation]) / a data member
    /// description made by `data_member_spec` ([meta.reflection.define.aggregate]).
    pub(in crate::meta) fn meta_kind_pred(
        &mut self,
        op: MetaOp,
        args: &[u128],
        out: &mut MetaOut,
    ) -> Result<(), MetaError> {
        let x = self.ast.reflections.get(info_arg(args, 0)?);
        let b = match op {
            MetaOp::Annot(_) => matches!(x, Reflectee::Annotation(_)),
            _ => matches!(x, Reflectee::DataMemberSpec(_)),
        };
        *out = MetaOut::Scalar(u128::from(b));
        Ok(())
    }

    /// The type `type_of(r)` yields, as the declaration or value carries
    /// it (not canonicalized), if `r` has one ([meta.reflection.queries]
    /// *has-type*): a value, object, variable, function other than a
    /// constructor or destructor, data member, enumerator, function
    /// parameter or direct base.
    pub(in crate::meta) fn type_of_reflectee(&self, x: Reflectee) -> Option<QualType> {
        let ty = match x {
            // *has-type* is false for a variable or function whose type
            // contains an undeduced placeholder type (WP-1243).
            Reflectee::Decl(d) if self.undeduced_decl(d) => None,
            Reflectee::Decl(d) => match self.kind_of(d) {
                DeclKind::Var | DeclKind::VarTemplateSpecialization => self.reflected_var_type(d),
                // A structured binding is not in *has-type*'s list
                // ([meta.reflection.queries]/1): `type_of` throws for it.
                DeclKind::ParmVar
                | DeclKind::Field
                | DeclKind::IndirectField
                | DeclKind::Function
                | DeclKind::CXXMethod
                | DeclKind::CXXConversion
                | DeclKind::EnumConstant => self.ast.decls.get(d).ty(),
                _ => None,
            },
            Reflectee::Value(v) => Some(self.ast.consts.ty(v)),
            Reflectee::Object(v) => self.ast.types.pointee(self.ast.consts.ty(v)),
            // The parameter's type in the function's type ([dcl.fct]/5:
            // adjusted, top-level cv-qualifiers dropped), as GCC 16.1 gives
            // it: `void f(const int)` has `type_of(parameters_of(^^f)[0])
            // == ^^int`, whatever any declaration wrote.
            Reflectee::FnParam(f, i) => {
                let fty = self.ast.decls.get(f).ty();
                let adjusted = fty.and_then(|t| self.written_proto(t)).and_then(|p| {
                    self.ast.types.params(p).get(i as usize).map(|q| q.without_quals())
                });
                match adjusted {
                    Some(q) => Some(q),
                    None => self.fn_param(f, i).and_then(|p| self.ast.decls.get(p).ty()),
                }
            }
            Reflectee::BaseSpec(c, i) => self.base_spec(c, i).map(|b| b.ty),
            // An annotation has the type of its underlying constant
            // (P3394R4 has-type; `type_of(constant_of(a))`): `T` as
            // `reflect_constant` deduces it. A class `T` is a const
            // template parameter object; `const_object` adds the `const`.
            // None while the operand is dependent.
            Reflectee::Annotation(a) => {
                let n = self.ast.annots.get(a);
                n.value.map(|_| n.written_type)
            }
            _ => None,
        };
        ty.filter(|&t| t != QualType::ERROR)
    }

    /// Whether `d` is a variable or function whose type, so far, contains
    /// an undeduced placeholder type ([dcl.spec.auto.general]): `auto f();`
    /// before a definition deduces it, a member of a class template
    /// specialization whose definition is not instantiated yet
    /// ([dcl.spec.auto.general]/12; reflecting it instantiates nothing, as
    /// in GCC 16.1), or `auto` variable in its own initializer. Such an
    /// entity has no type for [meta.reflection.queries] (*has-type*) and is
    /// not members-of-representable ([meta.reflection.member.queries]/3).
    /// The answer is point-dependent: it turns false at the deduction.
    pub(in crate::meta) fn undeduced_decl(&self, d: DeclId) -> bool {
        let ty = match self.kind_of(d) {
            DeclKind::Var | DeclKind::VarTemplateSpecialization => self.reflected_var_type(d),
            DeclKind::Function | DeclKind::CXXMethod | DeclKind::CXXConversion => {
                self.ast.decls.get(d).ty()
            }
            _ => return false,
        };
        ty.is_some_and(|t| !self.ast.types.is_dependent(t) && self.contains_undeduced_auto(t))
    }

    /// The type of variable `d` as its latest declaration so far declares
    /// it. A reflection designates the first declaration, but a later one
    /// can complete an array of unknown bound ([basic.types.general]/6,
    /// [dcl.array]/8): after `struct S { static const char k[]; };` and
    /// `const char S::k[] = "ab";` the type is `const char[3]`, as an
    /// expression naming `S::k` sees it (`decltype`, `sizeof`) and as
    /// GCC 16.1's `type_of` answers (WP-795).
    pub(in crate::meta) fn reflected_var_type(&self, d: DeclId) -> Option<QualType> {
        let t = self.ast.decls.get(self.ast.latest(d)).ty()?;
        if !matches!(self.ast.types.canonical_view(t), TypeView::IncompleteArray(_)) {
            return Some(t);
        }
        // An instantiated member definition that completed the bound need
        // not be the latest redeclaration.
        let complete = self.ast.redecls_of(d).find_map(|x| {
            self.ast.decls.get(x).ty().filter(|&u| {
                u != QualType::ERROR
                    && !matches!(self.ast.types.canonical_view(u), TypeView::IncompleteArray(_))
            })
        });
        Some(complete.unwrap_or(t))
    }

    /// Whether `r` reflects a variable whose type is, so far, an array
    /// of unknown bound.
    fn reflects_unbounded_array_var(&self, r: ReflectionId) -> Option<DeclId> {
        let Reflectee::Decl(d) = self.ast.reflections.get(r) else { return None };
        if self.kind_of(d) != DeclKind::Var {
            return None;
        }
        let t = self.reflected_var_type(d)?;
        matches!(self.ast.types.canonical_view(t), TypeView::IncompleteArray(_)).then_some(d)
    }

    /// `type_of(r)` ([meta.reflection.queries]): the type of what `r`
    /// represents, canonical (GCC 16.1 drops a type alias there too:
    /// `using A = int; A v;` gives `type_of(^^v) == ^^int`). A variable's
    /// type still an array of unknown bound can be completed by a later
    /// declaration, so that answer makes the evaluation impure (not
    /// memoized; spec/reflection.md §3.3); a complete one never changes.
    fn reflect_type_of(
        &mut self,
        r: ReflectionId,
        input_alignment: u32,
        loc: Loc,
        oven: &mut Oven,
    ) -> Result<ConstantReflection, MetaError> {
        let x = self.ast.reflections.get(r);
        // A data member description (T, N, A, W, NUA) has type T
        // ([meta.reflection.queries] *has-type*); its table is the Oven's.
        let ty = match x {
            Reflectee::DataMemberSpec(id) => oven.dms(id).map(|d| d.ty),
            // An enumerator of an enumeration still being defined has the
            // type it has before the closing brace ([meta.reflection.
            // queries]/2.4, [dcl.enum]/5); the answer changes at the
            // brace, so it is not memoized.
            Reflectee::Decl(d) => match self.enumerator_pre_brace_type(d) {
                Some(t) => {
                    oven.mark_impure();
                    Some(t)
                }
                None => self.type_of_reflectee(x),
            },
            _ => self.type_of_reflectee(x),
        };
        match ty {
            Some(t) if !self.ast.types.is_dependent(t) => {
                let alignment = if matches!(x, Reflectee::DataMemberSpec(_)) && input_alignment != 0
                {
                    input_alignment
                } else {
                    let a = self.reflection_type_alignment(t);
                    if a != 0 {
                        a
                    } else if let Reflectee::Object(p) = x
                        && let Some(Scalar::Pointer { base: PtrBase::Decl(v), offset: 0, .. }) =
                            self.ast.consts.scalar(p)
                        && matches!(
                            self.kind_of(v),
                            DeclKind::Var | DeclKind::VarTemplateSpecialization
                        )
                        && let Some(vt) = self.reflected_var_type(v)
                        && self.ast.types.canonical(vt).without_quals()
                            == self.ast.types.canonical(t).without_quals()
                    {
                        self.reflection_type_alignment(vt)
                    } else {
                        0
                    }
                };
                let mut t = self.ast.types.canonical(t);
                if matches!(x, Reflectee::Decl(_))
                    && matches!(self.ast.types.canonical_view(t), TypeView::IncompleteArray(_))
                {
                    oven.mark_impure();
                }
                if self.const_object(x) {
                    t = self.ast.types.qualify(t, Quals::CONST);
                }
                let id = self.intern_reflection(Reflectee::Type(t), loc)?;
                Ok(ConstantReflection { id, alignment })
            }
            _ => fail(loc, format!("'{}' has no type", self.reflection_str(r))),
        }
    }

    /// Whether object reflection `x` designates a const object: a
    /// template parameter object ([temp.param]/8; `reflect_constant*`),
    /// or a subobject of a variable declared const. Object reflections are
    /// interned cv-unqualified (one per object), so `type_of` restores
    /// the `const` GCC 16.1 reports from here. An annotation of class
    /// type counts too: its underlying constant is a template parameter
    /// object (`annotation_constant`), so `type_of(a)` is `const T`
    /// exactly as `type_of(constant_of(a))` is.
    pub(in crate::meta) fn const_object(&self, x: Reflectee) -> bool {
        let p = match x {
            Reflectee::Object(p) => p,
            Reflectee::Annotation(a) => {
                let n = self.ast.annots.get(a);
                return n.value.is_some()
                    && self
                        .ast
                        .types
                        .as_record(self.ast.types.canonical(n.written_type))
                        .is_some();
            }
            _ => return false,
        };
        match self.ast.consts.scalar(p) {
            // A string literal object ([lex.string]/1) and a type_info
            // object ([expr.typeid]/1) are const.
            Some(Scalar::Pointer {
                base: PtrBase::Const(_) | PtrBase::StringLit { .. } | PtrBase::TypeInfo(_),
                ..
            }) => true,
            Some(Scalar::Pointer { base: PtrBase::Decl(d) | PtrBase::Temporary(d), .. }) => {
                let vt = self.ast.decls.get(d).ty();
                vt.is_some_and(|t| self.ast.types.effective_quals(t).is_const())
            }
            _ => false,
        }
    }

    /// The `i`-th parameter declaration of function `f`'s first
    /// declaration.
    fn fn_param(&self, f: DeclId, i: u32) -> Option<DeclId> {
        let data = self.ast.decls.function(self.ast.first(f))?;
        self.ast.lists.iter::<DeclId>(data.params).nth(i as usize)
    }

    /// The `i`-th direct base specifier of class `c`.
    fn base_spec(&self, c: DeclId, i: u32) -> Option<kiln_ast::decl::BaseSpec> {
        let def = self.ast.definition(c)?;
        self.ast.decls.bases(def, &self.ast.lists).nth(i as usize).copied()
    }
}
